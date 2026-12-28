//! One call, seven answers, and what becomes of them: a tree, a storm of wings, a stream.

use std::f32::consts::TAU;

use super::Foley;
use super::plain::GALE;
use crate::action::{BREATH, DISBELIEF, HELP, LANDS, PLAN, SLIP, THREADS, TOP};
use crate::clock::{
    ALL_RISE, BAR, BEAT, BURST, CALL, CAUGHT, COMPLETE, FALTER, LEVELS, LIFT, STREAM, TAUT, answer,
};
use crate::dsp::{
    Biquad, Rng, SR, curve, db, filter, hertz, mix, repitch, samples, semitones, smooth,
};
use crate::foley::{
    bed, bend, chip, crumbs, glass, highpassed, lowpassed, panned, piece, scatter, sub,
};
use crate::mixer::{Stem, at, wobble};
use crate::wings::{Crowd, FIRST, Flyer, Motion};

/// The call, two octaves above the piano.
pub(super) const TUNE: [f32; 7] = [93.0, 98.0, 100.0, 102.0, 105.0, 103.0, 100.0];
/// What the seven sing back, together a chord that wants to go on.
const BACK: [f32; 7] = [100.0, 102.0, 95.0, 109.0, 100.0, 98.0, 107.0];
/// Where the seven land in the picture: from left to right, and how many meters away.
const PLACES: [(f32, f32); 7] = [
    (-0.77, 2.0),
    (0.7, 2.3),
    (-0.3, 3.0),
    (0.7, 2.3),
    (-0.03, 3.9),
    (0.38, 2.5),
    (0.0, 2.4),
];
/// Notes that fit all chords of the tree.
const FIELD: [f32; 9] = [90.0, 93.0, 95.0, 98.0, 100.0, 102.0, 105.0, 107.0, 110.0];

/// Short calls of many birds, from the lowest to the highest: near, far, and very far.
struct Flock {
    layers: [Vec<Vec<f32>>; 3],
}

