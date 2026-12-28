//! The players: sections that hold and swell notes from recorded sustains, and instruments
//! that are struck or plucked. Tuning and attack of every recording are measured or listed
//! here, because the file names do not always tell the truth.

use std::sync::Arc;

use rayon::prelude::*;

use crate::dsp::{
    Biquad, Rng, SR, curve, db, envelope, filter, mix, read, rms, samples, semitones, smooth,
};
use crate::mixer::{Spot, Stem, at, wobble};
use crate::sample::{Library, Stereo};

/// A note of a part. Time and length are seconds of the film.
#[derive(Debug, Clone, Copy)]
pub struct Note {
    pub at: f32,
    pub len: f32,
    pub midi: f32,
    /// 0 to 1, on top of the dynamics of the phrase.
    pub force: f32,
}

/// A recorded note that can be held.
#[derive(Debug)]
struct Tone {
    midi: f32,
    sound: Arc<Stereo>,
    /// Seconds until the player has reached the note.
    begin: f32,
    /// Brings the sustain to the same loudness as all other tones.
    gain: f32,
    /// A part of the sustain that can be repeated.
    cycle: Option<(f32, f32)>,
}

/// How a section is seated and how loud it is in the orchestra.
#[derive(Debug, Clone, Copy)]
pub struct Seat {
    pub pan: f32,
    pub width: f32,
    pub db: f32,
    pub stage: f32,
    pub sky: f32,
}

impl Seat {
    pub fn spot(&self, time: f32) -> Spot {
        at(time)
            .pan(self.pan)
            .width(self.width)
            .db(self.db)
            .stage(self.stage)
            .sky(self.sky)
    }
}

/// Players that hold notes. The layers go from soft to loud.
#[derive(Debug)]
pub struct Section {
    layers: Vec<Vec<Tone>>,
    pub seat: Seat,
    /// Decibels between the softest and the loudest playing.
    range: f32,
}

/// How a line is played.
#[derive(Debug, Clone, Copy)]
pub struct Touch {
    pub attack: f32,
    pub release: f32,
    /// How much a note grows and falls within itself, 0 to 1.
    pub swell: f32,
    /// Prefers recordings of other pitches, so that a second desk does not double the first.
    pub desk: f32,
    /// Notes this close to the one before are slurred.
    pub slur: bool,
}

pub const LEGATO: Touch = Touch {
    attack: 0.09,
    release: 0.16,
    swell: 0.12,
    desk: 0.0,
    slur: true,
};
pub const PAD: Touch = Touch {
    attack: 0.55,
    release: 0.7,
    swell: 0.1,
    desk: 0.0,
    slur: false,
};
pub const MARCATO: Touch = Touch {
    attack: 0.02,
    release: 0.14,
    swell: 0.0,
    desk: 0.0,
    slur: false,
};

impl Touch {
    pub fn attack(mut self, seconds: f32) -> Self {
        self.attack = seconds;
        self
    }

    pub fn release(mut self, seconds: f32) -> Self {
        self.release = seconds;
        self
    }

    pub fn desk(mut self, shift: f32) -> Self {
        self.desk = shift;
        self
    }

    pub fn swell(mut self, amount: f32) -> Self {
        self.swell = amount;
        self
    }
}

fn weighted(x: &Stereo) -> Vec<f32> {
    let mut mid = x.mid();
    filter(
        &mut mid,
        &[Biquad::highpass(70.0, 0.6), Biquad::high_shelf(1700.0, 3.0)],
    );
    mid
}

impl Section {
    /// `layers` lists the recordings from soft to loud: the measured pitch and the file.
    pub fn new(lib: &Library, seat: Seat, range: f32, layers: &[Vec<(f32, String)>]) -> Self {
        Self::with_cycle(lib, seat, range, layers, None)
    }

    pub fn with_cycle(
        lib: &Library,
        seat: Seat,
        range: f32,
        layers: &[Vec<(f32, String)>],
        cycle: Option<(f32, f32)>,
    ) -> Self {
        let layers = layers
            .iter()
            .map(|layer| {
                layer
                    .par_iter()
                    .map(|(midi, name)| {
                        let sound = Arc::new(lib.get(name));
                        let levels = envelope(&weighted(&sound), 480);
                        let from = levels.len() / 5;
                        let mut middle = levels[from..(levels.len() * 3 / 5).max(from)].to_vec();
                        middle.sort_by(f32::total_cmp);
                        let level = middle
                            .get(middle.len() / 2)
                            .copied()
                            .unwrap_or(1.0)
                            .max(1e-5);
                        let begin = levels.iter().position(|v| *v > 0.45 * level).unwrap_or(0)
                            as f32
                            * 0.01;
                        Tone {
                            midi: *midi,
                            sound,
                            begin,
                            gain: 0.1 / level,
                            cycle,
                        }
                    })
                    .collect()
            })
            .collect();
        Self {
            layers,
            seat,
            range,
        }
    }

