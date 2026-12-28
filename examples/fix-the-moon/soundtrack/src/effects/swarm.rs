//! One call, seven answers, and what becomes of them: a tree, a storm of wings, a stream.

use std::f32::consts::TAU;

use super::Foley;
use crate::clock::{ALL_RISE, BAR, BEAT, BURST, CALL, CAUGHT, COMPLETE, FALTER, LEVELS, LIFT, STREAM, TAUT, answer};
use crate::dsp::{Biquad, Rng, SR, curve, db, filter, hertz, mix, repitch, samples, semitones, smooth};
use crate::foley::{bed, bend, crumbs, glass, highpassed, lowpassed, panned, piece, scatter, sub, sweep, texture};
use crate::mixer::{Stem, at, wobble};
use crate::wings::{FIRST, Flyer};

/// The call, two octaves above the piano.
const TUNE: [f32; 7] = [93.0, 98.0, 100.0, 102.0, 105.0, 103.0, 100.0];
/// What the seven sing back, together a chord that wants to go on.
const BACK: [f32; 7] = [100.0, 102.0, 95.0, 109.0, 100.0, 98.0, 107.0];
/// Where the seven are.
const PLACES: [f32; 7] = [-0.55, 0.5, -0.25, 0.75, -0.85, 0.3, 0.05];
/// Notes that fit all chords of the tree.
const FIELD: [f32; 9] = [90.0, 93.0, 95.0, 98.0, 100.0, 102.0, 105.0, 107.0, 110.0];

/// Short calls of many birds, near ones first.
struct Flock {
    layers: Vec<Vec<Vec<f32>>>,
}

impl Foley<'_> {
    /// Birds that call short notes, in the key of the music.
    fn flock_of_voices(&self, seed: u64) -> Flock {
        let mut rng = Rng::new(seed);
        let (mut a, mut b, mut c) = (0, 0, 0);
        let near: Vec<Vec<f32>> = (0..72)
            .map(|i| {
                let syllable = match i % 6 {
                    0 | 2 | 3 => Self::syllable(&self.birds.songs, &mut a, &mut rng),
                    1 | 4 => Self::syllable(&self.birds.falls, &mut b, &mut rng),
                    _ => Self::syllable(&self.birds.small, &mut c, &mut rng),
                };
                let note = FIELD[rng.below(FIELD.len())] + rng.gauss() * 0.12;
                syllable.at_note(note, rng.range(0.5, 1.05), rng.range(0.2, 0.7), &mut rng)
            })
            .collect();
        let far = |hz: f32| -> Vec<Vec<f32>> {
            near.iter()
                .map(|x| {
                    let mut x = x.clone();
                    filter(&mut x, &[Biquad::lowpass(hz, 0.6), Biquad::lowpass(hz * 1.3, 0.6)]);
                    x
                })
                .collect()
        };
        Flock { layers: vec![near.clone(), far(5200.0), far(3300.0)] }
    }

    /// A light that comes on: a match, very small, and the air it moves.
    fn spark(&self, stem: &mut Stem, time: f32, pan: f32, level: f32, speed: f32, send: f32) {
        let flame = self.lib.get("earshot/match-light.mp3").cut(0.03, 0.55).peak_at(0.0).repitch(speed);
        let flame = flame.filter(&[Biquad::highpass(900.0, 0.7), Biquad::high_shelf(6500.0, -5.0)]).fade(0.02, 0.22);
        stem.put(&flame, at(time).db(level).pan(pan).plain(send));
        let puff = piece(self.lib, "earshot/fire-whoosh.mp3", 2.3 * speed, 0.45).filter(&[Biquad::highpass(170.0, 0.7)]).peak_at(0.0);
        stem.put(&puff, at(time).db(level + 1.0).pan(pan).plain(send - 3.0));
    }
}