impl Foley<'_> {
    /// Birds that call short notes, in the key of the music.
    fn flock_of_voices(&self, seed: u64) -> Flock {
        let mut rng = Rng::new(seed);
        let (mut a, mut b, mut c) = (0, 0, 0);
        let mut near: Vec<(f32, Vec<f32>)> = (0..72)
            .map(|i| {
                let syllable = match i % 6 {
                    0 | 2 | 3 => Self::syllable(&self.birds.songs, &mut a, &mut rng),
                    1 | 4 => Self::syllable(&self.birds.falls, &mut b, &mut rng),
                    _ => Self::syllable(&self.birds.small, &mut c, &mut rng),
                };
                // The note of the field that is closest to a pitch this bird would choose.
                let own = 69.0 + 12.0 * (syllable.center() / 440.0).log2() + rng.range(-5.0, 4.0);
                let note = FIELD
                    .iter()
                    .copied()
                    .min_by(|a, b| (a - own).abs().total_cmp(&(b - own).abs()))
                    .unwrap_or(own);
                (
                    note,
                    syllable.at_note(
                        note + rng.gauss() * 0.15,
                        rng.range(0.6, 1.05),
                        rng.range(0.2, 0.7),
                        &mut rng,
                    ),
                )
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let near: Vec<Vec<f32>> = near.into_iter().map(|(_, voice)| voice).collect();
        let far = |hz: f32| -> Vec<Vec<f32>> {
            near.iter()
                .map(|x| {
                    let mut x = x.clone();
                    filter(
                        &mut x,
                        &[Biquad::lowpass(hz, 0.6), Biquad::lowpass(hz * 1.3, 0.6)],
                    );
                    x
                })
                .collect()
        };
        let (far, farther) = (far(5200.0), far(3300.0));
        Flock {
            layers: [near, far, farther],
        }
    }

    /// A light that comes on: a match, very small, and the air it moves.
    fn spark(&self, stem: &mut Stem, time: f32, pan: f32, level: f32, speed: f32, send: f32) {
        let flame = self
            .lib
            .get("earshot/match-light.mp3")
            .cut(0.03, 0.55)
            .peak_at(0.0)
            .repitch(speed);
        let flame = flame
            .filter(&[
                Biquad::highpass(900.0, 0.7),
                Biquad::high_shelf(6500.0, -5.0),
            ])
            .fade(0.02, 0.22);
        stem.put(&flame, at(time).db(level - 7.0).pan(pan).plain(send));
        let puff = piece(self.lib, "earshot/fire-whoosh.mp3", 1.7 * speed, 0.6)
            .filter(&[Biquad::highpass(170.0, 0.7)])
            .peak_at(0.0);
        stem.put(&puff, at(time).db(level + 1.0).pan(pan).plain(send - 3.0));
    }
}

/// The bird sings seven notes. Each one sends out a light; the light sings back while it
/// flies, lands on the water, and is a bird.
pub fn call(f: &Foley) -> Stem {
    let mut rng = Rng::new(35);
    let mut stem = Stem::between(CALL - 0.6, LEVELS[0] + 3.5);
    let lib = f.lib;
    // It gathers itself: a breath of feathers before the first note.
    let ready = piece(lib, "earshot/cloth-rustle.mp3", 1.6, 0.3)
        .filter(&[Biquad::highpass(600.0, 0.7)])
        .fade(0.06, 0.15);
    stem.put(&ready, at(CALL - 0.36).db(-31.0).plain(-10.0));
    let voices = [
        &f.birds.songs[0],
        &f.birds.songs[6],
        &f.birds.songs[2],
        &f.birds.small[0],
        &f.birds.songs[5],
        &f.birds.falls[0],
        &f.birds.small[1],
    ];
    let drops = f.drops();
    for i in 0..7 {
        let time = answer(i);
        let (pan, far) = PLACES[i];
        let near = -8.0 * (far / 2.3).log2();
        // The last light flies towards the listener.
        let last = i == 6;
        let long = [0.40, 0.36, 0.36, 0.38, 0.44, 0.38, 0.52][i];
        let note = f.birds.songs[[4, 1, 2, 3, 5, 7, 0][i]].as_tune(TUNE[i], long, 1.0, &mut rng);
        // The clearest thing in the scene: all seven are equally loud, and nothing covers them.
        let level = [-12.4, -13.4, -11.8, -13.4, -12.0, -10.8, -10.4][i];
        stem.put_mono(&note, at(time).db(level).pan(-0.04).plain(-3.0).sky(-18.0));
        // The light leaves its breast, and crosses over.
        f.spark(
            &mut stem,
            time + 0.03,
            0.3 * pan,
            -24.5 - 0.3 * i as f32,
            [1.5, 1.7, 1.4, 1.85, 1.6, 1.45, 1.3][i],
            -7.0,
        );
        let way = |t: f32| pan * smooth(0.0, LANDS, t);
        let air = piece(lib, "earshot/whoosh-soft.mp3", 0.8, LANDS + 0.05)
            .filter(&[Biquad::highpass(500.0, 0.7)])
            .fade(0.12, 0.2);
        if last {
            // It comes closer all the time, and fills the picture from side to side.
            let air = lib
                .get("earshot/whoosh-soft.mp3")
                .peak_at(0.0)
                .repitch(0.45)
                .lead(0.44)
                .filter(&[Biquad::highpass(300.0, 0.7)])
                .fade(0.2, 0.25);
            stem.put(
                &air,
                at(time + LANDS - 0.02).db(-24.0).width(1.7).plain(-14.0),
            );
        } else {
            stem.put(
                &panned(&air.mid(), way),
                at(time + 0.02).db(-32.0).plain(-10.0),
            );
        }
        let back = voices[i].at_note(
            BACK[i],
            [0.9, 0.8, 0.9, 0.55, 0.85, 1.0, 1.05][i],
            0.5,
            &mut rng,
        );
        let from = BEAT / 2.0;
        stem.put(
            &panned(&back, |t| way(from + t)),
            at(time + from)
                .db(near - if last { 19.0 } else { 21.0 + 0.3 * i as f32 })
                .plain(-2.0 - 1.5 * near)
                .sky(-16.0),
        );
        // It touches the water, and opens its wings.
        let touch = drops[[1, 7, 3, 11, 0, 5, 9][i]]
            .clone()
            .repitch([1.0, 1.15, 0.9, 1.3, 1.05, 1.2, 0.8][i]);
        stem.put(
            &touch,
            at(time + LANDS).db(near - 29.0).pan(pan).plain(-3.0),
        );
        for k in 0..3 {
            let spot = at(time + LANDS + 0.045 * k as f32)
                .db(near - 39.0 - 1.5 * k as f32)
                .pan(pan + wobble(&mut rng, 0.1))
                .plain(0.0);
            stem.put_mono(&chip(lib, [93.0, 98.0, 105.0][k], 0.5), spot);
        }
        if last {
            break;
        }
        let from = time + LANDS + 0.04;
        let force = |t: f32| curve(&[(from, 0.75), (from + 0.25, 0.6), (from + 0.45, 0.0)], t);
        f.wings.fly(
            &mut stem,
            Flyer {
                size: rng.range(0.7, 0.9),
                rate: rng.range(7.5, 8.6),
                db: near - 23.0,
            },
            (from, from + 0.45),
            Motion {
                rate: |_| 1.0,
                force,
                path: |_| [2.0 * pan, 0.1, 1.4],
            },
            at(0.0).plain(-12.0),
            &mut rng,
        );
    }
    // The eighth note does not come. The seven rise instead.
    f.whirl(&mut stem, &mut rng);
    stem
}

/// How one wave of the tree sounds. Every time the camera is somewhere else.
struct Wave {
    /// Calls that are heard, and the seconds in which most of them come.
    calls: f32,
    spread: f32,
    /// How far away the voices are, from 0 (at the ear) to 3 (at the horizon).
    far: (f32, f32),
    /// How far to the sides the wave runs, from 0 to 1.
    wide: f32,
    /// Level of a voice, and how many of them ring like glass.
    db: f32,
    glass: f32,
    /// Levels of the wings that push off together, and of the ground below.
    wings: f32,
    ground: f32,
}

const WAVES: [Wave; 5] = [
    // In front of the first seven.
    Wave {
        calls: 14.0,
        spread: 0.7,
        far: (0.0, 0.8),
        wide: 0.45,
        db: -20.5,
        glass: 0.12,
        wings: -21.0,
        ground: -20.0,
    },
    // In the crown. The near birds are in `crown`, these are the ones behind them.
    Wave {
        calls: 26.0,
        spread: 0.7,
        far: (0.8, 2.0),
        wide: 1.0,
        db: -22.0,
        glass: 0.0,
        wings: -24.0,
        ground: -21.0,
    },
    // Wide and low over the water.
    Wave {
        calls: 74.0,
        spread: 0.36,
        far: (0.6, 2.2),
        wide: 0.8,
        db: -19.5,
        glass: 0.5,
        wings: -17.0,
        ground: -14.0,
    },
    // From the sky: small, far below, and mostly light.
    Wave {
        calls: 84.0,
        spread: 0.5,
        far: (1.3, 3.0),
        wide: 0.7,
        db: -17.5,
        glass: 0.95,
        wings: -25.0,
        ground: -18.0,
    },
    // All of it.
    Wave {
        calls: 126.0,
        spread: 0.36,
        far: (0.0, 3.0),
        wide: 1.0,
        db: -22.5,
        glass: 0.6,
        wings: -12.0,
        ground: -9.5,
    },
];

/// Every bird calls seven more. Each bar the wave starts in the middle and runs outwards,
/// with more voices, more lights and more weight.
pub fn tree(f: &Foley) -> Stem {
    let mut rng = Rng::new(40);
    let mut stem = Stem::between(LEVELS[0] - 0.5, BURST + 2.0);
    let flock = f.flock_of_voices(41);
    let lib = f.lib;
    let mut flames = Vec::new();
    for (name, count) in [
        ("earshot/match-light.mp3", 14),
        ("game-sounds/freesound/matchstick-1.mp3", 6),
        ("game-sounds/freesound/matchstick-3.mp3", 6),
    ] {
        flames.extend(
            crumbs(&lib.hit(name).mid(), count, (0.05, 0.16), &mut rng)
                .into_iter()
                .map(|x| highpassed(x, 1000.0)),
        );
    }
    let glints: Vec<Vec<f32>> = [86.0, 90.0, 93.0, 98.0, 102.0, 105.0]
        .iter()
        .map(|midi| chip(lib, *midi, 0.45))
        .collect();
    for (i, wave) in WAVES.iter().enumerate() {
        let start = LEVELS[i];
        let end = LEVELS.get(i + 1).copied().unwrap_or(COMPLETE);
        // The new voices come at once. Then one hears single birds again, until the next wave.
        let density = |t: f32| {
            wave.calls * (0.8 * (-(t - start) / wave.spread).exp() / wave.spread + 0.2 / BAR)
        };
        let reach = |t: f32| 0.25 + 0.75 * smooth(start, start + 0.9, t) * wave.wide;
        scatter(&mut rng, (start, end - 0.02), density, |rng, t| {
            let far = mix(wave.far.0, wave.far.1, rng.unit()).min(2.99).floor();
            let layer = &flock.layers[far as usize];
            // The call climbs the tree: low at the trunk, high at the tips.
            let climb = (0.12 + 0.76 * smooth(start, start + 0.8, t) + rng.gauss() * 0.13)
                .clamp(0.0, 0.999);
            let voice = &layer[(climb * layer.len() as f32) as usize];
            let pan = reach(t) * (2.0 * rng.unit() - 1.0);
            // Half of them keep to the beat, so that it dances.
            let grid = BEAT / 4.0;
            let time = if rng.unit() < 0.5 {
                (t / grid).round() * grid + wobble(rng, 0.008)
            } else {
                t
            }
            .max(start);
            let level = wave.db - 6.0 * far;
            let spot = at(time)
                .db(level + wobble(rng, 2.5))
                .pan(pan)
                .dry(-1.5 * far)
                .plain(-9.0 + 4.0 * far);
            stem.put_mono(voice, spot);
            // The light that comes on with it.
            if rng.unit() < 0.4 {
                let flame = &flames[rng.below(flames.len())];
                stem.put_mono(
                    flame,
                    at(time - 0.03)
                        .db(level - 11.0 + 3.0 * far + wobble(rng, 3.0))
                        .pan(pan)
                        .plain(-5.0),
                );
            }
            if rng.unit() < wave.glass {
                let glint = &glints[rng.below(glints.len())];
                stem.put_mono(
                    glint,
                    at(time - 0.02)
                        .db(level - 11.0 + 5.0 * far + wobble(rng, 3.0))
                        .pan(pan)
                        .plain(0.0),
                );
            }
        });
        let size = i as f32 / 4.0;
        // They leave their parents: a push of many wings, and two smaller ones.
        for k in 0..3 {
            let wings = f.wings.stroke(
                [7, 16, 30, 45, 60][i],
                (0.7, mix(1.0, 2.0, size)),
                mix(0.022, 0.05, size) + 0.02 * k as f32,
                &mut rng,
            );
            stem.put(
                &wings,
                at(start + 0.012 + 0.135 * k as f32)
                    .db(wave.wings - 4.5 * k as f32)
                    .width(1.2)
                    .plain(-12.0),
            );
        }
        // The wave itself: fire that catches, and the ground under it.
        let bloom = piece(
            lib,
            "earshot/fire-whoosh.mp3",
            mix(1.5, 0.62, size),
            mix(1.0, 2.2, size),
        )
        .filter(&[Biquad::highpass(70.0, 0.7)])
        .peak_at(0.0);
        stem.put(
            &bloom,
            at(start).db(wave.ground - 2.0).width(1.3).plain(-8.0),
        );
        let root = [35.0, 37.0, 38.0, 40.0, 30.0][i];
        stem.put_mono(
            &sub(hertz(root), 0.4, 0.008, mix(0.25, 0.7, size)),
            at(start).db(wave.ground),
        );
        // Threads shoot out to both sides.
        let threads = [7, 12, 20, 30, 44][i];
        for _ in 0..threads {
            let late = 0.9 * rng.unit().powf(1.6);
            let speed = rng.log_range(1.7, 3.4);
            let zip = lib
                .get("earshot/swish-fast.mp3")
                .cut(0.13, 0.56)
                .peak_at(0.0)
                .repitch(speed)
                .filter(&[Biquad::highpass(1500.0, 0.7)])
                .fade(0.02, 0.03);
            let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let zip = panned(&zip.mid(), |t| side * (0.1 + 5.0 * t));
            stem.put(
                &zip,
                at(start + late)
                    .db(-34.0 - 1.0 * i as f32 + wobble(&mut rng, 2.5))
                    .plain(-6.0),
            );
        }
    }
    f.first_births(&mut stem);
    f.crown_births(&mut stem);
    f.crown(&mut stem, LEVELS[1], LEVELS[2]);
    // Seen from the sky the tree is a ring of light: glass, and rings that run over the water.
    let (from, to) = (LEVELS[3], LEVELS[4]);
    for (midi, pan, level) in [(88.0, -0.7, -30.0), (95.0, 0.7, -32.0), (91.0, 0.1, -33.0)] {
        let tone = glass(lib, midi, to - from + 0.3, 0.5, 0.6);
        stem.put_mono(&tone, at(from).db(level).pan(pan).plain(-3.0).sky(-6.0));
    }
    let wash = piece(lib, "earshot/waves-sand.mp3", 1.0, to - from)
        .filter(&[Biquad::highpass(500.0, 0.6), Biquad::lowpass(3800.0, 0.6)])
        .fade(0.3, 1.2);
    stem.put(&wash, at(from).db(-31.0).width(1.6).plain(-6.0));
    // It grows: slow wood, and threads under load.
    for (name, time, speed, level, pan) in [
        ("earshot/swing-creak.mp3", 41.2, 0.5, -38.0, -0.4),
        ("earshot/floor-creak.mp3", 43.6, 0.6, -32.0, 0.6),
        ("earshot/door-creak.mp3", 45.7, 0.42, -34.0, -0.2),
        ("earshot/door-creak.mp3", 50.6, 0.3, -28.0, 0.0),
    ] {
        let creak = piece(lib, name, speed, 1.9)
            .filter(&[Biquad::lowpass(1500.0, 0.6), Biquad::highpass(80.0, 0.7)])
            .fade(0.08, 0.8)
            .peak_at(0.0);
        stem.put(&creak, at(time).db(level).pan(pan).plain(-3.0));
    }
    // All those who are there already: a crown that hums with wings and voices.
    let keys = [
        (
            45.0,
            Company {
                wings: 25.0,
                calls: 2.0,
                far: 0.85,
                db: -45.0,
                voice: -30.0,
            },
        ),
        (
            49.9,
            Company {
                wings: 40.0,
                calls: 5.0,
                far: 0.9,
                db: -41.0,
                voice: -29.0,
            },
        ),
        (
            50.0,
            Company {
                wings: 60.0,
                calls: 12.0,
                far: 0.75,
                db: -31.0,
                voice: -26.0,
            },
        ),
        (
            COMPLETE,
            Company {
                wings: 60.0,
                calls: 40.0,
                far: 0.6,
                db: -28.0,
                voice: -17.0,
            },
        ),
    ];
    f.company(&mut stem, (45.0, COMPLETE), &keys, |_| (-1.0, 1.0), 450);
    // Everything stops at once.
    stem.ride(|t| smooth(COMPLETE + 0.05, COMPLETE - 0.01, t))
}

/// 117,649 birds are there. One wave of light climbs from the root to the highest twig, and
/// all that it touches rings. Then the tree holds its breath.
pub fn inhale(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(53);
    let mut stem = Stem::between(COMPLETE - 0.2, BURST + 0.5);
    let long = TOP - COMPLETE;
    let steps = [2.0, 4.0, 6.0, 7.0, 9.0, 11.0, 13.0];
    // Four octaves of the scale. The low ones are dull and short, the high ones ring.
    let notes: Vec<f32> = (0..27)
        .map(|i| 72.0 + 12.0 * (i / 7) as f32 + steps[i % 7])
        .map(|midi| f32::min(midi, 114.0))
        .collect();
    let bells: Vec<Vec<f32>> = notes
        .iter()
        .map(|midi| chip(lib, *midi, mix(0.12, 0.6, (midi - 72.0) / 42.0)))
        .collect();
    let flock = f.flock_of_voices(54);
    let count = 84;
    for i in 0..count {
        let k = i as f32 / (count - 1) as f32;
        let time = COMPLETE + long * k.powf(0.9) + wobble(&mut rng, 0.007);
        // It starts in the trunk and gets as wide as the crown.
        let pan = [-1.0, 1.0][i % 2] * k.powf(0.7) * rng.range(0.35, 1.0);
        let place = (k * (notes.len() - 1) as f32 + rng.range(-1.1, 1.1))
            .clamp(0.0, notes.len() as f32 - 1.0) as usize;
        let spot = at(time)
            .db(mix(-29.0, -18.0, k) + wobble(&mut rng, 2.0))
            .pan(pan);
        stem.put_mono(
            &bells[place],
            spot.plain(mix(-16.0, -5.0, k)).sky(mix(-26.0, -9.0, k)),
        );
        if i % 3 == 1 {
            let layer = &flock.layers[usize::from(i % 2 == 0)];
            let voice =
                &layer[((k + rng.gauss() * 0.05).clamp(0.0, 0.99) * layer.len() as f32) as usize];
            stem.put_mono(
                voice,
                at(time).db(mix(-26.0, -18.0, k)).pan(-pan).plain(-9.0),
            );
        }
    }
    for (side, detune) in [(-1.0_f32, 0.0), (1.0, 0.07)] {
        let tone = bend(&glass(lib, 62.0 + detune, 5.0, 0.3, 0.05), |t| {
            semitones(36.0 * (t / long).clamp(0.0, 1.0))
        });
        let mut tone = tone[..samples(long + 0.5).min(tone.len())].to_vec();
        crate::dsp::fade(&mut tone, 0.3, 0.45);
        stem.put(
            &panned(&tone, |t| side * smooth(0.0, long, t)),
            at(COMPLETE).db(-23.0).plain(-14.0),
        );
    }
    let end = BREATH.0 + 0.1;
    let air = f.wind(
        GALE,
        (COMPLETE, end),
        0.5,
        &[(COMPLETE, -52.0), (TOP, -30.0), (end, -40.0)],
        &[(COMPLETE, 300.0), (TOP, 5200.0)],
        1.1,
    );
    stem.put(&air, at(COMPLETE).width(1.5).plain(-10.0));
    // A hundred thousand small breaths, and one that is close.
    let gasp = lib
        .get("game-sounds/freesound/gasp-2.mp3")
        .trimmed()
        .peak_at(0.0);
    for (speed, level, pan) in [
        (1.25, -15.0, 0.0),
        (1.4, -21.0, -0.7),
        (1.55, -21.0, 0.7),
        (1.8, -23.0, -0.3),
    ] {
        let gasp = gasp.clone().repitch(speed).filter(&[
            Biquad::highpass(600.0 * speed, 0.7),
            Biquad::lowpass(5000.0, 0.7),
        ]);
        stem.put(
            &gasp.cut(0.0, 0.62).fade(0.12, 0.2),
            at(BREATH.0 - 0.06).db(level).pan(pan).plain(-16.0),
        );
    }
    stem
}

impl Foley<'_> {
    /// In the crown of the tree, while the callers of [`Foley::crown_births`] sing.
    fn crown(&self, stem: &mut Stem, from: f32, to: f32) {
        let mut rng = Rng::new(425);
        // Then feathers, so near that one feels them. Some hop to the next twig, others hover
        // with slow wide wings and look out.
        for (late, long, pan, level, rate, size) in [
            (0.74, 0.44, -0.9_f32, -13.0, 8.6, 0.75),
            (1.0, 1.15, 0.6, -11.0, 4.6, 1.0),
            (1.6, 0.85, -0.7, -12.0, 5.4, 0.9),
        ] {
            let time = from + late;
            let force = |t: f32| {
                curve(
                    &[
                        (time, 0.6),
                        (time + 0.3 * long, 0.85),
                        (time + 0.7 * long, 0.75),
                        (time + long, 0.0),
                    ],
                    t,
                )
            };
            let path = |t: f32| {
                [
                    1.5 * pan + 0.8 * (t - time) * -pan.signum(),
                    0.2 + 0.7 * (t - time),
                    0.75,
                ]
            };
            self.wings.fly(
                stem,
                Flyer {
                    size,
                    rate,
                    db: level + 3.0,
                },
                (time, (time + long).min(to)),
                Motion {
                    rate: |_| 1.0,
                    force,
                    path,
                },
                at(0.0).plain(-18.0),
                &mut rng,
            );
            let settle = piece(
                self.lib,
                "earshot/cloth-rustle.mp3",
                rng.range(1.5, 1.9),
                0.25,
            )
            .filter(&[Biquad::highpass(600.0, 0.6)])
            .fade(0.04, 0.15);
            stem.put(
                &settle,
                at((time + long - 0.05).min(to - 0.2))
                    .db(level - 16.0)
                    .pan(0.8 * pan)
                    .plain(-16.0),
            );
        }
        // The threads between them begin to glow, each on its own tone.
        for (i, (midi, pan)) in [(86.0, -0.8), (93.0, 0.85), (91.0, -0.3), (98.0, 0.4)]
            .into_iter()
            .enumerate()
        {
            let begin = from + 0.55 + 0.3 * i as f32;
            let tone = glass(self.lib, midi, to - begin + 0.4, 0.35, 0.5);
            stem.put_mono(&tone, at(begin).db(-44.0).pan(pan).plain(-8.0));
        }
    }
}

