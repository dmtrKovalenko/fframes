//! The music. One idea: the call of the bird, seven notes and a rest where the eighth
//! belongs. The tune asks for that note for ninety seconds, and gets it when the last pebble
//! fits. Until then the music never rests on a D major chord.

use rayon::prelude::*;

use crate::action::{AFTER, TOP};
use crate::band::Band;
use crate::clock::{
    ALL_RISE, BEAT, BLACK, BURST, CALL, CAUGHT, CLICK, COMPLETE, FALL, FALTER, GOLD, HOME, HUSH,
    IGNITION, LEVELS, LIFT, LOCKS, NEXT_KEYS, PULL, REPLY_KEYS, REVEAL, SHAKE, SNAP, SPLASH, STARS,
    STREAM, TAKEOFF, TAUT, TIE, TOUCHES, UNFOLD, bar, lock,
};
use crate::dsp::{Biquad, Rng, curve, db, mix, smooth};
use crate::midi::{Font, Voice, voice};
use crate::mixer::{Stem, at};
use crate::orchestra::{LEGATO, MARCATO, Note, PAD, Seat, Touch};
use crate::sample::Library;

/// The call: A D E F# A G E.
const CALL_NOTES: [f32; 7] = [69.0, 74.0, 76.0, 78.0, 81.0, 79.0, 76.0];
/// The note that is missing: D.
const MISSING: f32 = 74.0;

/// Loudness from 0 to 1 at some seconds of the film.
type Phrase<'a> = &'a [(f32, f32)];

/// Reads a line: `A4:1 D5:0.5 -:1 G3+B3:2` are pitches (or `-` for a rest) with their length
/// in beats, starting at a bar. A `!` after the pitch is an accent.
fn parse(start: f32, text: &str) -> Result<Vec<Note>, String> {
    let mut now = bar(start);
    let mut notes = Vec::new();
    let mut length = 1.0;
    for word in text.split_whitespace() {
        let (pitches, beats) = word.split_once(':').unwrap_or((word, ""));
        if !beats.is_empty() {
            length = beats
                .parse::<f32>()
                .map_err(|_| format!("no length in `{word}`"))?;
        }
        let len = length * BEAT;
        if pitches != "-" {
            for name in pitches.split('+') {
                let (name, force) = name.strip_suffix('!').map_or((name, 0.85), |n| (n, 1.0));
                let midi = pitch(name).ok_or_else(|| format!("no pitch in `{word}`"))?;
                notes.push(Note {
                    at: now,
                    len,
                    midi,
                    force,
                });
            }
        }
        now += len;
    }
    Ok(notes)
}

fn pitch(name: &str) -> Option<f32> {
    let step = match name.chars().next()? {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = &name[1..];
    let sharp = i32::from(rest.starts_with('#')) - i32::from(rest.starts_with('b'));
    let octave: i32 = rest.trim_start_matches(['#', 'b']).parse().ok()?;
    Some((12 * (octave + 1) + step + sharp) as f32)
}

fn up(notes: Vec<Note>, semitones: f32) -> Vec<Note> {
    notes
        .into_iter()
        .map(|n| Note {
            midi: n.midi + semitones,
            ..n
        })
        .collect()
}

const fn seat(pan: f32, width: f32, db: f32, stage: f32, sky: f32) -> Seat {
    Seat {
        pan,
        width,
        db,
        stage,
        sky,
    }
}

const CELESTA: Voice = voice(Font::MuseScore, 0, 8);
const TUBULAR: Voice = voice(Font::MuseScore, 0, 14);
const TREMOLO: [(u8, f32); 5] = [(20, -0.45), (25, -0.1), (30, 0.2), (40, 0.45), (50, 0.55)];

struct Conductor<'a> {
    lib: &'a Library,
    band: &'a Band,
}

