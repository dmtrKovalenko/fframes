//! Parts that are played by fluidsynth from a soundfont: the choir, tremolo strings and the
//! body of the string orchestra.

use std::path::Path;
use std::process::Command;

use crate::dsp::{Sweep, curve, mix, samples};
use crate::mixer::Stem;
use crate::orchestra::{Note, Seat};
use crate::sample::{Library, Stereo, decode, fingerprint, scratch};

/// Ticks per second in the MIDI files: 480 per quarter note at 120 bpm.
const TICKS: f32 = 960.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Font {
    MuseScore,
    Fluid,
}

impl Font {
    fn file(self) -> &'static str {
        match self {
            Self::MuseScore => "/usr/share/sounds/sf3/MuseScore_General_Full.sf3",
            Self::Fluid => "/usr/share/sounds/sf2/FluidR3_GM.sf2",
        }
    }
}

/// A voice of a soundfont.
#[derive(Debug, Clone, Copy)]
pub struct Voice {
    pub font: Font,
    pub bank: u8,
    pub program: u8,
    /// Detuning in cents.
    pub cents: f32,
    /// Seconds the whole part comes early (below 0) or late.
    pub late: f32,
    /// Seconds the notes overlap.
    pub overlap: f32,
    /// Decibels between the softest and the loudest playing.
    pub range: f32,
    /// Cutoff of a low pass at the softest and at the loudest playing.
    pub tone: (f32, f32),
}

pub const fn voice(font: Font, bank: u8, program: u8) -> Voice {
    Voice {
        font,
        bank,
        program,
        cents: 0.0,
        late: 0.0,
        overlap: 0.06,
        range: 34.0,
        tone: (1400.0, 14_000.0),
    }
}

impl Voice {
    pub fn cents(mut self, cents: f32) -> Self {
        self.cents = cents;
        self
    }

    pub fn late(mut self, seconds: f32) -> Self {
        self.late = seconds;
        self
    }

    pub fn overlap(mut self, seconds: f32) -> Self {
        self.overlap = seconds;
        self
    }

    pub fn tone(mut self, soft: f32, loud: f32) -> Self {
        self.tone = (soft, loud);
        self
    }

    /// Plays the notes. `dynamics` lists the loudness of the phrase from 0 to 1 as
    /// `(second, value)`.
    pub fn play(
        &self,
        lib: &Library,
        stem: &mut Stem,
        notes: &[Note],
        dynamics: &[(f32, f32)],
        seat: Seat,
    ) {
        const LEAD: f32 = 0.2;
        let Some(first) = notes.iter().map(|n| n.at).reduce(f32::min) else {
            return;
        };
        // The file starts just before the first note.
        let shift = first - LEAD;
        let notes: Vec<Note> = notes
            .iter()
            .map(|n| Note {
                at: n.at - shift,
                ..*n
            })
            .collect();
        let dynamics: Vec<(f32, f32)> = dynamics.iter().map(|(t, v)| (t - shift, *v)).collect();
        let sound = self.render(lib, &notes, &dynamics);
        stem.put(&sound.lead(LEAD - self.late), seat.spot(first));
    }

    fn render(&self, lib: &Library, notes: &[Note], dynamics: &[(f32, f32)]) -> Stereo {
        let end = notes.iter().map(|n| n.at + n.len).fold(0.0, f32::max);
        let midi = self.file(notes, dynamics, end);
        let name = format!("{:016x}", fingerprint(&(&midi, self.font)));
        let (score, sound) = (
            scratch(&format!("{name}.mid")),
            scratch(&format!("{name}.wav")),
        );
        if !sound.exists()
            && let Err(problem) = synthesize(self.font, &midi, &score, &sound)
        {
            lib.report(problem);
            return Stereo::default();
        }
        let Some(mut out) = decode(&sound) else {
            lib.report(format!(
                "fluidsynth wrote no sound for program {}",
                self.program
            ));
            return Stereo::default();
        };
        // Soft voices are dark, loud ones are bright.
        for x in [&mut out.l, &mut out.r] {
            let mut lowpass = Sweep::default();
            for (block, part) in x.chunks_mut(64).enumerate() {
                let force = curve(dynamics, (block * 64) as f32 / crate::dsp::SR);
                let hz = self.tone.0 * (self.tone.1 / self.tone.0).powf(force.clamp(0.0, 1.0));
                for v in part {
                    *v = lowpass.run(*v, hz, 0.7)[0];
                }
            }
        }
        out
    }