    fn tone(&self, layer: usize, midi: f32) -> Option<&Tone> {
        self.layers.get(layer)?.iter().min_by(|a, b| {
            let far = |t: &Tone| {
                // Stretching a recording up sounds worse than slowing it down.
                let d = midi - t.midi;
                if d > 0.0 { d * 1.25 } else { -d }
            };
            far(a).total_cmp(&far(b))
        })
    }

    /// Plays a line. `dynamics` lists the loudness of the phrase from 0 to 1 as
    /// `(second, value)`.
    pub fn play(&self, stem: &mut Stem, notes: &[Note], dynamics: &[(f32, f32)], touch: Touch) {
        let voices: Vec<(Stereo, Spot)> = notes
            .par_iter()
            .enumerate()
            .map(|(i, note)| {
                let mut rng = Rng::new(seed_of(notes, touch) + i as u64);
                let slurred = touch.slur
                    && i > 0
                    && (note.at - notes[i - 1].at - notes[i - 1].len).abs() < 0.03
                    && notes[i - 1].midi != note.midi;
                self.voice(note, dynamics, touch, slurred, &mut rng)
            })
            .collect();
        for (voice, spot) in &voices {
            stem.put(voice, *spot);
        }
    }

    fn voice(
        &self,
        note: &Note,
        dynamics: &[(f32, f32)],
        touch: Touch,
        slurred: bool,
        rng: &mut Rng,
    ) -> (Stereo, Spot) {
        const STEP: usize = 64;
        let attack = if slurred {
            touch.attack.min(0.08)
        } else {
            touch.attack
        };
        // The ear hears a slow attack start when it is about half way up.
        let early = attack * 0.4;
        let start = note.at - early + wobble(rng, 0.006);
        let length = note.len + early + touch.release;
        let n = samples(length);
        let detune = wobble(rng, 0.025);
        let mut out = Stereo::silence(n + STEP);
        let top = self.layers.len().saturating_sub(1) as f32;
        let level = |t: f32| {
            let x = ((t - early) / note.len.max(0.05)).clamp(0.0, 1.0);
            let shape = 1.0 - touch.swell * (1.0 - (std::f32::consts::PI * x.powf(0.7)).sin());
            (curve(dynamics, start + t) * note.force * shape).clamp(0.0, 1.0)
        };
        let ends = |t: f32| smooth(0.0, attack, t) * smooth(length, length - touch.release, t);
        for layer in 0..self.layers.len() {
            let Some(tone) = self.tone(layer, note.midi + touch.desk) else {
                continue;
            };
            let weight = |t: f32| {
                let place = level(t) * top;
                let near = (1.0 - (place - layer as f32).abs()).max(0.0);
                let loud = db(self.range * (level(t) - 1.0));
                (near * std::f32::consts::FRAC_PI_2).sin() * loud * ends(t) * tone.gain
            };
            if (0..=n / STEP).all(|i| weight((i * STEP) as f32 / SR) < 1e-6) {
                continue;
            }
            let ratio = f64::from(semitones(note.midi - tone.midi + detune));
            // A slurred note starts within the tone, a new one at its attack.
            let skip = if slurred {
                tone.begin + 0.12
            } else {
                (tone.begin - early).max(0.0)
            };
            let mut position = f64::from((skip + rng.range(0.0, 0.01)) * SR);
            let cycle = tone
                .cycle
                .map(|(a, b)| (f64::from(a * SR), f64::from(b * SR)));
            for block in 0..=n / STEP {
                let from = block * STEP;
                let (a, b) = (weight(from as f32 / SR), weight((from + STEP) as f32 / SR));
                for k in 0..STEP.min(out.len() - from) {
                    let gain = mix(a, b, k as f32 / STEP as f32);
                    out.l[from + k] += read(&tone.sound.l, position) * gain;
                    out.r[from + k] += read(&tone.sound.r, position) * gain;
                    position += ratio;
                    if let Some((a, b)) = cycle
                        && position >= b
                    {
                        position -= b - a;
                    }
                }
            }
        }
        (out, self.seat.spot(start))
    }
}

/// Every part gets its own small inaccuracies, and always the same ones.
fn seed_of(notes: &[Note], touch: Touch) -> u64 {
    let sum: f32 = notes.iter().take(9).map(|n| n.at * 7.3 + n.midi).sum();
    u64::from((sum + touch.desk * 31.7).to_bits()) * 1009
}