impl Conductor<'_> {
    fn line(&self, start: f32, text: &str) -> Vec<Note> {
        parse(start, text).unwrap_or_else(|problem| {
            self.lib.report(format!("bar {start}: {problem}"));
            Vec::new()
        })
    }

    /// Four voices of a choir, each sung by two groups that are never quite together.
    /// The text of a voice may be empty.
    fn choir(&self, stem: &mut Stem, start: f32, voices: [&str; 4], phrase: Phrase, sky: f32) {
        let places = [-0.45, -0.15, 0.2, 0.45];
        for (text, pan) in voices.iter().zip(places) {
            let notes = self.line(start, text);
            for (font, cents, late, side, db) in [
                (Font::MuseScore, 5.0, -0.02, -0.12, 0.0),
                (Font::Fluid, -6.0, 0.022, 0.12, -2.0),
            ] {
                voice(font, 0, 52)
                    .cents(cents + pan * 3.0)
                    .late(late + pan * 0.012)
                    .overlap(0.12)
                    .tone(1000.0, 11_000.0)
                    .play(
                        self.lib,
                        stem,
                        &notes,
                        phrase,
                        seat(pan + side, 0.7, db - 5.0, -1.0, sky),
                    );
            }
        }
    }

    /// Violins, second violins, violas, celli and basses, from the recorded sections with
    /// the strings of the soundfont underneath.
    fn strings(&self, stem: &mut Stem, start: f32, parts: [&str; 5], phrase: Phrase, touch: Touch) {
        let band = self.band;
        for (i, text) in parts.iter().enumerate() {
            let notes = self.line(start, text);
            if notes.is_empty() {
                continue;
            }
            match i {
                0 => band.violins.play(stem, &notes, phrase, touch),
                1 => band.violins.play(stem, &notes, phrase, touch.desk(3.0)),
                2 => band.violas.play(stem, &notes, phrase, touch),
                3 => band.celli.play(stem, &notes, phrase, touch),
                _ => band.basses.play(stem, &notes, phrase, touch),
            }
            let (bank, pan) = TREMOLO[i];
            voice(Font::MuseScore, bank, 49)
                .cents(-3.0)
                .overlap(touch.release * 0.6)
                .tone(1200.0, 10_000.0)
                .play(
                    self.lib,
                    stem,
                    &notes,
                    phrase,
                    seat(pan, 0.7, -9.0, -2.0, -60.0),
                );
        }
    }

    /// The same five sections, bow hairs trembling.
    fn tremolo(&self, stem: &mut Stem, start: f32, parts: [&str; 5], phrase: Phrase, db: f32) {
        for (text, (bank, pan)) in parts.iter().zip(TREMOLO) {
            voice(Font::MuseScore, bank, 44)
                .tone(1500.0, 13_000.0)
                .play(
                    self.lib,
                    stem,
                    &self.line(start, text),
                    phrase,
                    seat(pan, 0.7, db, -2.0, -60.0),
                );
        }
    }

    fn celesta(&self, stem: &mut Stem, notes: &[Note], db: f32, sky: f32) {
        CELESTA.tone(5000.0, 12_000.0).play(
            self.lib,
            stem,
            notes,
            &[(0.0, 1.0)],
            seat(-0.25, 0.8, db, -4.0, sky),
        );
    }

    /// Struck by hand, louder and louder (or softer): kettledrums between two moments.
    fn roll(&self, stem: &mut Stem, midi: f32, from: f32, to: f32, phrase: Phrase, db: f32) {
        let mut rng = Rng::new((from * 97.0) as u64);
        let mut t = from;
        while t < to {
            let force = curve(phrase, t) * rng.range(0.85, 1.0);
            let spot = Note {
                at: t,
                len: 0.5,
                midi,
                force,
            };
            let mut part = Stem::between(t - 0.05, t + 1.0);
            self.band.timpani.strike(&mut part, spot, &mut rng);
            stem.add(&part.ride(|_| crate::dsp::db(db)));
            t += rng.range(0.052, 0.066);
        }
    }

    fn kettle(&self, stem: &mut Stem, hits: &[(f32, &str, f32)]) {
        let mut rng = Rng::new(hits.len() as u64 + 77);
        for (time, name, force) in hits {
            if let Some(midi) = pitch(name) {
                self.band.timpani.strike(
                    stem,
                    Note {
                        at: *time,
                        len: 2.2,
                        midi,
                        force: *force,
                    },
                    &mut rng,
                );
            }
        }
    }

    /// A concert bass drum. Force picks the recording and the level.
    fn drum(&self, stem: &mut Stem, time: f32, force: f32) {
        let name = match force {
            f if f > 0.85 => "bdrum_fff_1",
            f if f > 0.65 => "bdrum_fff_2",
            f if f > 0.45 => "bdrum_ff_1",
            f if f > 0.25 => "bdrum_mp_1",
            _ => "bdrum_mp_2",
        };
        let hit = self.lib.hit(&format!(
            "vsco-2/VSCO-2-CE/VSCO 1 Percussion/drums/bass/{name}.wav"
        ));
        stem.put(
            &hit,
            at(time)
                .db(36.0 * (force - 1.0) - 4.0)
                .pan(-0.08)
                .stage(-2.0),
        );
    }

    /// Big skins: low toms and the bass drum, close together but not at once.
    fn taiko(&self, stem: &mut Stem, time: f32, force: f32, rng: &mut Rng) {
        let db = 30.0 * (force - 1.0);
        for (name, ratio, level, pan) in [
            ("sonic-pi/drum_tom_lo_hard.flac", 0.62, -6.0, -0.4),
            ("sonic-pi/drum_tom_lo_hard.flac", 0.55, -7.0, 0.42),
            ("sonic-pi/drum_tom_mid_hard.flac", 0.58, -10.0, 0.1),
        ] {
            let bright = Biquad::lowpass(700.0 + 3800.0 * force * force, 0.6);
            let hit = self
                .lib
                .hit(name)
                .repitch(ratio * rng.range(0.97, 1.03))
                .filter(&[bright]);
            stem.put(
                &hit,
                at(time + rng.range(0.0, 0.012))
                    .db(db + level)
                    .pan(pan)
                    .stage(-1.0),
            );
        }
        self.drum(stem, time, 0.55 + 0.35 * force);
    }

    /// A cymbal that swells into a moment.
    fn swell(&self, stem: &mut Stem, peak: f32, seconds: f32, db: f32) {
        let mut wave = self
            .lib
            .get("asset-library/Effects/Moments/Riser-Cymbal-Swell.ogg");
        let levels = crate::dsp::envelope(&wave.mid(), 4800);
        let top = levels
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0.0, |(i, _)| i as f32 * 0.1);
        let from = (top - seconds).max(0.0);
        wave = wave
            .cut(from, top + 1.6)
            .fade(seconds * 0.8, 1.4)
            .peak_at(0.0)
            .lead(top - from);
        stem.put(&wave, at(peak).db(db).stage(-6.0));
    }

    fn crash(&self, stem: &mut Stem, time: f32, db: f32) {
        for (name, pan) in [
            ("tiny-orchestra/cymbal/crash1.mp3", -0.35),
            ("tiny-orchestra/cymbal/crash2.mp3", 0.3),
        ] {
            stem.put(&self.lib.hit(name), at(time).db(db).pan(pan).stage(-3.0));
        }
    }

    // ---- 0: the prompt -----------------------------------------------------------------

    /// Falling: every tumbling note comes sooner than the one before, as gravity has it.
    fn fall(&self) -> Stem {
        let mut stem = Stem::between(3.0, SPLASH + 4.0);
        let phrase = [
            (3.7, 0.0),
            (4.9, 0.16),
            (FALL, 0.2),
            (7.4, 0.24),
            (9.6, 0.42),
            (9.9, 0.3),
        ];
        self.band.violins.play(
            &mut stem,
            &self.line(1.5, "A5:3.4"),
            &phrase,
            PAD.attack(1.2).release(0.5),
        );
        let touch = PAD.attack(0.4).release(0.1);
        self.strings(
            &mut stem,
            2.25,
            ["A5:3 F#5:2 E5:1.8", "E5:3 D5:2 C#5:1.8", "", "", ""],
            &phrase,
            touch,
        );
        self.strings(
            &mut stem,
            3.0,
            ["", "", "B3:2 A3:1.8", "G2+D3:3.8", "G1:3.8"],
            &phrase,
            touch,
        );
        self.choir(
            &mut stem,
            3.0,
            ["F#4:2 E4:1.8", "D4:2 C#4:1.8", "B3:2 A3:1.8", ""],
            &phrase,
            -4.0,
        );

        let scale = [
            93.0, 90.0, 88.0, 85.0, 83.0, 81.0, 78.0, 76.0, 73.0, 71.0, 69.0, 66.0, 64.0, 61.0,
            59.0, 57.0,
        ];
        let count = 38;
        let mut rng = Rng::new(5);
        let (mut harp, mut bells) = (Vec::new(), Vec::new());
        for i in 0..count {
            // Two steps down, one up.
            let step = i / 3 + i % 3;
            let Some(&midi) = scale.get(step) else {
                continue;
            };
            let time = FALL + 0.06 + 4.15 * ((i as f32) / count as f32).sqrt();
            let force = 0.22 + 0.2 * (i as f32 / count as f32);
            let note = Note {
                at: time,
                len: 1.6,
                midi,
                force: force * rng.range(0.8, 1.1),
            };
            if i % 3 == 1 {
                bells.push(note);
            } else {
                harp.push(note);
            }
        }
        self.band.harp.play(&mut stem, &harp);
        self.celesta(&mut stem, &bells, -13.0, -6.0);
        // The water swallows the music.
        stem.ride(|t| crate::dsp::smooth(SPLASH - 0.02, SPLASH - 0.16, t) + 0.0)
    }

    // ---- 1: one agent ------------------------------------------------------------------

    fn unfold(&self) -> Stem {
        let mut stem = Stem::between(SPLASH - 0.5, REVEAL + 3.0);
        let harp = [
            self.line(4.5, "G3:.25 D4 A4 B4 D5 A4 B4 F#5"),
            self.line(5.0, "E3:.25 B3 F#4 G4 B4 F#4 G4 D5 C#4 A4 B4 E5"),
            self.line(6.0, "B2:.25 F#3 C#4 D4 F#4 C#4 D4:.3 A4:1.5"),
        ]
        .concat();
        self.band.harp.play(&mut stem, &soften(harp, 0.5));
        // It shakes itself: a shiver of the harp and a few plucked strings.
        let mut rng = Rng::new(9);
        let shiver: Vec<Note> = (0..9)
            .map(|i| Note {
                at: SHAKE + i as f32 * 0.058,
                len: 0.5,
                midi: [81.0, 83.0][i % 2],
                force: 0.42 - 0.03 * i as f32,
            })
            .collect();
        self.band.harp.play(&mut stem, &shiver);
        let scatter: Vec<Note> = (0..6)
            .map(|i| Note {
                at: SHAKE + 0.03 + i as f32 * 0.09,
                len: 0.4,
                midi: [76.0, 81.0, 78.0, 73.0, 69.0, 64.0][i],
                force: rng.range(0.25, 0.4),
            })
            .collect();
        self.band.pizzicato.play(&mut stem, &scatter);
        let bells = [
            self.line(4.5, "-:.75 B5:.5 -:.25 F#6:.5"),
            self.line(5.0, "-:.5 G5:.5 D6:1 -:.25 E6:.5"),
            self.line(6.0, "-:.5 D6:.5 F#6:.75 A6:1"),
        ]
        .concat();
        self.celesta(&mut stem, &soften(bells, 0.42), -12.0, -10.0);
        self.band.pizzicato.play(
            &mut stem,
            &soften(self.line(4.5, "G2:2 E2:2 C#3:2 B2:1"), 0.45),
        );
        let phrase = [
            (UNFOLD, 0.0),
            (12.4, 0.2),
            (14.2, 0.27),
            (14.6, 0.18),
            (15.6, 0.24),
            (16.6, 0.16),
            (REVEAL + 0.1, 0.0),
        ];
        self.strings(
            &mut stem,
            4.5,
            [
                "",
                "A4:2 F#4:2 E4:2 A4:2 B4:2",
                "D4:2 G3:2 C#4:2 D4:2 E4:2",
                "G3:2 E3:2 A2:2 B2+F#3:2 A3:2",
                "",
            ],
            &phrase,
            PAD.attack(0.5),
        );
        self.band.clarinet.play(
            &mut stem,
            &self.line(5.0, "-:1.5 B4:.25 D5:.25 E5:1"),
            &[(12.0, 0.3), (14.4, 0.34)],
            LEGATO,
        );
        self.band.flute.play(
            &mut stem,
            &self.line(6.0, "-:.75 F#5:.25 A5:.5 E5:1"),
            &[(15.0, 0.3), (16.2, 0.3), (16.9, 0.0)],
            LEGATO,
        );
        stem
    }

    /// The moon in pieces. The horn tries the first notes of a tune and can not finish it.
    fn reveal(&self) -> Stem {
        let mut stem = Stem::between(REVEAL - 0.5, TAKEOFF + 5.0);
        let phrase = [
            (REVEAL, 0.05),
            (18.4, 0.42),
            (20.0, 0.36),
            (21.0, 0.5),
            (22.3, 0.18),
            (23.0, 0.0),
        ];
        self.strings(
            &mut stem,
            7.0,
            [
                "C#5:2 B4:2 D5:2 C#5:2",
                "F#4:4 G4:1 F#4:1 E4:1 C#4:1",
                "D4:3 C#4:1 B3:3 A#3:1",
                "B2+F#3:2 G2+D3:2 E2+B2:2 F#2+C#3:2",
                "B1:2 G1:2 E1:2 F#1:2",
            ],
            &phrase,
            PAD.attack(0.7).release(0.8),
        );
        let far = [
            (REVEAL, 0.0),
            (18.9, 0.34),
            (21.2, 0.46),
            (22.4, 0.2),
            (23.0, 0.0),
        ];
        self.choir(
            &mut stem,
            7.0,
            [
                "F#4:4 G4:2 F#4:2",
                "D4:4 E4:2 C#4:2",
                "B3:4 B3:3 A#3:1",
                "F#3:2 G2:2 B2:2 F#2:2",
            ],
            &far,
            0.0,
        );
        let horn = [
            self.line(7.25, "A3:.75 D4:2.25"),
            self.line(8.0, "E4:.75 F#4:1.25 E4:.75 C#4:1.25"),
        ]
        .concat();
        self.band.horns.play(
            &mut stem,
            &horn,
            &[(REVEAL, 0.45), (20.6, 0.62), (22.4, 0.3)],
            LEGATO.attack(0.12).release(0.5),
        );
        self.kettle(&mut stem, &[(REVEAL, "B2", 0.4), (bar(8.0), "E3", 0.3)]);
        self.drum(&mut stem, REVEAL, 0.42);
        stem
    }

    fn flight(&self) -> Stem {
        let mut stem = Stem::between(TAKEOFF - 0.5, PULL + 4.0);
        let waves = self.line(
            9.0,
            "G2:.25 D3 B3 F#4 A4 F#4 B3 D3 G2 E3 C#4 A4 B4 A4 C#4 E3 \
             F#2 C#3 A3 E4 A4 E4 A3 C#3 B2 F#3 D4 A4 C#5 A4 D4 F#3 E3 B3 F#4 G4 B4:1.5",
        );
        self.band
            .piano
            .play(&mut stem, &soften(waves.clone(), 0.34));
        self.band.harp.play(
            &mut stem,
            &soften(waves.into_iter().step_by(2).collect(), 0.42),
        );
        let phrase = [
            (TAKEOFF, 0.12),
            (24.0, 0.42),
            (26.4, 0.52),
            (27.6, 0.34),
            (28.8, 0.2),
        ];
        self.strings(
            &mut stem,
            9.0,
            [
                "B4:1.5 D5:.5 C#5:1 E5:1 C#5:1.5 A4:.5 D5:1 F#5:1 E5:2",
                "F#4:2 A4:2 A4:2 A4:2 G4:2",
                "D4:2 C#4:2 C#4:2 D4:2 B3:2",
                "G2+D3:2 G2+E3:2 F#2+A3:2 B2+F#3:2 E2+B2:2",
                "G1:2 G1:2 F#1:2 B1:2 E1:2",
            ],
            &phrase,
            LEGATO.attack(0.16).release(0.3),
        );
        let song = self.line(9.0, "B5:1.5 D6:.5 C#6:1 E6:1 C#6:1.5 A5:.5 D6:1 F#6:1 E6:2");
        self.band.flute.play(
            &mut stem,
            &song,
            &[(TAKEOFF, 0.1), (24.5, 0.4), (26.6, 0.5), (28.6, 0.1)],
            LEGATO,
        );
        for (time, midi) in TOUCHES
            .into_iter()
            .zip([76.0, 81.0, 85.0, 88.0, 90.0, 93.0])
        {
            let note = Note {
                at: time,
                len: 2.5,
                midi,
                force: 0.55,
            };
            self.band.harp.play(&mut stem, &[note]);
            self.celesta(&mut stem, &[Note { force: 0.5, ..note }], -12.0, -4.0);
        }
        stem
    }

    /// The thread pulls the harmony apart: the basses sink, the violins climb, a semitone per beat.
    fn pull(&self) -> Stem {
        let mut stem = Stem::between(TIE, SNAP + 0.45);
        let phrase = [(PULL - 0.3, 0.12), (30.0, 0.3), (31.3, 0.6), (SNAP, 1.0)];
        let parts = [
            "E5:1 F5:1 F#5:1 G5:1 G#5:1 A5:.5 A#5:.5",
            "E4:1 F4:1 F#4:1 G4:1 G#4:1 A4:.5 A#4:.5",
            "G3+B3:6",
            "E3:1 D#3:1 D3:1 C#3:1 C3:1 B2:1",
            "E2:1 D#2:1 D2:1 C#2:1 C2:1 B1:1",
        ];
        self.tremolo(&mut stem, 11.5, parts, &phrase, -3.0);
        self.strings(&mut stem, 11.5, parts, &phrase, LEGATO.release(0.05));
        self.band.horns.play(
            &mut stem,
            &self.line(12.0, "E3+B3:2 F#3+C4:2"),
            &[(30.0, 0.2), (SNAP, 0.95)],
            LEGATO.release(0.04),
        );
        self.band.trombones.play(
            &mut stem,
            &self.line(12.5, "C3+G#3:1 B2+G3:1"),
            &[(31.2, 0.2), (SNAP, 1.0)],
            LEGATO.release(0.04),
        );
        self.roll(
            &mut stem,
            40.0,
            30.0,
            SNAP - 0.03,
            &[(30.0, 0.1), (SNAP, 0.95)],
            -4.0,
        );
        stem
    }

    /// After the snap: one low string player, far away from everybody.
    fn alone(&self) -> Stem {
        let mut stem = Stem::between(SNAP, CALL + 3.0);
        let song = self.line(13.3, "D4:.85 C#4:.75 A3:1.6");
        self.band.bass_solo.play(
            &mut stem,
            &song,
            &[(33.0, 0.35), (33.9, 0.55), (34.6, 0.5), (35.3, 0.0)],
            LEGATO.attack(0.14).release(0.5),
        );
        stem
    }

    // ---- 2: seven, and seven, and seven ------------------------------------------------

    /// The call. Every answer leaves a note behind, and the notes add up to a chord that
    /// wants to go home.
    fn call(&self) -> Stem {
        let mut stem = Stem::between(CALL - 0.5, LEVELS[0] + 4.0);
        let call: Vec<Note> = CALL_NOTES
            .iter()
            .enumerate()
            .map(|(i, &midi)| Note {
                at: CALL + i as f32 * BEAT,
                len: 1.4,
                midi,
                force: 0.36 + 0.02 * i as f32,
            })
            .collect();
        self.band.piano.play(&mut stem, &call);
        let answers: Vec<Note> = [88.0, 90.0, 95.0, 97.0, 88.0, 86.0, 95.0]
            .into_iter()
            .zip(&call)
            .map(|(midi, note)| Note {
                at: note.at + BEAT / 2.0,
                len: 2.0,
                midi,
                force: 0.5,
            })
            .collect();
        self.celesta(&mut stem, &answers, -9.0, -3.0);
        self.band
            .glockenspiel
            .play(&mut stem, &soften(answers, 0.26));
        let grow = |from: f32| {
            [
                (from, 0.0),
                (from + 1.2, 0.2),
                (38.7, 0.26),
                (39.7, 0.34),
                (40.3, 0.0),
            ]
        };
        let hold = PAD.attack(0.5).release(0.5);
        let strings = &self.band;
        strings.violins.play(
            &mut stem,
            &self.line(14.0, "-:.5 A5:7.6"),
            &grow(35.3),
            hold,
        );
        strings.violins.play(
            &mut stem,
            &self.line(14.25, "-:.5 D5:4.5 C#5:2.1"),
            &grow(35.9),
            hold.desk(3.0),
        );
        strings.violas.play(
            &mut stem,
            &self.line(14.5, "-:.5 E4:5.6"),
            &grow(36.5),
            hold,
        );
        strings.celli.play(
            &mut stem,
            &self.line(14.75, "-:.5 B3:4.6"),
            &grow(37.2),
            hold,
        );
        strings.violas.play(
            &mut stem,
            &self.line(15.0, "-:.5 F#4:3.6"),
            &grow(37.8),
            hold.desk(3.0),
        );
        strings.celli.play(
            &mut stem,
            &self.line(15.25, "G2+D3:1 A2+G3:2"),
            &grow(38.0),
            hold,
        );
        strings
            .basses
            .play(&mut stem, &self.line(15.25, "G1:1 A1:2"), &grow(38.0), hold);
        stem
    }

    /// The tree. The tune plays against itself at several speeds: once per beat in the
    /// horns, and seven notes per bar, per half bar, per beat and faster in the bells.
    fn tree(&self) -> Stem {
        let mut stem = Stem::between(LEVELS[0] - 0.5, BURST + 1.0);
        let phrase = [
            (40.0, 0.2),
            (42.5, 0.32),
            (45.0, 0.45),
            (47.5, 0.6),
            (50.0, 0.76),
            (COMPLETE, 1.0),
        ];
        let last = LEGATO.attack(0.14).release(0.05);
        self.strings(
            &mut stem,
            16.0,
            [
                "-:8 A4:1 D5:1 E5:1 F#5:1 A5:1 G5:1 E5:1 -:1 A5:1 B5:1 C#6:1 D6:1 E6:1",
                "-:4 E4:2 A4:2 B4:2 D5:2 B4:2 E5:2 D5:2 F#5:2 G5:1",
                "D4:2 C#4:2 C#4:2 E4:2 D4:2 G4:2 F#4:2 G4:2 A4:2 B4:2 D5:1",
                "B2+F#3:2 B2+D3:2 C#3+A3:2 C#3+E3:2 D3+G3:2 D3+B3:2 \
                 E3+G3:2 E3+B3:2 F#3+A3:2 G3+B3:2 A3+D4:1",
                "B1:4 C#2:4 D2:4 E2:4 F#1:2 G1:2 A1:1",
            ],
            &phrase,
            last,
        );
        let horns = [
            self.line(16.0, "A3:1 D4 E4 F#4 A4 G4 E4"),
            self.line(18.0, "A3+A4:1 D4 E4 F#4 A4 G4 E4:1.9"),
            self.line(20.0, "A3+D4:1 D4+F#4 E4+G4 F#4+B4 A4+D5"),
        ]
        .concat();
        self.band.horns.play(
            &mut stem,
            &horns,
            &[(40.0, 0.4), (44.0, 0.55), (50.0, 0.7), (COMPLETE, 1.0)],
            last,
        );
        self.band.flute.play(
            &mut stem,
            &up(self.line(18.0, "A4:1 D5 E5 F#5 A5 G5 E5"), 12.0),
            &phrase,
            last,
        );
        self.band.trombones.play(
            &mut stem,
            &self.line(19.0, "E3+B3:4 F#3+A3:2 G3+D4:2 A3+E4:1"),
            &[(47.5, 0.35), (COMPLETE, 0.95)],
            last,
        );
        self.band.tuba.play(
            &mut stem,
            &self.line(20.0, "F#1:2 G1:2 A1:1"),
            &[(50.0, 0.5), (COMPLETE, 0.95)],
            last,
        );
        self.band.trumpets.play(
            &mut stem,
            &self.line(20.0, "A4:1 D5 E5 F#5 A5"),
            &[(50.0, 0.45), (COMPLETE, 0.95)],
            last,
        );
        self.choir(
            &mut stem,
            17.0,
            [
                "A4:4 B4:4 B4:2 E5:2 D5:2 F#5:2 G5:1",
                "E4:4 G4:4 G4:2 G4:2 A4:2 B4:2 D5:1",
                "C#4:4 D4:4 E4:4 F#4:2 G4:2 A4:1",
                "A2:4 D3:4 E3:4 F#3:2 G3:2 A3:1",
            ],
            &[
                (42.5, 0.15),
                (45.0, 0.36),
                (47.5, 0.55),
                (50.0, 0.75),
                (COMPLETE, 1.0),
            ],
            -8.0,
        );
        for (level, per_bar) in [7, 14, 28, 49, 98].into_iter().enumerate() {
            self.seven(&mut stem, level, per_bar);
        }
        // The last shimmer of the bells stands for all of them.
        for (i, &time) in LEVELS.iter().enumerate() {
            let force = 0.3 + 0.13 * i as f32;
            self.drum(&mut stem, time, force);
            let name = ["B2", "C#3", "D3", "E3", "F#2"][i];
            self.kettle(&mut stem, &[(time, name, 0.3 + 0.13 * i as f32)]);
            if i > 1 {
                self.swell(&mut stem, time, 1.4, -31.0 + 3.5 * i as f32);
            }
        }
        self.swell(&mut stem, COMPLETE - 0.04, 2.4, -13.0);
        self.roll(
            &mut stem,
            45.0,
            bar(20.5),
            COMPLETE - 0.04,
            &[(bar(20.5), 0.25), (COMPLETE, 0.9)],
            -5.0,
        );
        let stem = stem.ride(|t| crate::dsp::smooth(COMPLETE + 0.05, COMPLETE - 0.01, t));
        let mut out = Stem::between(LEVELS[0] - 0.5, BURST + 2.0);
        out.add(&stem);
        self.wave(&mut out);
        out
    }

    /// The whole tree is there, and light runs up through it: the harp from the lowest string
    /// to the highest, bells above it, and voices that open. Then even this stops.
    fn wave(&self, stem: &mut Stem) {
        let scale = [0.0, 2.0, 4.0, 5.0, 7.0, 9.0, 10.0];
        let count = 36;
        let run: Vec<Note> = (0..count)
            .map(|i| {
                let k = i as f32 / (count - 1) as f32;
                Note {
                    at: COMPLETE + (TOP - COMPLETE) * k.powf(0.92),
                    len: 1.0,
                    midi: 45.0 + 12.0 * (i / 7) as f32 + scale[i % 7],
                    force: mix(0.42, 0.8, k),
                }
            })
            .collect();
        self.band.harp.play(stem, &run);
        self.celesta(stem, &soften(run[14..].to_vec(), 0.55), -10.0, -4.0);
        self.band.glockenspiel.play(
            stem,
            &soften(
                run[24..]
                    .iter()
                    .map(|n| Note {
                        midi: n.midi.min(98.0),
                        ..*n
                    })
                    .collect(),
                0.4,
            ),
        );
        let open = [
            (COMPLETE, 0.08),
            (TOP, 0.62),
            (TOP + 0.2, 0.5),
            (TOP + 0.45, 0.0),
        ];
        let last = PAD.attack(0.25).release(0.12);
        self.choir(
            stem,
            21.25,
            ["E5:2.4", "D5:2.4", "A4:2.4", "A3:2.4"],
            &open,
            -4.0,
        );
        self.band
            .violins
            .play(stem, &self.line(21.25, "E6:2.4"), &open, last);
        self.band
            .violins
            .play(stem, &self.line(21.25, "A5:2.4"), &open, last.desk(3.0));
        self.band
            .violas
            .play(stem, &self.line(21.25, "D5:2.4"), &open, last);
    }

    /// One level of the tree: the seven notes of the call, `per_bar` of them in a bar, tossed
    /// between the bells and climbing through the octaves.
    fn seven(&self, stem: &mut Stem, level: usize, per_bar: usize) {
        let mut rng = Rng::new(70 + level as u64);
        let from = LEVELS[level];
        let bars = if level == 4 { 1.25 } else { 1.0 };
        let count = (per_bar as f32 * bars) as usize;
        let step = bar(1.0) / per_bar as f32;
        let mut hands: [Vec<Note>; 4] = Default::default();
        for i in 0..count {
            let octave: f32 = [0.0, 12.0, 0.0, 12.0, 24.0, 12.0][(i / 7) % 6];
            let midi = CALL_NOTES[i % 7] + octave.min(if level < 2 { 12.0 } else { 24.0 });
            let time = from + i as f32 * step + rng.range(-0.1, 0.1) * step;
            let swell = i as f32 / count as f32;
            let force = (0.3 + 0.07 * level as f32)
                * (0.8 + 0.35 * swell)
                * if i % 7 == 0 {
                    1.15
                } else {
                    rng.range(0.75, 1.0)
                };
            let note = Note {
                at: time,
                len: 1.2,
                midi: midi.min(98.0),
                force,
            };
            hands[if level == 0 {
                0
            } else {
                rng.below(level.min(3) + 1)
            }]
            .push(note);
        }
        let [harp, bells, glass, pluck] = hands;
        self.band.harp.play(stem, &harp);
        self.celesta(stem, &bells, -10.0, -8.0);
        self.band
            .glockenspiel
            .play(stem, &soften(up(glass, 0.0), 0.62));
        self.band.pizzicato.play(
            stem,
            &pluck
                .into_iter()
                .map(|n| Note {
                    midi: n.midi.min(84.0),
                    ..n
                })
                .collect::<Vec<_>>(),
        );
    }

    // ---- 3: the work -------------------------------------------------------------------

    /// Sixteenths of the low strings: root, root, fifth, root, third, root, fifth, root.
    fn engine(
        &self,
        stem: &mut Stem,
        start: f32,
        chords: &[(&str, &str, &str, f32)],
        phrase: Phrase,
    ) {
        let mut rng = Rng::new((start * 10.0) as u64);
        let mut time = bar(start);
        for (root, fifth, third, beats) in chords {
            let [Some(root), Some(fifth), Some(third)] = [root, fifth, third].map(|n| pitch(n))
            else {
                continue;
            };
            for i in 0..(beats * 4.0) as usize {
                let midi = [root, root, fifth, root, third, root, fifth, root][i % 8];
                let accent = [1.0, 0.62, 0.8, 0.62, 0.92, 0.62, 0.8, 0.66][i % 8];
                let force = curve(phrase, time) * accent;
                let note = Note {
                    at: time + rng.range(-0.004, 0.006),
                    len: 0.3,
                    midi,
                    force,
                };
                self.band.spiccato.strike(stem, note, &mut rng);
                if i % 2 == 0 || accent > 0.75 {
                    self.band.spiccato.strike(
                        stem,
                        Note {
                            midi: midi + 12.0,
                            force: force * 0.8,
                            ..note
                        },
                        &mut rng,
                    );
                }
                time += BEAT / 4.0;
            }
        }
    }

    fn burst(&self) -> Stem {
        let mut stem = Stem::between(BURST - 2.5, STREAM + 4.0);
        let loud = [
            (BURST, 0.95),
            (57.0, 0.85),
            (59.5, 0.95),
            (STREAM + 0.2, 0.6),
        ];
        self.engine(
            &mut stem,
            22.0,
            &[
                ("B2", "F#3", "D4", 2.0),
                ("G2", "D3", "B3", 2.0),
                ("F#2", "D3", "A3", 2.0),
                ("A2", "E3", "C#4", 2.0),
            ],
            &[(BURST, 0.95), (STREAM, 0.85)],
        );
        self.strings(
            &mut stem,
            22.0,
            [
                "F#5:2 G5:2 A5:2 C#6:1 B5:1",
                "D5:2 D5:2 F#5:2 E5:2",
                "F#4:2 G4:2 A4:2 A4:2",
                "B2+F#3:2 G2+D3:2 F#2+D3:2 A2+E3:2",
                "B1:2 G1:2 F#1:2 A1:2",
            ],
            &loud,
            LEGATO.attack(0.05).release(0.2),
        );
        self.tremolo(
            &mut stem,
            22.0,
            [
                "F#5:2 G5:2 A5:2 C#6:1 B5:1",
                "D5:2 D5:2 F#5:2 E5:2",
                "",
                "",
                "",
            ],
            &loud,
            -8.0,
        );
        let brass = MARCATO.attack(0.03).release(0.2);
        let hits = [
            (BURST, 1.0),
            (55.7, 0.72),
            (56.2, 0.8),
            (56.26, 0.95),
            (57.0, 0.72),
            (57.5, 0.95),
            (58.2, 0.75),
            (58.75, 0.95),
            (STREAM, 0.85),
        ];
        self.band.trombones.play(
            &mut stem,
            &self.line(22.0, "B2+F#3+D4:2 G2+D3+B3:2 F#2+D3+A3:2 A2+E3+C#4:2"),
            &hits,
            brass,
        );
        self.band.tuba.play(
            &mut stem,
            &self.line(22.0, "B1:2 G1:2 F#1:2 A1:2"),
            &hits,
            brass,
        );
        self.band.horns.play(
            &mut stem,
            &self.line(22.0, "D4!:1.5 F#4:.5 G4!:2 A4!:1.5 F#4:.5 E4:1 C#4:1"),
            &loud,
            LEGATO.attack(0.05),
        );
        self.band.trumpets.play(
            &mut stem,
            &self.line(23.0, "D5!:1.5 F#5:.5 E5!:2"),
            &[(57.4, 0.75), (STREAM, 0.95)],
            LEGATO.attack(0.04),
        );
        self.choir(
            &mut stem,
            22.0,
            [
                "D5:2 D5:2 F#5:2 E5:2",
                "B4:2 B4:2 A4:2 C#5:2",
                "F#4:2 G4:2 D4:2 E4:2",
                "B2:2 G2:2 F#3:2 A2:2",
            ],
            &loud,
            -10.0,
        );
        let mut rng = Rng::new(22);
        for (beat, force) in [
            (0.0, 1.0),
            (1.5, 0.6),
            (2.0, 0.85),
            (3.0, 0.5),
            (3.5, 0.62),
            (4.0, 0.95),
            (5.5, 0.6),
            (6.0, 0.88),
            (6.75, 0.5),
            (7.0, 0.66),
            (7.25, 0.6),
            (7.5, 0.75),
            (7.75, 0.8),
        ] {
            self.taiko(&mut stem, BURST + beat * BEAT, force, &mut rng);
        }
        self.kettle(
            &mut stem,
            &[
                (BURST, "B2", 1.0),
                (56.25, "G2", 0.85),
                (57.5, "F#2", 0.85),
                (58.75, "A2", 0.9),
            ],
        );
        self.crash(&mut stem, BURST, -9.0);
        stem
    }

    /// Between the wings: the motor runs on quietly, a few bright calls fly past.
    fn stream(&self) -> Stem {
        let mut stem = Stem::between(STREAM - 0.5, LIFT + 3.0);
        let quiet = [(STREAM, 0.55), (61.0, 0.42), (63.6, 0.5), (LIFT, 0.95)];
        self.engine(
            &mut stem,
            24.0,
            &[
                ("E2", "B2", "G3", 4.0),
                ("F#2", "C#3", "A3", 2.0),
                ("G2", "D3", "B3", 1.0),
                ("A2", "D3", "G3", 1.0),
            ],
            &quiet,
        );
        self.strings(
            &mut stem,
            24.0,
            [
                "B4:3 D5:1 C#5:1.5 E5:.5",
                "G4:4 A4:2",
                "D4:4 C#4:2",
                "E2+B2:4 F#2+C#3:2",
                "E1:4 F#1:2",
            ],
            &[(STREAM, 0.5), (61.0, 0.36), (63.7, 0.4)],
            LEGATO.attack(0.2).release(0.3),
        );
        // Everything goes taut.
        let taut = [(TAUT - 0.1, 0.35), (LIFT, 1.0)];
        self.tremolo(
            &mut stem,
            25.5,
            [
                "F#5:1 G5:.5 A5:.45",
                "D5:1 E5:.95",
                "B4:1 D5:.95",
                "G3+B3:1 A3+D4:.95",
                "G1:1 A1:.95",
            ],
            &taut,
            -4.0,
        );
        self.strings(
            &mut stem,
            25.5,
            [
                "F#5:1 G5:.5 A5:.45",
                "D5:1 E5:.95",
                "B4:1 D5:.95",
                "G2+D3:1 A2+E3:.95",
                "G1:1 A1:.95",
            ],
            &taut,
            LEGATO.release(0.06),
        );
        self.band.horns.play(
            &mut stem,
            &self.line(25.5, "B3+D4:1 D4+E4:.95"),
            &taut,
            LEGATO.release(0.05),
        );
        self.roll(
            &mut stem,
            45.0,
            TAUT,
            LIFT - 0.03,
            &[(TAUT, 0.2), (LIFT, 0.95)],
            -5.0,
        );
        self.swell(&mut stem, LIFT - 0.02, 1.3, -13.0);
        let mut rng = Rng::new(24);
        let mut calls = Vec::new();
        for (time, base) in [(60.5, 0), (61.4, 4), (62.3, 2), (63.1, 5)] {
            for k in 0..5 {
                let midi = CALL_NOTES[(base + k) % 7] + 12.0;
                calls.push(Note {
                    at: time + k as f32 * 0.078 + rng.range(0.0, 0.01),
                    len: 0.12,
                    midi,
                    force: 0.8 - 0.06 * k as f32,
                });
            }
        }
        self.band
            .flute
            .play(&mut stem, &calls, &[(STREAM, 0.6)], MARCATO.release(0.08));
        self.celesta(&mut stem, &soften(up(calls, 0.0), 0.5), -13.0, -8.0);
        stem
    }

    /// The horns have the tune.
    fn lift(&self) -> Stem {
        let mut stem = Stem::between(LIFT - 0.5, CAUGHT + 3.0);
        let loud = [(LIFT, 1.0), (67.5, 0.9), (69.9, 1.0), (FALTER, 0.95)];
        let chords = [
            ("F#2", "D3", "A3", 2.0),
            ("E2", "B2", "G3", 1.0),
            ("D2", "B2", "F#3", 1.0),
            ("F#2", "C#3", "A3", 1.0),
            ("G2", "D3", "B3", 1.0),
            ("A2", "E3", "D4", 1.0),
            ("A2", "E3", "C#4", 1.0),
            ("B2", "F#3", "D4", 2.0),
        ];
        self.engine(&mut stem, 26.0, &chords, &[(LIFT, 0.95), (FALTER, 0.95)]);
        let tune = self.line(
            26.0,
            "A3!:1 D4! E4! F#4! A4! G4! E4!:1.7 -:.3 F#4!:1 B4!:.95",
        );
        self.band
            .horns
            .play(&mut stem, &tune, &loud, LEGATO.attack(0.05).release(0.2));
        self.band.horns.play(
            &mut stem,
            &tune,
            &loud,
            LEGATO.attack(0.05).release(0.2).desk(3.0),
        );
        self.band.trumpets.play(
            &mut stem,
            &self.line(27.0, "A4!:1 G4! E4!:1.7 -:.3 F#4+D5!:1 B4+F#5!:.95"),
            &[(67.4, 0.6), (FALTER, 0.95)],
            LEGATO.attack(0.04),
        );
        self.band.trombones.play(
            &mut stem,
            &self.line(
                26.0,
                "F#2+D3+A3:2 E2+B2+G3:1 D2+B2+F#3:1 F#2+C#3+A3:1 G2+D3+B3:1 \
                 A2+E3+D4:1 A2+E3+C#4:1 B2+F#3+D4:1.95",
            ),
            &loud,
            MARCATO.attack(0.03).release(0.15),
        );
        self.band.tuba.play(
            &mut stem,
            &self.line(26.0, "F#1:2 E1:1 D1:1 F#1:1 G1:1 A1:2 B1:1.95"),
            &loud,
            MARCATO.attack(0.03).release(0.15),
        );
        self.strings(
            &mut stem,
            26.0,
            [
                "F#5:2 G5:1 F#5:1 E5:1 D5:1 D5:1 C#5:1 D5:.5 F#5:.5 A5:.5 B5:.45",
                "D5:2 E5:1 D5:1 C#5:1 B4:1 B4:1 A4:1 B4:.5 D5:.5 F#5:.5 A5:.45",
                "A4:2 B4:1 B4:1 A4:1 G4:1 E4:2 F#4:1.95",
                "F#2+A3:2 E2+B2:1 D2+B2:1 F#2+C#3:1 G2+D3:1 A2+E3:2 B2+F#3:1.95",
                "F#1:2 E1:1 D2:1 F#1:1 G1:1 A1:2 B1:1.95",
            ],
            &loud,
            LEGATO.attack(0.06).release(0.12),
        );
        self.choir(
            &mut stem,
            26.0,
            [
                "A4:2 B4:2 C#5:1 D5:1 D5:1 C#5:1 D5:1 F#5:.95",
                "F#4:2 G4:1 F#4:1 A4:1 G4:1 E4:2 F#4:1 B4:.95",
                "D4:2 D4:2 E4:1 D4:1 B3:1 A3:1 B3:1.95",
                "F#3:2 E3:1 D3:1 F#3:1 G3:1 A3:2 B3:1.95",
            ],
            &loud,
            -8.0,
        );
        let mut rng = Rng::new(26);
        for (beat, force) in [
            (0.0, 1.0),
            (0.75, 0.55),
            (1.5, 0.6),
            (2.0, 0.88),
            (3.0, 0.8),
            (3.5, 0.55),
            (4.0, 0.95),
            (5.0, 0.75),
            (6.0, 0.9),
            (6.75, 0.55),
            (7.0, 0.7),
            (7.25, 0.6),
            (7.5, 0.75),
            (7.75, 0.82),
            (8.0, 1.0),
            (9.0, 0.7),
            (9.5, 0.8),
        ] {
            self.taiko(&mut stem, LIFT + beat * BEAT, force, &mut rng);
        }
        self.kettle(
            &mut stem,
            &[
                (LIFT, "F#2", 1.0),
                (66.25, "E3", 0.8),
                (66.875, "D3", 0.8),
                (67.5, "F#2", 0.9),
                (68.125, "G2", 0.8),
                (68.75, "A2", 0.95),
                (ALL_RISE, "B2", 1.0),
            ],
        );
        self.crash(&mut stem, LIFT, -7.0);
        self.crash(&mut stem, ALL_RISE, -10.0);
        // One bird falters, and the music with it: it trips and hangs on one thin voice.
        let gap = |t: f32| {
            smooth(ALL_RISE - 0.12, ALL_RISE - 0.04, t) * smooth(ALL_RISE, ALL_RISE - 0.012, t)
        };
        let stem = stem.ride(|t| smooth(FALTER + 0.1, FALTER - 0.01, t) * db(-9.0 * gap(t)));
        let mut out = Stem::between(LIFT - 0.5, CAUGHT + 3.0);
        out.add(&stem);
        let thin = [(FALTER, 0.35), (72.0, 0.26), (CAUGHT + 0.2, 0.0)];
        self.band.oboe.play(
            &mut out,
            &self.line(28.5, "D5:.75 Bb4:.5 G4:.9"),
            &[(FALTER, 0.6), (CAUGHT, 0.3)],
            LEGATO.release(0.3),
        );
        self.strings(
            &mut out,
            28.5,
            ["", "", "D4:1 C#4:1", "Bb2+G3:1 Bb2+E3:1", ""],
            &thin,
            PAD.attack(0.08).release(0.3),
        );
        out
    }

    /// Its neighbours take the thread: the tune starts again from below, together.
    fn caught(&self) -> Stem {
        let mut stem = Stem::between(CAUGHT - 0.5, bar(30.0) + 3.0);
        let grow = [(CAUGHT, 0.3), (73.6, 0.55), (bar(30.0), 0.95)];
        self.strings(
            &mut stem,
            29.0,
            [
                "A4:1 D5:1 E5:1 G5:.95",
                "F#4:1 A4:1 B4:1 E5:.95",
                "D4:2 G4:1 C#5:.95",
                "A2+F#3:2 A2+B3:1 A2+G3:.95",
                "A1:4",
            ],
            &grow,
            LEGATO.attack(0.12).release(0.15),
        );
        self.band.horns.play(
            &mut stem,
            &self.line(29.0, "A3:1 D4 E4 F#4:.95"),
            &[(CAUGHT, 0.5), (bar(30.0), 0.95)],
            LEGATO.release(0.12),
        );
        self.choir(
            &mut stem,
            29.0,
            [
                "D5:2 E5:1 C#5:.95",
                "F#4:2 G4:1 G4:.95",
                "A3:2 B3:1 A3:.95",
                "A2:4",
            ],
            &grow,
            -6.0,
        );
        self.engine(
            &mut stem,
            29.0,
            &[("A2", "D3", "F#3", 2.0), ("A2", "E3", "G3", 2.0)],
            &[(CAUGHT, 0.25), (bar(30.0), 0.9)],
        );
        self.roll(
            &mut stem,
            45.0,
            73.75,
            bar(30.0) - 0.03,
            &[(73.75, 0.15), (bar(30.0), 0.85)],
            -6.0,
        );
        self.swell(&mut stem, bar(30.0), 1.8, -17.0);
        stem
    }

    /// Fourteen stones, fourteen chords. The bass has the call twice, and above it a scale
    /// climbs from D to the leading note of the next D, where it is left hanging.
    fn assembly(&self) -> Stem {
        let mut stem = Stem::between(bar(30.0) - 0.5, HUSH + 4.0);
        let grow = [
            (75.0, 0.62),
            (79.0, 0.78),
            (lock(13), 1.0),
            (84.4, 0.95),
            (HUSH, 0.6),
        ];
        let stones = MARCATO.attack(0.025).release(0.22).swell(0.12);
        let low = "A1:1 D2 E2 F#2 A2 G2 E2 A1 D2 E2 F#2 A2 G2 E2:1.9";
        let bass = "A2:1 D3 E3 F#3 A3 G3 E3 A2 D3 E3 F#3 A3 G3 E3:1.9";
        self.band
            .tuba
            .play(&mut stem, &self.line(30.25, low), &grow, stones);
        self.band
            .trombones
            .play(&mut stem, &self.line(30.25, bass), &grow, stones);
        self.band.trombones.play(
            &mut stem,
            &self.line(
                30.25,
                "D3+F#3:1 G3+B3 G3+D4 B3+D4 C#4+E4 B3+D4 A3+C#4 F#3+D4 B3+D4 B3+D4 \
                 B3+D4 C#4+E4 B3+D4 A3+C#4:1.9",
            ),
            &grow,
            stones.desk(2.0),
        );
        self.band.horns.play(
            &mut stem,
            &self.line(
                30.25,
                "D4!:1 E4! F#4! G4! A4! B4! A4! D4+A4! E4+B4! F#4+B4! G4+B4! \
                 A4+C#5! B4+D5! A4+C#5!:1.9",
            ),
            &grow,
            stones,
        );
        self.band.trumpets.play(
            &mut stem,
            &self.line(31.25, "A4:1 B4 C#5 D5! E5! F#5! G5! A5! B5! C#6!:1.9"),
            &[(79.0, 0.5), (lock(13), 1.0), (84.5, 0.9)],
            stones,
        );
        self.strings(
            &mut stem,
            30.25,
            [
                "D5:1 E5 F#5 G5 A5 B5 C#6 D5 E5 F#5 G5 A5 B5 C#6:1.9",
                "A4:1 B4 D5 D5 E5 G5 G5 A4 B4 D5 D5 E5 G5 G5:1.9",
                "F#4:1 G4 B4 B4 C#5 D5 C#5 F#4 G4 B4 B4 C#5 D5 E5:1.9",
                "A2+D4:1 D3+B3 E3+B3 F#3+D4 A3+E4 G3+D4 E3+C#4 A2+F#4 \
                 D3+G4 E3+G4 F#3+D4 A3+E4 G3+D4 E3+C#4:1.9",
                "A1:1 D2 E2 F#1 A1 G1 E1 A1 D2 E2 F#1 A1 G1 E1:1.9",
            ],
            &grow,
            LEGATO.attack(0.05).release(0.2),
        );
        self.choir(
            &mut stem,
            30.25,
            [
                "-:4 E4:1 G4 A4 D5 E5 F#5 G5 A5 G5 A5:1.9",
                "-:4 C#4:1 D4 E4 A4 B4 D5 D5 E5 D5 E5:1.9",
                "-:4 A3:1 B3 C#4 F#4 G4 B4 B4 C#5 B4 C#5:1.9",
                "-:4 A3:1 G3 E3 A2 D3 E3 F#3 A3 G3 E3:1.9",
            ],
            &[
                (77.5, 0.3),
                (80.0, 0.7),
                (lock(13), 1.0),
                (84.5, 0.9),
                (HUSH, 0.5),
            ],
            -8.0,
        );
        for i in 0..LOCKS {
            let force = mix(0.66, 1.0, i as f32 / 13.0);
            let name = ["A2", "D3", "E3", "F#2", "A2", "G2", "E3"][i % 7];
            self.kettle(&mut stem, &[(lock(i), name, force)]);
            self.drum(&mut stem, lock(i), force);
        }
        // From the second round on the violins run between the stones.
        let mut rng = Rng::new(30);
        let mut run = Vec::new();
        for i in 7..14 {
            let top = [74.0, 76.0, 78.0, 79.0, 81.0, 83.0, 85.0][i - 7];
            for k in 0..4 {
                let step = [0.0, -5.0, -3.0, -2.0][k];
                run.push(Note {
                    at: lock(i) + k as f32 * BEAT / 4.0,
                    len: 0.16,
                    midi: scale_near(top + step),
                    force: rng.range(0.55, 0.75),
                });
            }
        }
        self.band
            .violins
            .play(&mut stem, &run, &grow, MARCATO.release(0.1).desk(-2.0));
        self.roll(
            &mut stem,
            45.0,
            lock(12),
            84.7,
            &[(lock(12), 0.3), (lock(13), 0.7), (84.7, 0.95)],
            -7.0,
        );
        self.crash(&mut stem, lock(7), -12.0);
        self.crash(&mut stem, lock(13), -8.0);
        // Every chord ends a little early, so that the next stone finds a gap.
        let gap = |t: f32| {
            (0..LOCKS)
                .map(|i| {
                    smooth(lock(i) - 0.1, lock(i) - 0.035, t) * smooth(lock(i), lock(i) - 0.012, t)
                })
                .sum::<f32>()
        };
        stem.ride(|t| smooth(HUSH + 0.05, HUSH - 0.35, t) * db(-9.0 * gap(t)))
    }

    /// Almost nothing: the last note of the tune, held high, waiting for the one after it.
    fn hush(&self) -> Stem {
        let mut stem = Stem::between(lock(13), CLICK + 6.0);
        let still = [
            (83.9, 0.0),
            (84.8, 0.2),
            (87.0, 0.11),
            (88.9, 0.08),
            (89.7, 0.0),
        ];
        self.band.violins.play(
            &mut stem,
            &self.line(33.5, "E6:9.4"),
            &still,
            PAD.attack(0.4).release(0.5),
        );
        self.band.violins.play(
            &mut stem,
            &self.line(34.25, "E5:6"),
            &[(85.6, 0.0), (87.0, 0.09), (89.3, 0.0)],
            PAD.desk(3.0),
        );
        self.band.basses.play(
            &mut stem,
            &self.line(34.0, "A1:5"),
            &[(HUSH, 0.12), (87.6, 0.1), (88.4, 0.0)],
            PAD,
        );
        // The eighth note.
        let note = Note {
            at: CLICK + AFTER,
            len: 2.4,
            midi: MISSING,
            force: 0.42,
        };
        self.band.piano.play(&mut stem, &[note]);
        self.celesta(
            &mut stem,
            &[Note {
                midi: MISSING + 12.0,
                force: 0.55,
                ..note
            }],
            -10.0,
            0.0,
        );
        stem
    }

    // ---- 4: the light ------------------------------------------------------------------

    fn gold(&self) -> Stem {
        let mut stem = Stem::between(CLICK, IGNITION + 3.0);
        let scale = [
            62.0, 66.0, 69.0, 71.0, 74.0, 76.0, 78.0, 81.0, 83.0, 86.0, 88.0, 90.0, 93.0, 95.0,
            98.0,
        ];
        let count = 44;
        let (mut harp, mut bells, mut glass) = (Vec::new(), Vec::new(), Vec::new());
        for i in 0..count {
            // Three steps up, one down, faster and faster.
            let step = i / 4 + i % 4;
            let x = i as f32 / count as f32;
            let time = GOLD + (IGNITION - GOLD - 0.05) * (1.0 - (1.0 - x).powf(1.35));
            let note = Note {
                at: time,
                len: 1.0,
                midi: scale[step.min(scale.len() - 1)],
                force: 0.24 + 0.45 * x,
            };
            match i % 3 {
                0 => harp.push(note),
                1 => bells.push(note),
                _ => glass.push(note),
            }
        }
        self.band.harp.play(&mut stem, &harp);
        self.celesta(&mut stem, &bells, -9.0, -4.0);
        self.band.glockenspiel.play(&mut stem, &soften(glass, 0.6));
        let grow = [(GOLD - 0.2, 0.05), (91.6, 0.35), (IGNITION, 0.95)];
        self.tremolo(
            &mut stem,
            36.25,
            [
                "D5:.5 E5 F#5 A5 B5 D6:.45",
                "A4:.5 B4 D5 F#5 G5 A5:.45",
                "F#4:1 A4:1 D5:.95",
                "D3+A3:1 E3+B3:1 A3+E4:.95",
                "A1:2.95",
            ],
            &grow,
            -5.0,
        );
        self.strings(
            &mut stem,
            36.25,
            [
                "D5:.5 E5 F#5 A5 B5 D6:.45",
                "A4:.5 B4 D5 F#5 G5 A5:.45",
                "F#4:1 A4:1 D5:.95",
                "D3+A3:1 E3+B3:1 A3+E4:.95",
                "A1:2.95",
            ],
            &grow,
            LEGATO.release(0.05),
        );
        self.choir(
            &mut stem,
            36.25,
            [
                "D5:1 E5:1 A5:.95",
                "A4:1 B4:1 D5:.95",
                "F#4:1 G4:1 A4:.95",
                "D3:1 E3:1 A3:.95",
            ],
            &grow,
            -2.0,
        );
        self.roll(
            &mut stem,
            45.0,
            91.2,
            IGNITION - 0.03,
            &[(91.2, 0.12), (IGNITION, 0.95)],
            -5.0,
        );
        self.swell(&mut stem, IGNITION - 0.01, 1.8, -10.0);
        stem
    }

    /// The whole tune, at last with its eighth note, by everybody.
    fn ignition(&self) -> Stem {
        let mut stem = Stem::between(IGNITION - 0.5, bar(43.0));
        let full = [(IGNITION, 1.0), (96.3, 0.97), (97.2, 0.8), (98.2, 0.45)];
        let sing = LEGATO.attack(0.05).release(0.25);
        let tune = "A4!:1 D5! E5! F#5! A5! G5! E5! D5!:1.6";
        self.band
            .trumpets
            .play(&mut stem, &self.line(37.0, tune), &full, sing);
        self.band.trumpets.play(
            &mut stem,
            &up(self.line(37.0, tune), -12.0),
            &full,
            sing.desk(2.0),
        );
        self.band
            .horns
            .play(&mut stem, &up(self.line(37.0, tune), -12.0), &full, sing);
        self.band.horns.play(
            &mut stem,
            &self.line(37.0, "F#4:1 G4 A4 B4 D5 B4 A4 A4:1.6"),
            &full,
            sing.desk(-2.0),
        );
        self.band
            .flute
            .play(&mut stem, &up(self.line(37.0, tune), 12.0), &full, sing);
        voice(Font::MuseScore, 0, 72).play(
            self.lib,
            &mut stem,
            &up(self.line(37.0, tune), 12.0),
            &full,
            seat(-0.05, 0.6, -10.0, -1.0, -60.0),
        );
        self.strings(
            &mut stem,
            37.0,
            [
                "A5!:1 D6! E6! F#6! A5! G5! E5! D5!:1.6",
                "F#5:1 G5 A5 B5 F#5 D5 C#5 A4:1.6",
                "D5:1 D5 E5 F#5 D5 B4 G4 F#4:1.6",
                "D3+A3:1 D3+B3 C#3+A3 B2+F#3 A2+F#3 G2+D3 A2+E3 D3+A3:1.6",
                "D2:1 D2 C#2 B1 A1 G1 A1 D1+D2:1.6",
            ],
            &full,
            sing,
        );
        self.tremolo(
            &mut stem,
            37.0,
            [
                "A5:1 D6 E6 F#6 A5 G5 E5 D5:1.6",
                "F#5:1 G5 A5 B5 F#5 D5 C#5 A4:1.6",
                "D5:1 D5 E5 F#5 D5 B4 G4 F#4:1.6",
                "",
                "",
            ],
            &full,
            -9.0,
        );
        self.band.trombones.play(
            &mut stem,
            &self.line(
                37.0,
                "D3+A3+F#4:1 G3+B3+D4 A3+C#4+E4 F#3+B3+D4 F#3+A3+D4 D3+G3+B3 \
                 E3+G3+C#4 D3+F#3+A3:1.6",
            ),
            &full,
            sing,
        );
        self.band.tuba.play(
            &mut stem,
            &self.line(37.0, "D2:1 D2 C#2 B1 A1 G1 A1 D1:1.6"),
            &full,
            sing,
        );
        self.choir(
            &mut stem,
            37.0,
            [
                "A4!:1 D5! E5! F#5! A5! G5! E5! D5!:2",
                "F#4:1 G4 A4 B4 D5 D5 C#5 A4:2",
                "D4:1 B3 C#4 F#4 F#4 B4 G4 F#4:2",
                "D3:1 D3 C#3 B2 A2 G2 A2 D3:2",
            ],
            &[(IGNITION, 1.0), (96.4, 1.0), (97.4, 0.8), (98.4, 0.4)],
            -3.0,
        );
        TUBULAR.play(
            self.lib,
            &mut stem,
            &self.line(37.0, "D4+A4!:4 A4:3 D4+D5!:3"),
            &[(IGNITION, 1.0)],
            seat(0.4, 0.6, -9.0, 0.0, -6.0),
        );
        // Light in the high strings and the harp: the chord tones run up and down.
        let mut arpeggio = Vec::new();
        for (b, chord) in [
            [62, 66, 69, 74],
            [62, 67, 71, 74],
            [61, 64, 69, 73],
            [59, 66, 71, 74],
            [62, 66, 69, 74],
            [62, 67, 71, 74],
            [61, 64, 67, 69],
            [62, 66, 69, 74],
        ]
        .iter()
        .enumerate()
        {
            for k in 0..8 {
                let i = [0, 1, 2, 3, 4, 3, 2, 1][k];
                let midi = (chord[i % 4] + 12 * (i as i32 / 4) + 12) as f32;
                arpeggio.push(Note {
                    at: IGNITION + (b as f32 + k as f32 / 8.0) * BEAT,
                    len: 0.7,
                    midi,
                    force: 0.72,
                });
            }
        }
        self.band.harp.play(&mut stem, &arpeggio);
        self.celesta(&mut stem, &soften(up(arpeggio, 12.0), 0.7), -12.0, -5.0);
        let mut rng = Rng::new(37);
        for (beat, force) in [
            (0.0, 1.0),
            (1.0, 0.7),
            (2.0, 0.85),
            (3.0, 0.75),
            (3.5, 0.6),
            (4.0, 0.95),
            (5.0, 0.8),
            (6.0, 0.8),
            (6.5, 0.7),
            (6.75, 0.78),
            (7.0, 0.95),
        ] {
            self.taiko(&mut stem, IGNITION + beat * BEAT, force, &mut rng);
        }
        self.kettle(
            &mut stem,
            &[
                (IGNITION, "D3", 1.0),
                (93.75, "C#3", 0.85),
                (94.375, "B2", 0.85),
                (95.0, "A2", 0.9),
                (95.625, "G2", 0.85),
                (STARS, "A2", 0.9),
                (96.875, "D3", 1.0),
            ],
        );
        self.crash(&mut stem, IGNITION, -5.0);
        self.crash(&mut stem, 95.0, -13.0);
        self.crash(&mut stem, 96.875, -10.0);
        stem
    }

    /// The tune once more, softly, while the birds become stars. It thins out to a piano.
    fn stars(&self) -> Stem {
        let mut stem = Stem::between(bar(38.75), HOME + 6.0);
        let glow = [
            (97.0, 0.2),
            (98.0, 0.4),
            (100.2, 0.4),
            (101.6, 0.3),
            (103.2, 0.1),
            (104.6, 0.0),
        ];
        let song = self.line(39.0, "A4:1 D5 E5 F#5 A5 G5 E5 D5:3");
        let sing = [
            (97.0, 0.45),
            (98.4, 0.68),
            (100.4, 0.74),
            (101.6, 0.55),
            (103.2, 0.2),
            (104.6, 0.0),
        ];
        self.band.violins.play(
            &mut stem,
            &song,
            &sing,
            LEGATO.attack(0.14).release(0.5).desk(-2.0),
        );
        self.band.flute.play(
            &mut stem,
            &up(song, 12.0),
            &[
                (97.4, 0.3),
                (99.4, 0.5),
                (101.0, 0.45),
                (102.4, 0.2),
                (103.4, 0.0),
            ],
            LEGATO.attack(0.1).release(0.5),
        );
        self.strings(
            &mut stem,
            39.0,
            [
                "",
                "F#4:1 B4 C#5 C#5 D5 B4 B4 A4:3",
                "D4:2 A4:1 A4:1 F#4:1 G4:1 G4:1 F#4:3",
                "G2+B3:2 G2+E3:1 F#2+E3:1 B2+F#3:1 E3+B3:1 A2+E3:1 D3+A3:3",
                "G1:3 F#1:1 B1:1 E1:1 A1:1 D2:3",
            ],
            &glow,
            LEGATO.attack(0.2).release(0.5),
        );
        self.choir(
            &mut stem,
            39.0,
            [
                "A4:2 C#5:2 D5:1 D5:1 C#5:1 A4:3",
                "F#4:2 A4:1 A4:1 A4:1 G4:1 G4:1 F#4:3",
                "D4:2 E4:2 F#4:1 B3:1 E4:1 D4:3",
                "G3:3 F#3:1 B2:1 E3:1 A2:1 D3:3",
            ],
            &[
                (97.0, 0.1),
                (98.2, 0.32),
                (100.5, 0.32),
                (102.4, 0.18),
                (104.0, 0.0),
            ],
            1.0,
        );
        self.band.horns.play(
            &mut stem,
            &self.line(39.0, "-:2 E4:1 C#4:1 D4:1 E4:1 G4:1 F#4:2"),
            &[(98.0, 0.4), (101.0, 0.5), (103.0, 0.2)],
            LEGATO.attack(0.15).release(0.5),
        );
        let bells = up(self.line(39.0, "A4:1 D5 E5 F#5 A5 G5 E5 D5:2"), 12.0);
        self.celesta(&mut stem, &soften(bells, 0.72), -7.0, 0.0);
        self.band.harp.play(
            &mut stem,
            &soften(
                self.line(
                    39.0,
                    "G2:.5 D3 B3 F#4 G2:.25 E3 C#4 A4 F#2 C#3 A3 E4 B2 F#3 D4 A4 E3 B3 \
                 D4 G4 A2 E3 C#4 G4 D3:.5 A3 E4 F#4 A4:2",
                ),
                0.42,
            ),
        );
        // The piano is in it from the beginning, and stays behind when the others go.
        self.band.piano.play(
            &mut stem,
            &soften(
                self.line(39.0, "A4+A5:1 D5+D6 E5+E6 F#5+F#6 A5+A6 G5+G6:1.5"),
                0.34,
            ),
        );
        self.band.piano.play(
            &mut stem,
            &soften(self.line(40.5, "-:1 E5+E4:1 D5+A4:2 G5:1 E5:1.5 D5:3"), 0.4),
        );
        self.band.piano.play(
            &mut stem,
            &soften(self.line(41.0, "D3+A3:3 G3+D4:1.5 A3:3"), 0.3),
        );
        stem
    }

    /// Home. While the person types, the piano plays the call; the last key is its seventh
    /// note. The eighth comes with the cut to black.
    fn home(&self) -> Stem {
        let mut stem = Stem::between(HOME - 0.5, crate::clock::SECONDS);
        let chords = [
            soften(self.line(42.0, "G2+D3:2 B3+F#4:2 A2+D3+A3+F#4:2.4"), 0.27),
            soften(self.line(42.0, "B4:1.5 D5:.5 F#5:2 E5:2.3"), 0.36),
            // The full stop of the bird opens the next chord, note by note.
            [43.0, 50.0, 59.0, 66.0, 74.0, 76.0]
                .iter()
                .enumerate()
                .map(|(i, &midi)| {
                    let late = [0.0, 0.06, 0.12, 0.18, 0.33, 0.95][i];
                    Note {
                        at: REPLY_KEYS[4] + late,
                        len: 2.1 - late,
                        midi,
                        force: 0.26 + 0.02 * i as f32,
                    }
                })
                .collect(),
        ]
        .concat();
        self.band.piano.play(&mut stem, &chords);
        let first = NEXT_KEYS[0];
        let call: Vec<Note> = CALL_NOTES
            .iter()
            .enumerate()
            .map(|(i, &midi)| Note {
                at: first + i as f32 * BEAT,
                len: if i == 6 { 2.4 } else { 1.3 },
                midi,
                force: 0.36,
            })
            .collect();
        self.band.piano.play(&mut stem, &call);
        self.band.piano.play(
            &mut stem,
            &soften(
                self.line(44.5, "D3+A3:2 C#3+A3:2 B2+F#3:1 G2+D3:1 A2+G3+C#4:2.4"),
                0.24,
            ),
        );
        let near = [
            (105.4, 0.0),
            (106.6, 0.12),
            (107.5, 0.17),
            (109.0, 0.17),
            (109.6, 0.2),
            (111.0, 0.1),
            (111.4, 0.0),
        ];
        self.strings(
            &mut stem,
            42.0,
            [
                "",
                "",
                "D4:4 D4:2.5 D4:4",
                "B3:2 A3:4.5 B3:4",
                "G2:2 B2:2 A2:2.5 G2:4",
            ],
            &near,
            PAD.attack(0.5).release(0.5),
        );
        let warm = [
            (first, 0.0),
            (112.2, 0.14),
            (113.2, 0.2),
            (115.2, 0.24),
            (116.3, 0.07),
            (116.6, 0.0),
        ];
        self.strings(
            &mut stem,
            44.5,
            [
                "",
                "",
                "F#4:2 E4:2 D4:1 B3:1 C#4:2",
                "A3:4 F#3:1 D3:1 G3:2",
                "",
            ],
            &warm,
            PAD.attack(0.6).release(0.4),
        );
        // The end, and the answer to every question so far.
        let end = [Note {
            at: BLACK,
            len: 3.0,
            midi: MISSING,
            force: 0.44,
        }];
        self.band.piano.play(&mut stem, &end);
        self.band
            .piano
            .play(&mut stem, &soften(self.line(46.75, "D2+D3+A3+F#4:5"), 0.3));
        self.celesta(&mut stem, &soften(up(end.to_vec(), 12.0), 0.5), -13.0, -2.0);
        self.strings(
            &mut stem,
            46.75,
            ["", "D4:3.4", "A3:3.4", "D3:3.4", "D2:3.4"],
            &[(BLACK, 0.12), (117.6, 0.2), (119.2, 0.0)],
            PAD.attack(0.3).release(0.4),
        );
        stem
    }
}