/// The bird sings seven notes. Each one lights another bird, and that one answers.
pub fn call(f: &Foley) -> Stem {
    let mut rng = Rng::new(35);
    let mut stem = Stem::between(CALL - 0.6, LEVELS[0] + 3.5);
    // It gathers itself: a breath of feathers before the first note.
    let ready = piece(f.lib, "earshot/cloth-rustle.mp3", 1.6, 0.3).filter(&[Biquad::highpass(600.0, 0.7)]).fade(0.06, 0.15);
    stem.put(&ready, at(CALL - 0.36).db(-33.0).plain(-10.0));
    let voices = [
        &f.birds.songs[0], &f.birds.falls[0], &f.birds.songs[2], &f.birds.small[1], &f.birds.songs[4], &f.birds.falls[3], &f.birds.songs[1],
    ];
    for i in 0..7 {
        let time = answer(i);
        let long = [0.40, 0.36, 0.36, 0.38, 0.44, 0.38, 0.52][i];
        let note = f.birds.songs[[0, 1, 2, 3, 4, 7, 1][i]].as_tune(TUNE[i], long, 1.0, &mut rng);
        stem.put_mono(&note, at(time).db(-20.0 + 0.5 * i as f32).pan(-0.04).plain(-1.0).sky(-18.0));
        // A new light, from another side each time.
        let (pan, late) = (PLACES[i], 0.03);
        f.spark(&mut stem, time + late, pan, -20.5 + 0.3 * i as f32, [1.5, 1.7, 1.4, 1.85, 1.6, 1.45, 1.3][i], -5.0);
        for k in 0..4 {
            let midi = [86.0, 93.0, 98.0, 105.0][k];
            let mut chip = repitch(&f.lib.hit("earshot/tick-glass.mp3").mid(), hertz(midi) / 1295.3);
            chip.truncate(samples(0.5));
            crate::dsp::fade(&mut chip, 0.0, 0.4);
            stem.put_mono(&chip, at(time + late + 0.05 + 0.05 * k as f32).db(-38.0 - 1.5 * k as f32).pan(pan + wobble(&mut rng, 0.1)).plain(0.0));
        }
        let back = voices[i].at_note(BACK[i], [0.9, 0.8, 0.9, 0.55, 0.85, 1.0, 1.05][i], 0.5, &mut rng);
        stem.put_mono(&back, at(time + BEAT / 2.0).db(-20.0 - (i % 3) as f32).pan(pan).plain(0.0).sky(-16.0));
        // Its wings, for a moment.
        let from = time + 0.12;
        let force = |t: f32| curve(&[(from, 0.75), (from + 0.35, 0.55), (from + 0.5, 0.0)], t);
        f.wings.fly(&mut stem, Flyer { size: 0.85, rate: rng.range(7.5, 9.0), db: -16.0, feathers: i }, (from, from + 0.5), |_| 1.0, force, |_| [2.2 * pan, 0.2, 1.6], at(0.0).plain(-10.0), &mut rng);
    }
    // The eighth note does not come. Only a few drops, and the echo.
    f.wings.fly(&mut stem, Flyer { size: 0.9, rate: 7.2, db: -18.0, feathers: FIRST }, (39.5, 39.95), |_| 1.0, |_| 0.55, |_| [0.0, 0.2, 1.3], at(0.0).plain(-10.0), &mut rng);
    stem
}