/// The voices and the wings of a stream of birds, near or far.
struct Company {
    /// Birds that are heard at the same time.
    wings: f32,
    /// Calls per second.
    calls: f32,
    /// 0 near to 1 far.
    far: f32,
    /// Levels of the wings and of the calls.
    db: f32,
    voice: f32,
}

impl Foley<'_> {
    fn company(
        &self,
        stem: &mut Stem,
        span: (f32, f32),
        keys: &[(f32, Company)],
        sides: impl Fn(f32) -> (f32, f32) + Sync,
        seed: u64,
    ) {
        let read = |t: f32, value: fn(&Company) -> f32| {
            let points: Vec<(f32, f32)> = keys.iter().map(|(t, c)| (*t, value(c))).collect();
            curve(&points, t)
        };
        let mut wings = Stem::between(span.0 - 0.1, span.1 + 0.6);
        self.wings.flock(
            &mut wings,
            span,
            &Crowd {
                birds: |t| read(t, |c| c.wings),
                distance: |t| read(t, |c| c.far),
                sides: &sides,
            },
            at(0.0).plain(-11.0),
            seed,
        );
        stem.add(&wings.ride(|t| db(read(t, |c| c.db))));
        let flock = self.flock_of_voices(seed + 1);
        let mut rng = Rng::new(seed + 2);
        scatter(
            &mut rng,
            span,
            |t| read(t, |c| c.calls),
            |rng, t| {
                let far = (read(t, |c| c.far) + rng.gauss() * 0.2).clamp(0.0, 0.99);
                let layer = &flock.layers[(far * 3.0) as usize];
                let (left, right) = sides(t);
                let level = read(t, |c| c.voice) - 7.0 * far + wobble(rng, 3.0);
                stem.put_mono(
                    &layer[rng.below(layer.len())],
                    at(t)
                        .db(level)
                        .pan(mix(left, right, rng.unit()))
                        .plain(-6.0 + 5.0 * far),
                );
            },
        );
    }

    /// Birds that pass the listener one by one, each with its own way, size and pace.
    fn passers(
        &self,
        stem: &mut Stem,
        starts: &[f32],
        speed: (f32, f32),
        level: f32,
        rng: &mut Rng,
    ) {
        for &start in starts {
            let direction = if rng.unit() < 0.72 { 1.0 } else { -1.0 };
            let v = rng.range(speed.0, speed.1);
            let life = (15.0 / v).clamp(1.1, 2.8);
            let (near, high) = (
                rng.range(1.2, 3.4) * if rng.unit() < 0.3 { -1.0 } else { 1.0 },
                rng.range(-0.8, 2.4),
            );
            let lean = rng.range(-0.5, 0.5);
            let middle = start + life / 2.0;
            let path = move |t: f32| {
                let s = v * (t - middle);
                [direction * s, high + 0.15 * s, near - lean * s]
            };
            let bird = Flyer {
                size: rng.range(0.7, 1.2),
                rate: rng.range(7.3, 8.6),
                db: level + wobble(rng, 2.0),
            };
            // Some of them glide past.
            let rest = if rng.unit() < 0.35 {
                middle + rng.range(-0.5, 0.3)
            } else {
                99.0
            };
            let force = move |t: f32| {
                if (rest..rest + 0.35).contains(&t) {
                    0.0
                } else {
                    0.92
                }
            };
            self.wings.fly(
                stem,
                bird,
                (start, start + life),
                Motion {
                    rate: |_| 1.0,
                    force,
                    path,
                },
                // Dry. An echo of such near strokes is a gunfight.
                at(0.0).plain(-24.0),
                rng,
            );
            // The air it cuts, when it is so close that one feels it.
            if near.abs() < 2.0 {
                let (name, peak) = [
                    ("earshot/whoosh-soft.mp3", 0.2),
                    ("earshot/swish-fast.mp3", 0.35),
                    ("earshot/whoosh-low.mp3", 0.28),
                ][rng.below(3)];
                let speed = rng.range(0.9, 1.4);
                let air = self
                    .lib
                    .get(name)
                    .peak_at(0.0)
                    .repitch(speed)
                    .filter(&[Biquad::lowpass(5000.0, 0.6)])
                    .fade(0.05, 0.1);
                let side = |t: f32| (direction * 3.0 * (t - peak / speed) / 0.4).clamp(-0.9, 0.9);
                stem.put(
                    &panned(&air.mid(), side).lead(peak / speed),
                    at(middle).db(level - 11.0 - 3.0 * near.abs()).plain(-16.0),
                );
            }
            if rng.unit() < 0.42 {
                let list = [&self.birds.falls, &self.birds.songs, &self.birds.songs][rng.below(3)];
                let voice = list[rng.below(list.len())].at_note(
                    FIELD[2 + rng.below(6)],
                    rng.range(0.6, 0.9),
                    0.7,
                    rng,
                );
                stem.fly(
                    &voice,
                    at(middle - rng.range(0.05, 0.35))
                        .db(level - 11.0)
                        .plain(-6.0),
                    path,
                );
            }
        }
    }
}

