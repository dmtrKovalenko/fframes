//! Who plays: every instrument with its recordings, its seat on the stage and its tuning.

use crate::orchestra::{Seat, Section, Struck};
use crate::sample::Library;

const VSCO_1: &str = "vsco-1/VSCO-2-CE";
const VSCO_2: &str = "vsco-2/VSCO-2-CE";

/// The orchestra. Left to right as it sits in front of the listener.
#[derive(Debug)]
pub struct Band {
    pub violins: Section,
    pub violas: Section,
    pub celli: Section,
    pub basses: Section,
    pub horns: Section,
    pub trombones: Section,
    pub tuba: Section,
    pub trumpets: Section,
    pub flute: Section,
    pub oboe: Section,
    pub clarinet: Section,
    pub bass_solo: Section,
    pub spiccato: Struck,
    pub pizzicato: Struck,
    pub harp: Struck,
    pub piano: Struck,
    pub glockenspiel: Struck,
    pub timpani: Struck,
}

fn seat(pan: f32, width: f32, db: f32, stage: f32, sky: f32) -> Seat {
    Seat {
        pan,
        width,
        db,
        stage,
        sky,
    }
}

/// The part of the tiny-orchestra samples that repeats without a seam.
const CYCLE: Option<(f32, f32)> = Some((1.26, 2.86));

fn key(name: &str) -> f32 {
    let mut chars = name.chars();
    let step = match chars.next() {
        Some('C') => 0,
        Some('D') => 2,
        Some('E') => 4,
        Some('F') => 5,
        Some('G') => 7,
        Some('A') => 9,
        _ => 11,
    };
    let rest = chars.as_str();
    let sharp = i32::from(rest.starts_with(['#', 's']));
    let octave: i32 = rest.trim_start_matches(['#', 's']).parse().unwrap_or(4);
    (12 * (octave + 1) + step + sharp) as f32
}

/// VSCO 2 names its notes an octave too low.
fn vsco(names: &[&str], file: impl Fn(&str) -> String) -> Vec<(f32, String)> {
    names.iter().map(|n| (key(n) + 12.0, file(n))).collect()
}

/// `tiny-orchestra`, with the measured deviation from the pitch in the name in semitones.
fn tiny(folder: &str, names: &[(&str, f32)]) -> Vec<(f32, String)> {
    names
        .iter()
        .map(|(n, off)| (key(n) + off, format!("tiny-orchestra/{folder}/{n}.mp3")))
        .collect()
}

fn with_force(files: Vec<(f32, String)>, force: f32) -> Vec<(f32, f32, String)> {
    files
        .into_iter()
        .map(|(midi, file)| (midi, force, file))
        .collect()
}