/// A recorded note that rings by itself.
#[derive(Debug)]
struct Strike {
    midi: f32,
    /// The force it was played with.
    force: f32,
    sound: Stereo,
}

/// Struck and plucked instruments.
#[derive(Debug)]
pub struct Struck {
    strikes: Vec<Strike>,
    pub seat: Seat,
    /// How far low and high notes sit apart in the picture.
    pub spread: f32,
}

impl Struck {
    /// The measured pitch, the force it was played with and the file.
    pub fn new(lib: &Library, seat: Seat, spread: f32, files: &[(f32, f32, String)]) -> Self {
        let strikes = files
            .par_iter()
            .map(|(midi, force, name)| {
                let sound = lib.hit(name);
                Strike {
                    midi: *midi,
                    force: *force,
                    sound: level_out(sound),
                }
            })
            .collect();
        Self {
            strikes,
            seat,
            spread,
        }
    }

    /// An instrument whose notes lie one after the other in one file, listed in a JSON table.
    pub fn sprite(lib: &Library, seat: Seat, spread: f32, audio: &str, table: &str) -> Self {
        let sound = lib.raw(audio);
        let text = std::fs::read_to_string(lib.path(table)).unwrap_or_default();
        let strikes: Vec<Strike> = text
            .split("\"root\"")
            .skip(1)
            .filter_map(|zone| {
                let number = |key: &str| {
                    let rest = if key.is_empty() {
                        zone
                    } else {
                        &zone[zone.find(key)? + key.len()..]
                    };
                    let rest = rest.trim_start_matches(['"', ':', ' ']);
                    let end = rest
                        .find(|c: char| !c.is_ascii_digit() && c != '.')
                        .unwrap_or(rest.len());
                    rest[..end].parse::<f32>().ok()
                };
                let (from, to) = (number("\"start\"")? / SR, number("\"end\"")? / SR);
                let mut part = sound.cut(from, to).fade(0.0, 0.05);
                part.lead = part.onset();
                Some(Strike {
                    midi: number("")?,
                    force: number("\"velocity\"")?,
                    sound: level_out(part),
                })
            })
            .collect();
        if strikes.is_empty() {
            lib.report(format!("no notes in {table}"));
        }
        Self {
            strikes,
            seat,
            spread,
        }
    }

    /// Plays one note. It is damped after `len` seconds; force sets level and timbre.
    pub fn strike(&self, stem: &mut Stem, note: Note, rng: &mut Rng) {
        let force = (note.force + wobble(rng, 0.025)).clamp(0.02, 1.0);
        let cost = |s: &Strike| (s.midi - note.midi).abs() + 6.0 * (s.force - force.max(0.4)).abs();
        let best = self.strikes.iter().map(cost).fold(f32::INFINITY, f32::min);
        let near: Vec<&Strike> = self
            .strikes
            .iter()
            .filter(|s| cost(s) < best + 0.6)
            .collect();
        let Some(strike) = near.get(rng.below(near.len())) else {
            return;
        };
        let ratio = semitones(note.midi - strike.midi + wobble(rng, 0.012));
        let seconds = (note.len + 0.3).min(strike.sound.seconds() / ratio);
        // Soft playing is not only quieter but duller.
        let bright = 700.0 * 2_f32.powf(5.2 * force) + crate::dsp::hertz(note.midi) * 1.5;
        let sound = strike
            .sound
            .cut(0.0, seconds * ratio)
            .repitch(ratio)
            .fade(0.0, 0.28_f32.min(seconds * 0.5))
            .filter(&[Biquad::lowpass(bright.min(20_000.0), 0.6)]);
        let side = self.seat.pan + self.spread * ((note.midi - 66.0) / 30.0).clamp(-1.0, 1.0);
        let spot = self
            .seat
            .spot(note.at)
            .pan(side)
            .db(40.0 * (force.powf(0.6) - 1.0));
        stem.put(&sound, spot);
    }

    pub fn play(&self, stem: &mut Stem, notes: &[Note]) {
        let mut rng = Rng::new(seed_of(notes, LEGATO));
        for note in notes {
            let late = wobble(&mut rng, 0.004);
            self.strike(
                stem,
                Note {
                    at: note.at + late,
                    ..*note
                },
                &mut rng,
            );
        }
    }
}

/// Brings the first half second to a common loudness.
fn level_out(sound: Stereo) -> Stereo {
    let mut head = weighted(&sound.cut(sound.lead, sound.lead + 0.5));
    head.truncate(samples(0.5));
    let gain = 0.1 / rms(&head).max(1e-5);
    sound.gain(gain)
}