/// All leaves take off at once.
pub fn burst(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(55);
    let mut stem = Stem::between(BURST - 0.3, STREAM + 3.0);
    // The first stroke is one sound: a hundred thousand wings push the air down.
    let slam = piece(lib, "earshot/explosion-huge.mp3", 0.9, 3.0)
        .filter(&[Biquad::lowpass(1600.0, 0.6), Biquad::highpass(28.0, 0.7)])
        .peak_at(0.0);
    stem.put(&slam, at(BURST).db(-8.0).plain(-13.0));
    let push = lib
        .get("earshot/whoosh-deep.mp3")
        .cut(0.3, 1.8)
        .peak_at(0.0)
        .repitch(0.75)
        .lead(0.12);
    stem.put(&push, at(BURST).db(-11.0).width(1.4).plain(-14.0));
    stem.put_mono(&sub(hertz(35.0), 0.7, 0.004, 0.5), at(BURST).db(-8.0));
    // Everybody pushes off together. The first strokes of all wings are one, then every bird
    // finds its own pace and the beat dissolves into a storm.
    let giant = lib
        .get("game-sounds/opengameart/wing_flap-1.mp3")
        .cut(0.1, 1.1)
        .peak_at(0.0)
        .repitch(1.18)
        .fade(0.05, 0.4);
    let mut time = BURST + 0.004;
    for i in 0..6 {
        let k = i as f32 / 5.0;
        let stroke = f
            .wings
            .stroke(60, (0.8, mix(2.4, 1.4, k)), mix(0.012, 0.12, k), &mut rng);
        stem.put(&stroke, at(time).db(mix(-1.0, -11.0, k)).plain(-12.0));
        if i < 4 {
            let low = giant.clone().repitch(1.0 + 0.05 * i as f32);
            let peak = 0.24 / 1.18 / (1.0 + 0.05 * i as f32);
            stem.put(
                &low.lead(peak),
                at(time + 0.02)
                    .db(-7.0 - 1.6 * i as f32)
                    .pan([0.0, -0.5, 0.5, -0.2][i])
                    .plain(-14.0),
            );
        }
        time += 0.128 + 0.0012 * i as f32;
    }
    let keys = [
        (
            BURST,
            Company {
                wings: 60.0,
                calls: 14.0,
                far: 0.25,
                db: -19.0,
                voice: -20.0,
            },
        ),
        (
            55.7,
            Company {
                wings: 140.0,
                calls: 34.0,
                far: 0.3,
                db: -16.0,
                voice: -17.0,
            },
        ),
        (
            56.8,
            Company {
                wings: 140.0,
                calls: 30.0,
                far: 0.4,
                db: -18.0,
                voice: -17.0,
            },
        ),
        (
            58.4,
            Company {
                wings: 100.0,
                calls: 20.0,
                far: 0.55,
                db: -21.0,
                voice: -19.0,
            },
        ),
        (
            60.0,
            Company {
                wings: 60.0,
                calls: 12.0,
                far: 0.6,
                db: -26.0,
                voice: -23.0,
            },
        ),
        (
            61.0,
            Company {
                wings: 30.0,
                calls: 5.0,
                far: 0.6,
                db: -33.0,
                voice: -28.0,
            },
        ),
    ];
    // The storm rises on the left and passes overhead to the right.
    let sides = |t: f32| {
        let k = smooth(BURST, 58.0, t);
        (mix(-1.0, -0.75, k), mix(0.35, 1.0, smooth(BURST, 56.0, t)))
    };
    f.company(&mut stem, (BURST, 61.0), &keys, sides, 550);
    // The plan: one after the other the pieces light up.
    let steps = [86.0, 90.0, 93.0, 98.0, 102.0, 105.0, 110.0];
    for i in 0..18 {
        let k = i as f32 / 17.0;
        let time = mix(PLAN.0, PLAN.1, k) + wobble(&mut rng, 0.03);
        let note = steps[(i / 3 + i % 3).min(6)];
        stem.put_mono(
            &chip(lib, note, 0.8),
            at(time)
                .db(-17.0)
                .pan(0.8 * (2.0 * rng.unit() - 1.0))
                .plain(-4.0),
        );
    }
    // The roar under it.
    let level = [
        (BURST, -26.0),
        (55.4, -18.0),
        (56.5, -21.0),
        (58.5, -27.0),
        (60.0, -34.0),
        (62.0, -60.0),
    ];
    let roar = f.wind(
        "asset-library/Effects/Weather/Thunder-Mid-Crack-Rumble.ogg",
        (BURST, 62.0),
        5.5,
        &level,
        &[(BURST, 130.0), (56.0, 240.0), (60.0, 150.0)],
        0.5,
    );
    stem.put(&roar, at(BURST).width(1.3).plain(-16.0));
    let wash = f.wind(
        GALE,
        (BURST, 62.0),
        1.2,
        &[
            (BURST, -36.0),
            (55.35, -24.0),
            (56.6, -28.0),
            (59.0, -35.0),
            (62.0, -60.0),
        ],
        &[(BURST, 420.0), (55.8, 1100.0), (58.0, 700.0), (62.0, 500.0)],
        0.8,
    );
    stem.put(&wash, at(BURST).width(1.4).plain(-14.0));
    let starts: Vec<f32> = (0..9)
        .map(|i| BURST - 0.1 + 0.48 * i as f32 + wobble(&mut rng, 0.08))
        .collect();
    f.passers(&mut stem, &starts, (8.0, 14.0), -3.5, &mut rng);
    stem
}