impl Band {
    pub fn load(lib: &Library) -> Self {
        let violin = [
            "G2", "A2", "B2", "D3", "F#3", "A3", "C4", "E4", "G4", "B4", "D5",
        ];
        let cello = [
            "C1", "E1", "G1", "B1", "D2", "F2", "A2", "C3", "E3", "G3", "B3", "D4", "F4",
        ];
        let strings = |section: &str, name: &str| format!("{VSCO_2}/Strings/{section}/{name}.wav");
        let brass = |section: &str, name: &str| format!("{VSCO_1}/Brass/{section}/sus/{name}.wav");
        let horn = |names: &[&str], v: u8| {
            vsco(names, |n| {
                brass("F Horn", &format!("MOHorn_sus_{n}_v{v}_1"))
            })
        };
        let trombone = |names: &[&str], v: u8| {
            vsco(names, |n| {
                brass("Tenor Trombone", &format!("tenortbn_sus_{n}_v{v}_1"))
            })
        };
        let tuba = |names: &[&str], v: u8| {
            vsco(names, |n| {
                brass("Tuba", &format!("Tuba3_sus_{n}_v{v}_rr1_Mid"))
            })
        };
        let low_horn = ["C1", "D#1", "G1", "A#1", "D2", "F2", "A2", "C3"];
        let low_trombone = [
            "C#1", "D#1", "F1", "A#1", "D2", "F2", "C3", "C#3", "D#3", "F3",
        ];
        let loud_trombone = ["D#1", "F1", "A#1", "D2", "F2", "C3", "C#3", "D#3", "F3"];
        let tuba_notes = ["A#0", "D#1", "F1", "A#1", "D2", "F2", "A#2"];

        let mut spiccato = Vec::new();
        for (v, force) in [(1, 0.4), (2, 0.9)] {
            for rr in [1, 2] {
                let files = vsco(&cello, |n| {
                    strings("Cello Section/spic", &format!("spic_{n}_v{v}_RR{rr}"))
                });
                spiccato.extend(with_force(files, force));
            }
        }
        let mut pizzicato = tiny(
            "celliPizz",
            &[
                ("C2", 0.0),
                ("E2", -0.11),
                ("G2", 0.01),
                ("B2", -0.02),
                ("D3", -0.01),
                ("F3", 0.05),
                ("A3", -0.04),
                ("C4", 0.03),
            ],
        );
        pizzicato.extend(tiny(
            "violinsPizz",
            &[
                ("D4", 0.03),
                ("Fs4", -0.06),
                ("A4", 0.07),
                ("C5", 0.04),
                ("E5", 0.01),
                ("G5", 0.03),
                ("B5", 0.0),
            ],
        ));

        Self {
            violins: Section::new(
                lib,
                seat(-0.42, 0.9, -1.0, -3.0, -60.0),
                36.0,
                &[
                    vsco(&violin, |n| {
                        strings("Violin Section/susVib", &format!("VlnEns_susVib_{n}_v1"))
                    }),
                    vsco(&violin, |n| {
                        strings("Violin Section/susVib", &format!("VlnEns_susVib_{n}_v2"))
                    }),
                ],
            ),
            violas: Section::with_cycle(
                lib,
                seat(0.18, 1.0, -2.0, -3.0, -60.0),
                36.0,
                &[tiny(
                    "violas",
                    &[
                        ("C3", 0.0),
                        ("E3", 0.03),
                        ("G3", -0.11),
                        ("B3", 0.03),
                        ("D4", -0.01),
                        ("F4", -0.03),
                        ("A4", 0.03),
                        ("C5", -0.01),
                        ("E5", 0.05),
                        ("G5", 0.05),
                    ],
                )],
                CYCLE,
            ),
            celli: Section::new(
                lib,
                seat(0.4, 0.8, -1.0, -3.0, -60.0),
                36.0,
                &[
                    vsco(&cello, |n| {
                        strings("Cello Section/susvib", &format!("susvib_{n}_v1_1"))
                    }),
                    vsco(&cello, |n| {
                        strings("Cello Section/susvib", &format!("susvib_{n}_v3_1"))
                    }),
                ],
            ),
            basses: Section::with_cycle(
                lib,
                seat(0.55, 1.0, -2.0, -5.0, -60.0),
                32.0,
                &[tiny(
                    "basses",
                    &[
                        ("E1", 0.02),
                        ("G1", 0.0),
                        ("As1", 0.0),
                        ("D2", 0.0),
                        ("Fs2", 0.01),
                        ("A2", 0.0),
                        ("Cs3", -0.01),
                        ("E3", 0.0),
                    ],
                )],
                CYCLE,
            ),
            horns: Section::new(
                lib,
                seat(-0.3, 0.9, -3.0, 0.0, -60.0),
                34.0,
                &[
                    horn(&low_horn, 1),
                    [horn(&["C1", "D#1", "G1", "A#1", "D2", "F2", "A2", "C3"], 2)].concat(),
                    [horn(&low_horn, 3), horn(&["D4", "F4"], 1)].concat(),
                    [
                        horn(&["G1", "A#1"], 3),
                        horn(&["D2"], 4),
                        horn(&["F2", "A2"], 3),
                        horn(&["C3"], 4),
                        horn(&["D4", "F4"], 1),
                    ]
                    .concat(),
                ],
            ),
            trombones: Section::new(
                lib,
                seat(0.32, 0.9, -4.0, -1.0, -60.0),
                32.0,
                &[
                    trombone(&low_trombone, 1),
                    trombone(&low_trombone, 2),
                    trombone(&loud_trombone, 3),
                ],
            ),
            tuba: Section::new(
                lib,
                seat(0.4, 0.8, -4.0, -2.0, -60.0),
                30.0,
                &[
                    tuba(&tuba_notes, 1),
                    tuba(&tuba_notes, 2),
                    tuba(&tuba_notes, 3),
                ],
            ),
            trumpets: Section::with_cycle(
                lib,
                seat(0.12, 1.0, -6.0, 0.0, -60.0),
                30.0,
                &[tiny(
                    "trumpet",
                    &[
                        ("A3", -0.03),
                        ("C4", 0.0),
                        ("Ds4", 0.02),
                        ("G4", 0.07),
                        ("As4", 0.0),
                        ("D5", -0.01),
                        ("F5", 0.01),
                        ("A5", -0.01),
                        ("C6", 0.01),
                    ],
                )],
                CYCLE,
            ),
            flute: Section::with_cycle(
                lib,
                seat(-0.12, 1.0, -5.0, -1.0, -60.0),
                28.0,
                &[tiny(
                    "flute",
                    &[
                        ("C4", -0.02),
                        ("E4", 0.0),
                        ("A4", 0.0),
                        ("C5", 0.0),
                        ("E5", 0.0),
                        ("A5", 0.0),
                        ("C6", 0.0),
                        ("E6", 0.0),
                        ("A6", 0.0),
                    ],
                )],
                CYCLE,
            ),
            oboe: Section::with_cycle(
                lib,
                seat(0.06, 1.0, -7.0, -1.0, -60.0),
                28.0,
                &[tiny(
                    "oboe",
                    &[
                        ("As3", 0.03),
                        ("D4", 0.02),
                        ("F4", 0.02),
                        ("As4", 0.02),
                        ("D5", 0.02),
                        ("F5", 0.02),
                        ("As5", -0.01),
                    ],
                )],
                CYCLE,
            ),
            clarinet: Section::with_cycle(
                lib,
                seat(0.14, 1.0, -6.0, -1.0, -60.0),
                28.0,
                &[tiny(
                    "clarinet",
                    &[
                        ("D3", 0.0),
                        ("F3", 0.0),
                        ("As3", 0.01),
                        ("D4", 0.0),
                        ("F4", 0.03),
                        ("As4", 0.01),
                        ("D5", 0.01),
                        ("F5", 0.01),
                    ],
                )],
                CYCLE,
            ),
            bass_solo: Section::with_cycle(
                lib,
                seat(0.1, 1.0, -3.0, -4.0, -60.0),
                30.0,
                &[tiny(
                    "basses",
                    &[
                        ("G1", 0.0),
                        ("D2", 0.0),
                        ("Fs2", 0.01),
                        ("A2", 0.0),
                        ("Cs3", -0.01),
                        ("E3", 0.0),
                        ("Gs3", -0.01),
                        ("B3", 0.01),
                    ],
                )],
                CYCLE,
            ),
            spiccato: Struck::new(lib, seat(0.25, 0.9, 0.0, -5.0, -60.0), -0.45, &spiccato),
            pizzicato: Struck::new(
                lib,
                seat(0.1, 1.0, 0.0, -4.0, -60.0),
                -0.4,
                &with_force(pizzicato, 0.7),
            ),
            harp: Struck::new(
                lib,
                seat(-0.4, 1.0, 0.0, -3.0, -60.0),
                0.35,
                &with_force(
                    tiny(
                        "harp",
                        &[
                            ("E1", -0.25),
                            ("B1", -0.17),
                            ("F2", -0.08),
                            ("C3", -0.03),
                            ("G3", -0.09),
                            ("D4", -0.14),
                            ("A4", -0.12),
                            ("E5", -0.08),
                            ("B5", -0.09),
                            ("F6", -0.06),
                            ("B6", -0.1),
                            ("F7", -0.3),
                        ],
                    ),
                    0.7,
                ),
            ),
            piano: Struck::sprite(
                lib,
                seat(0.0, 0.8, 0.0, -9.0, -60.0),
                0.2,
                "piano/piano.opus",
                "piano/piano.json",
            ),
            glockenspiel: Struck::new(
                lib,
                seat(0.35, 1.0, 0.0, -2.0, -60.0),
                0.4,
                &with_force(
                    tiny(
                        "glockenspiel",
                        &[
                            ("G5", 0.08),
                            ("C6", 0.11),
                            ("G6", 0.12),
                            ("C7", 0.15),
                            ("G7", 0.16),
                            ("C8", 0.24),
                        ],
                    ),
                    0.7,
                ),
            ),
            // The lowest partial of a kettledrum is not the one its name goes by.
            timpani: Struck::new(
                lib,
                seat(0.05, 1.0, 0.0, -1.0, -60.0),
                0.1,
                &[
                    (
                        41.46,
                        0.9,
                        format!("{VSCO_2}/Percussion/Timpani/Timpani1_Hit_v3_rr1_Sum.wav"),
                    ),
                    (
                        41.47,
                        0.9,
                        format!("{VSCO_2}/Percussion/Timpani/Timpani1_Hit_v3_rr2_Sum.wav"),
                    ),
                    (46.81, 0.9, "tiny-orchestra/timpani/B2.mp3".to_owned()),
                    (
                        49.49,
                        0.9,
                        format!("{VSCO_2}/Percussion/Timpani/Timpani3_Hit_v3_rr1_Sum.wav"),
                    ),
                    (
                        49.48,
                        0.9,
                        format!("{VSCO_2}/Percussion/Timpani/Timpani3_Hit_v3_rr2_Sum.wav"),
                    ),
                    (52.42, 0.9, "tiny-orchestra/timpani/E3.mp3".to_owned()),
                    (
                        54.58,
                        0.9,
                        format!("{VSCO_2}/Percussion/Timpani/Timpani5_Hit_v3_rr1_Sum.wav"),
                    ),
                    (
                        54.63,
                        0.9,
                        format!("{VSCO_2}/Percussion/Timpani/Timpani5_Hit_v3_rr2_Sum.wav"),
                    ),
                ],
            ),
        }
    }
}