/// Every bird calls seven more. Each bar the wave starts in the middle and runs outwards,
/// with more voices, more lights and more weight.
pub fn tree(f: &Foley) -> Stem {
    let mut rng = Rng::new(40);
    let mut stem = Stem::between(LEVELS[0] - 0.5, BURST + 2.0);
    let flock = f.flock_of_voices(41);
    let lib = f.lib;
    let mut flames = Vec::new();
    for (name, count) in [("earshot/match-light.mp3", 14), ("game-sounds/freesound/matchstick-1.mp3", 6), ("game-sounds/freesound/matchstick-3.mp3", 6)] {
        flames.extend(crumbs(&lib.hit(name).mid(), count, (0.05, 0.16), &mut rng).into_iter().map(|x| highpassed(x, 1000.0)));
    }
    let count = [49.0, 100.0, 200.0, 350.0, 560.0];
    for (i, &start) in LEVELS.iter().enumerate() {
        let end = LEVELS.get(i + 1).copied().unwrap_or(COMPLETE);
        let before = if i == 0 { 4.0 } else { count[i - 1] / BAR };
        // Most of the new voices come at once, the rest until the next wave.
        let density = |t: f32| before * 0.8 + count[i] * (0.5 * (-(t - start) / 0.42).exp() / 0.42 + 0.5 / BAR);
        let reach = |t: f32| 0.25 + 0.75 * smooth(start, start + 0.9, t) * (0.45 + 0.14 * i as f32);
        let level = -23.5 - 1.3 * i as f32;
        scatter(&mut rng, (start, end - 0.02), density, |rng, t| {
            let far = (rng.unit() * (0.7 + 0.6 * i as f32)) as usize;
            let layer = &flock.layers[far.min(2)];
            let voice = &layer[rng.below(layer.len())];
            let pan = reach(t) * (2.0 * rng.unit() - 1.0);
            // Half of them keep to the beat, so that it dances.
            let grid = BEAT / 4.0;
            let time = if rng.unit() < 0.5 { (t / grid).round() * grid + wobble(rng, 0.008) } else { t }.max(start);
            let spot = at(time).db(level - 5.0 * far as f32 + wobble(rng, 2.5)).pan(pan).dry(-1.5 * far as f32).plain(-3.0 + 3.0 * far as f32);
            stem.put_mono(voice, spot);
            if rng.unit() < 0.55 {
                let flame = &flames[rng.below(flames.len())];
                stem.put_mono(flame, at(time - 0.03).db(level - 7.0 + wobble(rng, 3.0)).pan(pan).plain(-5.0));
            }
        });
        // The wave itself: fire that catches, and the ground under it.
        let size = i as f32 / 4.0;
        let bloom = piece(lib, "earshot/fire-whoosh.mp3", mix(1.5, 0.62, size), mix(1.0, 2.2, size)).filter(&[Biquad::highpass(70.0, 0.7)]).peak_at(0.0);
        stem.put(&bloom, at(start).db(mix(-22.0, -12.0, size)).width(1.3).plain(-8.0));
        let root = [35.0, 37.0, 38.0, 40.0, 30.0][i];
        stem.put_mono(&sub(hertz(root), 0.4, 0.008, mix(0.25, 0.7, size)), at(start).db(mix(-20.0, -9.5, size)));
        // Threads shoot out to both sides.
        let threads = [7, 12, 20, 30, 44][i];
        for _ in 0..threads {
            let late = 0.9 * rng.unit().powf(1.6);
            let speed = rng.log_range(1.7, 3.4);
            let zip = piece(lib, "earshot/swish-soft.mp3", speed, 0.22).filter(&[Biquad::highpass(1500.0, 0.7)]).peak_at(0.0);
            let side = if rng.unit() < 0.5 { -1.0 } else { 1.0 };
            let zip = panned(&zip.mid(), |t| side * (0.1 + 5.0 * t));
            stem.put(&zip, at(start + late).db(-33.0 - 1.0 * i as f32 + wobble(&mut rng, 2.5)).plain(-6.0));
        }
    }
    // It grows: slow wood, and threads under load.
    for (name, time, speed, level, pan) in [
        ("earshot/swing-creak.mp3", 41.2, 0.5, -38.0, -0.4),
        ("earshot/floor-creak.mp3", 43.4, 0.45, -36.0, 0.5),
        ("earshot/door-creak.mp3", 45.7, 0.42, -34.0, -0.2),
        ("earshot/bed-creak.mp3", 48.2, 0.38, -31.0, 0.35),
        ("earshot/door-creak.mp3", 50.6, 0.3, -28.0, 0.0),
    ] {
        let creak = piece(lib, name, speed, 1.9).filter(&[Biquad::lowpass(1500.0, 0.6), Biquad::highpass(80.0, 0.7)]).fade(0.08, 0.8).peak_at(0.0);
        stem.put(&creak, at(time).db(level).pan(pan).plain(-3.0));
    }
    // Everything stops at once.
    stem.ride(|t| smooth(COMPLETE + 0.05, COMPLETE - 0.01, t))
}