/// Wing to wing. They overtake on both sides.
pub fn stream(f: &Foley) -> Stem {
    let mut rng = Rng::new(60);
    let mut stem = Stem::between(STREAM - 1.0, LIFT + 1.0);
    let keys = [
        (
            STREAM - 0.5,
            Company {
                wings: 40.0,
                calls: 4.0,
                far: 0.6,
                db: -40.0,
                voice: -32.0,
            },
        ),
        (
            STREAM,
            Company {
                wings: 60.0,
                calls: 9.0,
                far: 0.4,
                db: -35.0,
                voice: -26.0,
            },
        ),
        (
            63.6,
            Company {
                wings: 60.0,
                calls: 8.0,
                far: 0.4,
                db: -35.0,
                voice: -26.0,
            },
        ),
        (
            64.6,
            Company {
                wings: 60.0,
                calls: 11.0,
                far: 0.4,
                db: -33.0,
                voice: -25.0,
            },
        ),
        (
            LIFT,
            Company {
                wings: 60.0,
                calls: 11.0,
                far: 0.4,
                db: -33.0,
                voice: -27.0,
            },
        ),
    ];
    f.company(
        &mut stem,
        (STREAM - 0.5, LIFT),
        &keys,
        |t| (-1.0 + 0.3 * (t * 0.9).sin(), 1.0),
        600,
    );
    // The first bird, right in front of us.
    let force = |t: f32| {
        if (61.55..61.95).contains(&t) || (63.0..63.3).contains(&t) {
            0.0
        } else {
            0.74
        }
    };
    f.wings.fly(
        &mut stem,
        Flyer { db: -11.0, ..FIRST },
        (STREAM - 0.2, LIFT - 0.1),
        Motion {
            rate: |t| 1.0 + 0.15 * smooth(TAUT, LIFT, t),
            force,
            path: |t: f32| [0.35 * (t * 1.7).sin(), 0.2, 1.5],
        },
        at(0.0).plain(-18.0),
        &mut rng,
    );
    let starts: Vec<f32> = (0..6)
        .map(|i| STREAM - 0.4 + 0.76 * i as f32 + wobble(&mut rng, 0.1))
        .collect();
    f.passers(&mut stem, &starts, (6.5, 11.0), -6.0, &mut rng);
    // Help comes. One after the other they brake, take hold of the thread and say so.
    let hands = [
        (0.0, -0.8),
        (0.13, 0.85),
        (0.24, -0.4),
        (0.38, 0.5),
        (0.52, -0.95),
        (0.63, 0.2),
    ];
    for (i, (late, pan)) in hands.into_iter().enumerate() {
        let there = HELP.0 + 0.12 + late;
        let path = move |t: f32| {
            let left = ((there - t) / 0.6).clamp(0.0, 1.0);
            [pan * (1.9 + 3.0 * left), 0.1 + 0.8 * left, 1.2 - 3.4 * left]
        };
        let force = move |t: f32| {
            curve(
                &[
                    (there - 0.6, 0.6),
                    (there - 0.1, 0.95),
                    (there + 0.12, 0.7),
                    (there + 0.5, 0.0),
                ],
                t,
            )
        };
        // The first and the last are close, the others a flutter behind them.
        let bird = Flyer {
            size: rng.range(0.7, 1.0),
            rate: rng.range(7.2, 8.4),
            db: if i % 5 == 0 { -10.0 } else { -16.0 },
        };
        f.wings.fly(
            &mut stem,
            bird,
            (there - 0.6, there + 0.15),
            Motion {
                rate: |_| 1.0,
                force,
                path,
            },
            at(0.0).plain(-22.0),
            &mut rng,
        );
        let here = f.birds.falls[i % 4].at_note(
            [102.0, 98.0, 105.0, 100.0, 107.0, 95.0][i],
            0.75,
            0.6,
            &mut rng,
        );
        stem.put_mono(&here, at(there + 0.07).db(-20.0).pan(pan).plain(-6.0));
    }
    // The first bird looks to one side, and to the other.
    for (time, high) in DISBELIEF.into_iter().zip([104.0, 108.0]) {
        let [_, ask] = f.birds.question(high, 0.14, &mut rng);
        stem.put_mono(&ask, at(time).db(-17.0).plain(-8.0));
    }
    let level = [
        (STREAM - 0.5, -50.0),
        (STREAM + 0.3, -31.0),
        (62.0, -33.0),
        (64.0, -30.0),
        (LIFT, -26.0),
    ];
    let colour = [
        (59.5, 600.0),
        (60.7, 1000.0),
        (61.8, 700.0),
        (62.9, 1150.0),
        (LIFT, 1500.0),
    ];
    let wind = f.wind(GALE, (STREAM - 0.5, LIFT), 0.4, &level, &colour, 0.7);
    stem.put(&wind, at(STREAM - 0.5).width(1.4).plain(-18.0));
    stem.ride(|t| smooth(LIFT - 0.03, LIFT - 0.09, t))
}