fn soften(notes: Vec<Note>, force: f32) -> Vec<Note> {
    notes
        .into_iter()
        .map(|n| Note {
            force: n.force * force / 0.85,
            ..n
        })
        .collect()
}

/// The nearest note of the D major scale, from below.
fn scale_near(midi: f32) -> f32 {
    let steps = [2, 4, 6, 7, 9, 11, 1];
    let mut note = midi.round() as i32;
    while !steps.contains(&note.rem_euclid(12)) {
        note -= 1;
    }
    note as f32
}

/// The scenes in the order of the film.
fn scenes<'a>() -> [fn(&Conductor<'a>) -> Stem; 18] {
    [
        Conductor::fall,
        Conductor::unfold,
        Conductor::reveal,
        Conductor::flight,
        Conductor::pull,
        Conductor::alone,
        Conductor::call,
        Conductor::tree,
        Conductor::burst,
        Conductor::stream,
        Conductor::lift,
        Conductor::caught,
        Conductor::assembly,
        Conductor::hush,
        Conductor::gold,
        Conductor::ignition,
        Conductor::stars,
        Conductor::home,
    ]
}

/// Plays the whole score.
pub fn play(lib: &Library, band: &Band) -> Stem {
    let conductor = Conductor { lib, band };
    let parts: Vec<Stem> = scenes().par_iter().map(|scene| scene(&conductor)).collect();
    let mut out = Stem::between(0.0, crate::clock::SECONDS);
    for part in &parts {
        out.add(part);
    }
    out
}

/// The hole of silence after the thread has snapped, with all echoes of the music.
pub fn hole(t: f32) -> f32 {
    crate::dsp::smooth(SNAP + 0.09, SNAP, t).max(crate::dsp::smooth(SNAP + 0.5, SNAP + 0.9, t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_read_in_beats() {
        let notes = parse(4.0, "A4:.5 -:1 G3+B3!:2 D5").unwrap_or_default();
        let times: Vec<f32> = notes.iter().map(|n| n.at).collect();
        assert_eq!(times, [10.0, 10.9375, 10.9375, 12.1875]);
        assert_eq!(notes[2].midi, 59.0);
        assert_eq!(notes[2].force, 1.0);
        assert!(parse(0.0, "H4:1").is_err());
        assert!(parse(0.0, "A4:x").is_err());
    }
}