/// 117,649 birds open their wings and breathe in.
pub fn inhale(f: &Foley) -> Stem {
    let mut rng = Rng::new(53);
    let mut stem = Stem::between(COMPLETE - 0.2, BURST + 0.5);
    let end = BURST - 0.055;
    let from = COMPLETE + 0.35;
    let mut all: Vec<f32> = Vec::new();
    for name in ["game-sounds/rpg-audio/cloth1.mp3", "earshot/swipe-cloth.mp3", "game-sounds/opengameart/leaves-1.mp3", "game-sounds/opengameart/page_turn-5.mp3"] {
        all.extend(f.lib.hit(name).mid());
    }
    let rise = |t: f32| db(curve(&[(0.0, -56.0), (0.5, -42.0), (1.0, -31.0), (end - from - 0.02, -17.0)], t));
    for side in [-1.0_f32, 1.0] {
        let mut wings = highpassed(texture(&all, end - from, 0.04, &mut rng), 450.0);
        for (i, v) in wings.iter_mut().enumerate() {
            *v *= rise(i as f32 / SR);
        }
        crate::dsp::fade(&mut wings, 0.05, 0.006);
        stem.put_mono(&wings, at(from).pan(0.8 * side).plain(-16.0));
    }
    let air = f.wind("earshot/wind-open.mp3", (from, end), 0.5, &[(from, -60.0), (54.2, -34.0), (end, -16.0)], &[(from, 260.0), (54.3, 600.0), (end, 2600.0)], 0.9);
    stem.put(&air.fade(0.05, 0.006), at(from).width(1.4));
    // A real breath in the middle of it.
    let gasp = f.lib.get("game-sounds/freesound/gasp-2.mp3").trimmed().peak_at(0.0).repitch(0.72).filter(&[Biquad::highpass(500.0, 0.7), Biquad::lowpass(4200.0, 0.7)]);
    let gasp = gasp.cut(0.0, 0.9).fade(0.15, 0.1);
    stem.put(&gasp, at(end - 0.92).db(-31.0).plain(-12.0));
    stem
}

/// The voices and the wings of a stream of birds, near or far.
struct Company {
    /// Beats of wings per second.
    wings: f32,
    /// Calls per second.
    calls: f32,
    /// 0 near to 1 far.
    far: f32,
    /// Level of the wings; calls are 8 dB below.
    db: f32,
}