/// Hundreds of threads tighten, one after the other, then all.
pub fn taut(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(63);
    let mut stem = Stem::between(TAUT - 0.3, LIFT + 0.5);
    let k = |t: f32| smooth(TAUT, LIFT, t);
    // All of them at once: a flash, and a thousand strings that are suddenly straight.
    for (name, speed, pan, level) in [
        ("tiny-orchestra/celliPizz/D3.mp3", 1.0, -0.65, -17.0),
        ("tiny-orchestra/violinsPizz/A3.mp3", 1.0, 0.65, -17.0),
        ("tiny-orchestra/celliPizz/D3.mp3", 3.0, 0.3, -17.0),
        ("tiny-orchestra/violinsPizz/A3.mp3", 2.0, -0.3, -17.0),
    ] {
        let string = bend(&lib.hit(name).cut(0.0, 1.2).mid(), |t| {
            speed * semitones(-2.5 * (-t * 16.0).exp())
        });
        stem.put_mono(&string, at(TAUT).db(level).pan(pan).plain(-10.0));
    }
    let grip = lib
        .hit("earshot/leather-grab.mp3")
        .cut(0.0, 0.3)
        .peak_at(0.0)
        .fade(0.0, 0.15);
    stem.put(&grip, at(TAUT).db(-15.0).width(1.6).plain(-12.0));
    for (i, midi) in [81.0, 86.0, 90.0, 93.0, 98.0].into_iter().enumerate() {
        stem.put_mono(
            &chip(lib, midi, 0.8),
            at(TAUT + 0.004 * i as f32)
                .db(-23.0)
                .pan([-0.8, 0.8, 0.0, -0.4, 0.45][i])
                .plain(-4.0),
        );
    }
    let mut fibres = crumbs(
        &lib.hit("asset-library/Effects/Doors/Door-Creak-Short.ogg")
            .mid(),
        14,
        (0.02, 0.07),
        &mut rng,
    );
    fibres.extend(crumbs(
        &lib.hit("earshot/leather-grab.mp3").mid(),
        8,
        (0.03, 0.09),
        &mut rng,
    ));
    fibres.extend(crumbs(
        &lib.hit("earshot/swing-creak.mp3").mid(),
        8,
        (0.03, 0.09),
        &mut rng,
    ));
    scatter(
        &mut rng,
        (TAUT, LIFT - 0.07),
        |t| 12.0 + 170.0 * k(t).powf(1.6),
        |rng, t| {
            let up = semitones(9.0 * (t - TAUT) / (LIFT - TAUT));
            let bit = highpassed(
                repitch(&fibres[rng.below(fibres.len())], rng.range(0.8, 1.6) * up),
                500.0,
            );
            stem.put_mono(
                &bit,
                at(t)
                    .db(mix(-33.0, -23.0, k(t)) + wobble(rng, 3.0))
                    .pan((1.0 - 0.7 * k(t)) * (2.0 * rng.unit() - 1.0))
                    .plain(-9.0),
            );
        },
    );
    // The threads sing: a chord of glass that is pulled upwards.
    for (midi, pan) in [
        (62.0, -0.5),
        (66.0, 0.45),
        (69.0, -0.2),
        (74.0, 0.2),
        (78.0, 0.7),
        (81.0, -0.7),
    ] {
        let tone = glass(lib, midi + wobble(&mut rng, 0.06), 2.4, 0.1, 0.02);
        let tone = bend(&tone, |t| semitones(3.0 * (t / 1.2).powi(2)));
        let mut tone = tone[..samples(LIFT - TAUT - 0.06).min(tone.len())].to_vec();
        for (i, v) in tone.iter_mut().enumerate() {
            let t = i as f32 / SR;
            *v *= db(curve(&[(0.0, -46.0), (0.6, -36.0), (1.2, -25.0)], t))
                * (1.0 + 0.25 * (TAU * (7.0 + 8.0 * t) * t).sin());
        }
        crate::dsp::fade(&mut tone, 0.05, 0.004);
        stem.put_mono(&tone, at(TAUT).pan(pan).plain(-9.0));
    }
    // And below, the stone starts to answer.
    let groan = piece(lib, "earshot/door-creak.mp3", 0.21, 1.5)
        .filter(&[Biquad::lowpass(700.0, 0.6), Biquad::highpass(40.0, 0.7)])
        .peak_at(0.0);
    let groan = groan.cut(0.0, LIFT - 63.95 - 0.05).fade(0.4, 0.005);
    stem.put(&groan, at(63.95).db(-15.0).plain(-10.0));
    let rumble = bed(
        &lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"),
        LIFT - TAUT - 0.05,
        9.0,
    )
    .filter(&[Biquad::lowpass(130.0, 0.7)])
    .shape(|t| db(mix(-40.0, -17.0, smooth(0.0, 1.2, t))))
    .fade(0.1, 0.005);
    stem.put(&rumble, at(TAUT));
    stem
}