    fn file(&self, notes: &[Note], dynamics: &[(f32, f32)], end: f32) -> Vec<u8> {
        // Kind 0 ends a note, 1 is a controller, 2 starts a note.
        let mut events: Vec<(u32, u8, [u8; 3])> = Vec::new();
        let tick = |t: f32| (t.max(0.0) * TICKS).round() as u32;
        let bend = (8192.0 + self.cents / 200.0 * 8192.0).clamp(0.0, 16383.0) as u16;
        events.push((0, 0, [0xB0, 0, self.bank]));
        events.push((0, 1, [0xC0, self.program, 0]));
        events.push((0, 1, [0xE0, (bend & 127) as u8, (bend >> 7) as u8]));
        for note in notes {
            let key = note.midi.round().clamp(0.0, 127.0) as u8;
            let velocity = mix(20.0, 122.0, note.force.clamp(0.0, 1.0)) as u8;
            events.push((tick(note.at), 2, [0x90, key, velocity]));
            events.push((tick(note.at + note.len + self.overlap), 0, [0x80, key, 0]));
        }
        let mut last = 255;
        for i in 0..samples(end + 1.0) / 960 {
            let t = i as f32 * 0.02;
            let gain = self.range * (curve(dynamics, t).clamp(0.0, 1.0) - 1.0);
            let value = (127.0 * 10_f32.powf(gain / 40.0)) as u8;
            if value != last {
                events.push((tick(t), 1, [0xB0, 11, value]));
                last = value;
            }
        }
        events.push((tick(end + 4.0), 1, [0xB0, 11, last]));
        events.sort_by_key(|e| (e.0, e.1));

        let mut track = Vec::new();
        let mut now = 0;
        for (time, _, bytes) in events {
            variable_length(&mut track, time - now);
            now = time;
            track.extend_from_slice(if bytes[0] == 0xC0 {
                &bytes[..2]
            } else {
                &bytes
            });
        }
        track.extend_from_slice(&[0, 0xFF, 0x2F, 0]);
        let mut out = b"MThd\0\0\0\x06\0\0\0\x01\x01\xE0MTrk".to_vec();
        out.extend_from_slice(&(track.len() as u32).to_be_bytes());
        out.extend_from_slice(&track);
        out
    }
}

fn variable_length(out: &mut Vec<u8>, value: u32) {
    for shift in [21, 14, 7] {
        if value >> shift > 0 {
            out.push((value >> shift & 127) as u8 | 128);
        }
    }
    out.push((value & 127) as u8);
}

fn synthesize(font: Font, midi: &[u8], score: &Path, sound: &Path) -> Result<(), String> {
    std::fs::write(score, midi).map_err(|e| format!("can not write {}: {e}", score.display()))?;
    let part = sound.with_extension("part");
    let run = Command::new("fluidsynth")
        .args([
            "-ni", "-q", "-R", "0", "-C", "0", "-r", "48000", "-g", "0.5",
        ])
        .args([
            "-o",
            "synth.midi-bank-select=gs",
            "-o",
            "synth.dynamic-sample-loading=1",
        ])
        .args(["-O", "float", "-T", "wav", "-F"])
        .arg(&part)
        .arg(font.file())
        .arg(score)
        .output()
        .map_err(|e| format!("can not start fluidsynth: {e}"))?;
    if !run.status.success() {
        return Err(format!(
            "fluidsynth: {}",
            String::from_utf8_lossy(&run.stderr)
        ));
    }
    std::fs::rename(&part, sound).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_waits_take_more_bytes() {
        let mut out = Vec::new();
        variable_length(&mut out, 0);
        variable_length(&mut out, 200);
        variable_length(&mut out, 100_000);
        assert_eq!(out, [0, 0x81, 0x48, 0x86, 0x8D, 0x20]);
    }
}