impl Foley<'_> {
    fn company(&self, stem: &mut Stem, span: (f32, f32), keys: &[(f32, Company)], sides: impl Fn(f32) -> (f32, f32) + Sync, seed: u64) {
        let read = |t: f32, value: fn(&Company) -> f32| {
            let points: Vec<(f32, f32)> = keys.iter().map(|(t, c)| (*t, value(c))).collect();
            curve(&points, t)
        };
        let mut wings = Stem::between(span.0 - 0.1, span.1 + 0.6);
        self.wings.flock(&mut wings, span, |t| read(t, |c| c.wings), |t| read(t, |c| c.far), &sides, at(0.0).plain(-11.0), seed);
        stem.add(&wings.ride(|t| db(read(t, |c| c.db))));
        let flock = self.flock_of_voices(seed + 1);
        let mut rng = Rng::new(seed + 2);
        scatter(&mut rng, span, |t| read(t, |c| c.calls), |rng, t| {
            let far = (read(t, |c| c.far) + rng.gauss() * 0.2).clamp(0.0, 0.99);
            let layer = &flock.layers[(far * 3.0) as usize];
            let (left, right) = sides(t);
            let level = read(t, |c| c.db) - 8.0 - 9.0 * far + wobble(rng, 3.0);
            stem.put_mono(&layer[rng.below(layer.len())], at(t).db(level).pan(mix(left, right, rng.unit())).plain(-6.0 + 5.0 * far));
        });
    }

    /// Birds that pass the listener one by one, each with its own way, size and pace.
    fn passers(&self, stem: &mut Stem, starts: &[f32], speed: (f32, f32), level: f32, rng: &mut Rng) {
        for &start in starts {
            let direction = if rng.unit() < 0.72 { 1.0 } else { -1.0 };
            let v = rng.range(speed.0, speed.1);
            let life = (17.0 / v).clamp(1.1, 2.8);
            let (near, high) = (rng.range(0.9, 3.4) * if rng.unit() < 0.3 { -1.0 } else { 1.0 }, rng.range(-0.8, 2.4));
            let lean = rng.range(-0.5, 0.5);
            let middle = start + life / 2.0;
            let path = move |t: f32| {
                let s = v * (t - middle);
                [direction * s, high + 0.15 * s, near - lean * s]
            };
            let bird = Flyer { size: rng.range(0.75, 1.3), rate: rng.range(6.6, 9.0), db: level + wobble(rng, 2.0), feathers: rng.below(4) };
            // Some of them glide past.
            let rest = if rng.unit() < 0.35 { middle + rng.range(-0.5, 0.3) } else { 99.0 };
            let force = move |t: f32| if (rest..rest + 0.35).contains(&t) { 0.0 } else { 0.92 };
            self.wings.fly(stem, bird, (start, start + life), |_| 1.0, force, path, at(0.0).plain(-14.0), rng);
            // The air it cuts.
            let mut air = texture(&self.lib.hit("earshot/wind-open.mp3").mid(), life, 0.05, rng);
            sweep(&mut air, 1, 0.8, |t| 700.0 + 900.0 * (-((t - life / 2.0) / 0.12).powi(2)).exp());
            crate::dsp::fade(&mut air, 0.1, 0.1);
            stem.fly(&air, at(start).db(level - 17.0).plain(-20.0), path);
            if rng.unit() < 0.42 {
                let list = [&self.birds.falls, &self.birds.songs, &self.birds.songs][rng.below(3)];
                let voice = list[rng.below(list.len())].at_note(FIELD[2 + rng.below(6)], rng.range(0.6, 0.9), 0.7, rng);
                stem.fly(&voice, at(middle - rng.range(0.05, 0.35)).db(level - 11.0).plain(-6.0), path);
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
    let slam = piece(lib, "earshot/explosion-huge.mp3", 0.9, 3.0).filter(&[Biquad::lowpass(1600.0, 0.6), Biquad::highpass(28.0, 0.7)]).peak_at(0.0);
    stem.put(&slam, at(BURST).db(-8.0).plain(-13.0));
    let push = piece(lib, "earshot/whoosh_big-gust.mp3", 0.8, 2.0).peak_at(0.0);
    stem.put(&push, at(BURST).db(-13.0).width(1.4).plain(-14.0));
    stem.put_mono(&sub(hertz(35.0), 0.7, 0.004, 0.5), at(BURST).db(-8.0));
    for (late, size, level) in [(0.0, 2.6, -5.0), (0.012, 1.9, -7.0), (0.13, 2.4, -8.0), (0.26, 2.2, -9.5), (0.38, 2.3, -11.0), (0.51, 2.1, -13.0)] {
        for side in [-0.6, 0.0, 0.6] {
            let mut beat = f.wings.puff(size, &mut rng);
            filter(&mut beat, &[Biquad::low_shelf(200.0, 5.0)]);
            stem.put_mono(&beat, at(BURST + late + rng.range(0.0, 0.012)).db(level).pan(side).plain(-10.0));
        }
    }
    let keys = [
        (BURST, Company { wings: 900.0, calls: 14.0, far: 0.05, db: -7.0 }),
        (55.5, Company { wings: 1900.0, calls: 40.0, far: 0.1, db: -6.5 }),
        (56.8, Company { wings: 1700.0, calls: 34.0, far: 0.32, db: -9.5 }),
        (58.4, Company { wings: 1100.0, calls: 22.0, far: 0.5, db: -13.0 }),
        (60.0, Company { wings: 600.0, calls: 12.0, far: 0.6, db: -19.0 }),
        (61.0, Company { wings: 300.0, calls: 5.0, far: 0.7, db: -27.0 }),
    ];
    // The storm rises on the left and passes overhead to the right.
    let sides = |t: f32| {
        let k = smooth(BURST, 58.0, t);
        (mix(-1.0, -0.75, k), mix(0.35, 1.0, smooth(BURST, 56.0, t)))
    };
    f.company(&mut stem, (BURST, 61.0), &keys, sides, 550);
    // The roar under it.
    let level = [(BURST, -22.0), (55.4, -13.5), (56.5, -15.0), (58.5, -21.0), (60.0, -28.0), (62.0, -60.0)];
    let roar = f.wind("asset-library/Effects/Weather/Thunder-Mid-Crack-Rumble.ogg", (BURST, 62.0), 5.5, &level, &[(BURST, 130.0), (56.0, 240.0), (60.0, 150.0)], 0.5);
    stem.put(&roar, at(BURST).width(1.3).plain(-16.0));
    let wash = f.wind("earshot/wind-gale.mp3", (BURST, 62.0), 1.2, &[(BURST, -30.0), (55.35, -18.0), (56.6, -21.0), (59.0, -28.0), (62.0, -60.0)], &[(BURST, 420.0), (55.8, 1100.0), (58.0, 700.0), (62.0, 500.0)], 0.6);
    stem.put(&wash, at(BURST).width(1.4).plain(-14.0));
    let starts: Vec<f32> = (0..40).map(|_| BURST - 0.25 + 4.6 * rng.unit().powf(1.25)).collect();
    f.passers(&mut stem, &starts, (8.0, 15.0), -3.5, &mut rng);
    stem
}

/// Wing to wing. They overtake on both sides.
pub fn stream(f: &Foley) -> Stem {
    let mut rng = Rng::new(60);
    let mut stem = Stem::between(STREAM - 1.0, LIFT + 1.0);
    let keys = [
        (STREAM - 0.5, Company { wings: 100.0, calls: 3.0, far: 0.6, db: -34.0 }),
        (STREAM, Company { wings: 380.0, calls: 7.0, far: 0.6, db: -21.0 }),
        (63.6, Company { wings: 380.0, calls: 6.0, far: 0.62, db: -22.0 }),
        (64.6, Company { wings: 420.0, calls: 9.0, far: 0.5, db: -20.0 }),
        (LIFT, Company { wings: 420.0, calls: 9.0, far: 0.5, db: -22.0 }),
    ];
    f.company(&mut stem, (STREAM - 0.5, LIFT), &keys, |t| (-1.0 + 0.3 * (t * 0.9).sin(), 1.0), 600);
    // The first bird, right in front of us.
    let force = |t: f32| if (61.55..61.95).contains(&t) || (63.0..63.3).contains(&t) { 0.0 } else { 0.74 };
    f.wings.fly(&mut stem, Flyer { size: 0.9, rate: 7.2, db: -11.0, feathers: FIRST }, (STREAM - 0.2, LIFT - 0.1), |t| 1.0 + 0.25 * smooth(TAUT, LIFT, t), force, |t| [0.35 * (t * 1.7).sin(), 0.2, 1.5], at(0.0).plain(-18.0), &mut rng);
    let starts: Vec<f32> = (0..15).map(|i| STREAM - 0.5 + 0.31 * i as f32 + wobble(&mut rng, 0.1)).collect();
    f.passers(&mut stem, &starts, (6.5, 11.0), -7.5, &mut rng);
    let level = [(STREAM - 0.5, -50.0), (STREAM + 0.3, -31.0), (62.0, -33.0), (64.0, -30.0), (LIFT, -26.0)];
    let colour = [(59.5, 600.0), (60.7, 1000.0), (61.8, 700.0), (62.9, 1150.0), (LIFT, 1500.0)];
    let wind = f.wind("earshot/wind-open.mp3", (STREAM - 0.5, LIFT), 0.4, &level, &colour, 0.7);
    stem.put(&wind, at(STREAM - 0.5).width(1.4).plain(-18.0));
    stem.ride(|t| smooth(LIFT - 0.03, LIFT - 0.09, t))
}

/// Hundreds of threads tighten, one after the other, then all.
pub fn taut(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(63);
    let mut stem = Stem::between(TAUT - 0.3, LIFT + 0.5);
    let k = |t: f32| smooth(TAUT, LIFT, t);
    let mut fibres = crumbs(&lib.hit("asset-library/Effects/Doors/Door-Creak-Short.ogg").mid(), 14, (0.02, 0.07), &mut rng);
    fibres.extend(crumbs(&lib.hit("earshot/leather-grab.mp3").mid(), 8, (0.03, 0.09), &mut rng));
    fibres.extend(crumbs(&lib.hit("earshot/swing-creak.mp3").mid(), 8, (0.03, 0.09), &mut rng));
    scatter(&mut rng, (TAUT, LIFT - 0.07), |t| 12.0 + 170.0 * k(t).powf(1.6), |rng, t| {
        let up = semitones(9.0 * (t - TAUT) / (LIFT - TAUT));
        let bit = highpassed(repitch(&fibres[rng.below(fibres.len())], rng.range(0.8, 1.6) * up), 500.0);
        stem.put_mono(&bit, at(t).db(mix(-33.0, -23.0, k(t)) + wobble(rng, 3.0)).pan((1.0 - 0.7 * k(t)) * (2.0 * rng.unit() - 1.0)).plain(-9.0));
    });
    // The threads sing: a chord of glass that is pulled upwards.
    for (midi, pan) in [(62.0, -0.5), (66.0, 0.45), (69.0, -0.2), (74.0, 0.2), (78.0, 0.7), (81.0, -0.7)] {
        let tone = glass(lib, midi + wobble(&mut rng, 0.06), 2.4, 0.1, 0.02);
        let tone = bend(&tone, |t| semitones(3.0 * (t / 1.2).powi(2)));
        let mut tone = tone[..samples(LIFT - TAUT - 0.06).min(tone.len())].to_vec();
        for (i, v) in tone.iter_mut().enumerate() {
            let t = i as f32 / SR;
            *v *= db(curve(&[(0.0, -46.0), (0.6, -36.0), (1.2, -25.0)], t)) * (1.0 + 0.25 * (TAU * (7.0 + 8.0 * t) * t).sin());
        }
        crate::dsp::fade(&mut tone, 0.05, 0.004);
        stem.put_mono(&tone, at(TAUT).pan(pan).plain(-9.0));
    }
    // And below, the stone starts to answer.
    let groan = piece(lib, "earshot/door-creak.mp3", 0.21, 1.5).filter(&[Biquad::lowpass(700.0, 0.6), Biquad::highpass(40.0, 0.7)]).peak_at(0.0);
    let groan = groan.cut(0.0, LIFT - 63.95 - 0.05).fade(0.4, 0.005);
    stem.put(&groan, at(63.95).db(-15.0).plain(-10.0));
    let rumble = bed(&lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"), LIFT - TAUT - 0.05, 9.0)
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
        (LIFT + 0.3, Company { wings: 500.0, calls: 6.0, far: 0.4, db: -22.0 }),
        (67.0, Company { wings: 600.0, calls: 10.0, far: 0.45, db: -19.0 }),
        (ALL_RISE, Company { wings: 700.0, calls: 14.0, far: 0.4, db: -18.0 }),
        (FALTER - 0.05, Company { wings: 700.0, calls: 14.0, far: 0.45, db: -19.0 }),
        (FALTER + 0.12, Company { wings: 260.0, calls: 0.0, far: 0.95, db: -29.0 }),
        (CAUGHT - 0.1, Company { wings: 260.0, calls: 0.0, far: 0.95, db: -30.0 }),
        (CAUGHT + 0.5, Company { wings: 420.0, calls: 7.0, far: 0.6, db: -24.0 }),
        (75.0, Company { wings: 420.0, calls: 9.0, far: 0.55, db: -21.0 }),
        (76.5, Company { wings: 300.0, calls: 5.0, far: 0.7, db: -27.0 }),
    ];
    f.company(&mut stem, (LIFT + 0.3, 76.5), &keys, |_| (-1.0, 1.0), 710);
    // The light: it sputters, and it is gone.
    let sputter = crumbs(&lib.hit("asset-library/Soundscape/Details/Detail-Tube-Flicker.ogg").mid(), 12, (0.01, 0.05), &mut rng);
    scatter(&mut rng, (FALTER, FALTER + 0.42), |t| 46.0 * (1.0 - (t - FALTER) / 0.5), |rng, t| {
        let bit = highpassed(repitch(&sputter[rng.below(sputter.len())], rng.range(0.9, 1.4)), 400.0);
        stem.put_mono(&bit, at(t).db(-21.0 + wobble(rng, 3.0)).pan(0.12).plain(-10.0));
    });
    let out = piece(lib, "earshot/bulb-burst.mp3", 1.6, 0.25).filter(&[Biquad::highpass(900.0, 0.7), Biquad::lowpass(7000.0, 0.7)]).peak_at(0.0);
    stem.put(&out, at(FALTER).db(-20.0).pan(0.12).plain(-6.0));
    for (late, midi) in [(0.05, 93.0), (0.19, 89.0), (0.36, 86.0)] {
        let tick = repitch(&lib.hit("earshot/tick-glass.mp3").mid(), hertz(midi) / 1295.3);
        stem.put_mono(&tick, at(FALTER + late).db(-29.0 - 12.0 * late).pan(0.12 + late * 0.2).plain(-2.0));
    }
    // It falls behind and below.
    let path = |t: f32| {
        let s = (t - FALTER).max(0.0);
        [0.25 + 0.5 * s, 0.3 - 3.2 * s * s, 1.3 + 1.6 * s]
    };
    let hold = |t: f32| CAUGHT - 0.12 - t;
    let force = |t: f32| if hold(t) > 0.0 { curve(&[(71.25, 0.8), (71.5, 0.4), (71.62, 0.85), (71.8, 0.35), (72.0, 0.75), (72.3, 0.6)], t) } else { 0.0 };
    f.wings.fly(&mut stem, Flyer { size: 0.9, rate: 8.0, db: -5.0, feathers: 2 }, (FALTER - 0.4, CAUGHT - 0.1), |t| 1.0 + 0.55 * (t * 19.0).sin(), force, path, at(0.0).plain(-10.0), &mut rng);
    let cry = f.birds.songs[4].sing(1.5, 0.6, &mut rng, |hz, place| hz * 1.1 * semitones(-7.0 * place));
    stem.fly(&cry, at(FALTER + 0.16).db(-13.0).plain(-2.0), path);
    let level = [(FALTER, -60.0), (71.6, -36.0), (72.1, -27.0), (72.38, -25.0), (72.5, -60.0)];
    let fall = f.wind("earshot/wind-open.mp3", (FALTER, CAUGHT), 2.0, &level, &[(FALTER, 1900.0), (72.4, 800.0)], 1.6);
    stem.put(&fall, at(FALTER).pan(0.15).plain(-10.0));
    // Three threads catch it.
    for (i, (late, from, midi)) in [(-0.13, -0.9, 81.0), (-0.065, 0.95, 86.0), (0.0, -0.1, 90.0)].into_iter().enumerate() {
        let silk = piece(lib, "earshot/swish-soft.mp3", 1.5 + 0.25 * i as f32, 0.3).filter(&[Biquad::highpass(800.0, 0.7)]).peak_at(0.0);
        let silk = panned(&silk.mid(), |t| mix(from, 0.15, smooth(0.0, 0.16, t)));
        stem.put(&silk, at(CAUGHT + late - 0.05).db(-19.0).plain(-8.0));
        let mut tone = glass(lib, midi, 1.6, 0.012, 0.3);
        for (k, v) in tone.iter_mut().enumerate() {
            *v *= (-(k as f32) / SR / 0.5).exp();
        }
        stem.put(&panned(&tone, |t| mix(from, 0.15, smooth(0.0, 0.25, t))), at(CAUGHT + late).db(-22.0).plain(-3.0));
    }
    let hold = piece(lib, "earshot/leather-grab.mp3", 0.9, 0.3);
    stem.put(&hold.each(|x| *x = lowpassed(std::mem::take(x), 2500.0)), at(CAUGHT).db(-21.0).pan(0.1).plain(-10.0));
    stem.put_mono(&sub(hertz(33.0), 0.15, 0.05, 0.6), at(CAUGHT).db(-15.0));
    // `we have you` - `thank you`
    for (time, voice, note, level, pan) in [
        (72.82, &f.birds.songs[1], 95.0, -20.0, -0.5),
        (73.12, &f.birds.songs[4], 98.0, -20.0, 0.6),
        (73.52, &f.birds.songs[2], 100.0, -18.0, 0.1),
        (73.8, &f.birds.falls[2], 102.0, -20.0, 0.1),
    ] {
        stem.put_mono(&voice.at_note(note, 0.9, 0.5, &mut rng), at(time).db(level).pan(pan).plain(-3.0));
    }
    for (time, pan) in [(CAUGHT + 0.05, -0.7), (CAUGHT + 0.12, 0.8), (CAUGHT + 0.3, 0.15)] {
        let force = |t: f32| curve(&[(time, 0.9), (time + 1.2, 0.72), (time + 1.9, 0.0)], t);
        f.wings.fly(&mut stem, Flyer { size: 0.95, rate: 7.4, db: -13.0, feathers: 1 + (pan > 0.5) as usize }, (time, time + 1.9), |_| 1.0, force, |_| [1.6 * pan, 0.0, 1.3], at(0.0).plain(-12.0), &mut rng);
    }
    stem
}