/// One light goes out. Its neighbours take the thread.
pub fn falter(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(71);
    let mut stem = Stem::between(LIFT, 77.0);
    // The others: near during the lift, then far away behind the one that falls, then back.
    let keys = [
        (
            LIFT + 0.3,
            Company {
                wings: 60.0,
                calls: 6.0,
                far: 0.5,
                db: -26.0,
                voice: -25.0,
            },
        ),
        (
            67.0,
            Company {
                wings: 70.0,
                calls: 10.0,
                far: 0.5,
                db: -23.0,
                voice: -24.0,
            },
        ),
        (
            ALL_RISE,
            Company {
                wings: 80.0,
                calls: 14.0,
                far: 0.5,
                db: -22.0,
                voice: -24.0,
            },
        ),
        (
            FALTER - 0.05,
            Company {
                wings: 80.0,
                calls: 14.0,
                far: 0.5,
                db: -24.0,
                voice: -24.0,
            },
        ),
        (
            FALTER + 0.12,
            Company {
                wings: 30.0,
                calls: 0.0,
                far: 0.95,
                db: -34.0,
                voice: -34.0,
            },
        ),
        (
            CAUGHT - 0.1,
            Company {
                wings: 30.0,
                calls: 0.0,
                far: 0.95,
                db: -36.0,
                voice: -34.0,
            },
        ),
        (
            73.6,
            Company {
                wings: 40.0,
                calls: 2.0,
                far: 0.7,
                db: -37.0,
                voice: -28.0,
            },
        ),
        (
            74.4,
            Company {
                wings: 50.0,
                calls: 9.0,
                far: 0.5,
                db: -32.0,
                voice: -23.0,
            },
        ),
        (
            75.2,
            Company {
                wings: 50.0,
                calls: 9.0,
                far: 0.5,
                db: -33.0,
                voice: -24.0,
            },
        ),
        (
            76.5,
            Company {
                wings: 40.0,
                calls: 3.0,
                far: 0.6,
                db: -38.0,
                voice: -31.0,
            },
        ),
    ];
    f.company(&mut stem, (LIFT + 0.3, 76.5), &keys, |_| (-1.0, 1.0), 710);
    // The light: it sputters, longer dark every time, and is gone.
    let out = FALTER + 0.42;
    let sputter = crumbs(
        &lib.hit("asset-library/Soundscape/Details/Detail-Tube-Flicker.ogg")
            .mid(),
        12,
        (0.01, 0.05),
        &mut rng,
    );
    scatter(
        &mut rng,
        (FALTER, out),
        |t| 40.0 * (1.0 - (t - FALTER) / 0.55),
        |rng, t| {
            let bit = highpassed(
                repitch(&sputter[rng.below(sputter.len())], rng.range(0.9, 1.4)),
                400.0,
            );
            stem.put_mono(
                &bit,
                at(t).db(-24.0 + wobble(rng, 3.0)).pan(0.12).plain(-14.0),
            );
        },
    );
    for (time, midi, level) in [
        (FALTER, 93.0, -25.0),
        (out, 89.0, -26.0),
        (out + 0.17, 86.0, -29.0),
        (out + 0.36, 81.0, -33.0),
    ] {
        stem.put_mono(
            &chip(lib, midi, 0.7),
            at(time)
                .db(level)
                .pan(0.12 + 0.2 * (time - FALTER))
                .plain(-3.0),
        );
    }
    // The wings still try, weaker and slower, while it falls behind and below.
    let path = |t: f32| {
        let s = (t - SLIP).max(0.0);
        [0.25 + 0.5 * s, 0.3 - 4.0 * s * s, 1.3 + 1.6 * s]
    };
    let force = |t: f32| {
        curve(
            &[
                (SLIP - 0.02, 0.86),
                (SLIP + 0.1, 0.7),
                (SLIP + 0.5, 0.52),
                (CAUGHT - 0.12, 0.4),
            ],
            t,
        )
    };
    let rate = |t: f32| {
        if t < SLIP {
            6.6
        } else {
            5.6 + 0.9 * (t * 9.0).sin()
        }
    };
    f.wings.fly(
        &mut stem,
        Flyer {
            size: 0.7,
            rate: 1.0,
            db: -8.0,
        },
        (FALTER, CAUGHT - 0.1),
        Motion { rate, force, path },
        at(0.0).plain(-14.0),
        &mut rng,
    );
    let cry = f.birds.songs[4].sing(1.5, 0.6, &mut rng, |hz, place| {
        hz * 1.1 * semitones(-7.0 * place)
    });
    stem.fly(&cry, at(SLIP + 0.04).db(-11.0).plain(-4.0), path);
    let level = [
        (SLIP, -60.0),
        (71.8, -36.0),
        (72.15, -27.0),
        (72.36, -23.0),
        (72.5, -60.0),
    ];
    let fall = f.wind(
        GALE,
        (SLIP, CAUGHT),
        2.0,
        &level,
        &[(SLIP, 700.0), (72.4, 1900.0)],
        1.6,
    );
    stem.put(&fall, at(SLIP).pan(0.15).plain(-16.0));
    // Three threads catch it.
    for (i, (from, midi)) in [(-0.9, 81.0), (0.95, 86.0), (-0.1, 90.0)]
        .into_iter()
        .enumerate()
    {
        let time = THREADS[i];
        let silk = lib
            .get("earshot/swish-fast.mp3")
            .cut(0.13, 0.56)
            .peak_at(0.0)
            .repitch(1.5 + 0.25 * i as f32)
            .filter(&[Biquad::highpass(800.0, 0.7)])
            .fade(0.03, 0.05);
        let silk = panned(&silk.mid(), |t| mix(from, 0.15, smooth(0.0, 0.16, t)));
        stem.put(&silk, at(time - 0.05).db(-19.0).plain(-10.0));
        let mut tone = glass(lib, midi, 1.6, 0.012, 0.3);
        for (k, v) in tone.iter_mut().enumerate() {
            *v *= (-(k as f32) / SR / 0.5).exp();
        }
        stem.put(
            &panned(&tone, |t| mix(from, 0.15, smooth(0.0, 0.25, t))),
            at(time).db(-26.0).plain(-3.0),
        );
    }
    let hold = piece(lib, "earshot/leather-grab.mp3", 0.9, 0.3);
    stem.put(
        &hold.each(|x| *x = lowpassed(std::mem::take(x), 2500.0)),
        at(CAUGHT).db(-21.0).pan(0.1).plain(-10.0),
    );
    stem.put_mono(&sub(hertz(33.0), 0.15, 0.05, 0.6), at(CAUGHT).db(-15.0));
    // `we have you`, `me too`: `thank ... thank you`, `come`.
    for (time, voice, note, long, level, pan) in [
        (72.82, &f.birds.songs[1], 95.0, 0.9, -17.0, -0.55),
        (73.12, &f.birds.songs[4], 98.0, 0.9, -17.0, 0.6),
        (73.52, &f.birds.songs[2], 100.0, 0.7, -16.0, 0.1),
        (73.8, &f.birds.falls[2], 102.0, 1.0, -17.0, 0.1),
        (74.05, &f.birds.small[0], 105.0, 0.8, -16.0, -0.15),
    ] {
        stem.put_mono(
            &voice.at_note(note, long, 0.5, &mut rng),
            at(time - 0.018).db(level).pan(pan).plain(-5.0),
        );
    }
    // The three hover and hold it. Then all fly on together.
    for (time, pan, level) in [
        (CAUGHT + 0.05, -0.7, -14.0),
        (CAUGHT + 0.12, 0.8, -20.0),
        (CAUGHT + 0.3, -0.15, -26.0),
        (73.4, 0.1, -16.0),
    ] {
        let force = |t: f32| {
            curve(
                &[
                    (time, 0.9),
                    (time + 0.4, 0.75),
                    (73.8, 0.75),
                    (73.95, 1.0),
                    (75.2, 0.7),
                ],
                t,
            )
        };
        let path = |t: f32| {
            [
                1.5 * pan,
                0.1 + 1.8 * (t - 73.85).max(0.0),
                1.3 + 3.2 * (t - 73.85).max(0.0),
            ]
        };
        let bird = Flyer {
            size: rng.range(0.7, 0.95),
            rate: rng.range(6.6, 7.8),
            db: level,
        };
        f.wings.fly(
            &mut stem,
            bird,
            (time, 75.2),
            Motion {
                rate: |_| 1.0,
                force,
                path,
            },
            at(0.0).plain(-14.0),
            &mut rng,
        );
    }
    stem
}
