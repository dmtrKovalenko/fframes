//! Gold in the cracks, the moon that comes on, and birds that become stars.

use std::f32::consts::TAU;

use super::Foley;
use crate::clock::{GOLD, HOME, IGNITION, STARS};
use crate::dsp::{Biquad, Rng, SR, curve, db, hertz, mix, repitch, samples, semitones, smooth};
use crate::foley::{bed, bend, crumbs, glass, highpassed, panned, piece, scatter, sub, sweep};
use crate::mixer::{Stem, at, wobble};

/// Gold races through the cracks and around the listener, faster and higher.
pub fn gold(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(90);
    let mut stem = Stem::between(GOLD - 0.3, IGNITION + 1.5);
    let end = IGNITION - 0.05;
    let k = |t: f32| ((t - GOLD) / (end - GOLD)).clamp(0.0, 1.0);
    // Two runners go around the moon in opposite directions, a third one follows.
    let angle = |runner: usize, t: f32| {
        let turns = 3.4 * k(t).powf(1.55);
        match runner {
            0 => TAU * turns,
            1 => -TAU * turns * 0.92,
            _ => TAU * (turns * 0.8 + 0.5),
        }
    };
    let mut bits: Vec<Vec<f32>> = Vec::new();
    for (name, count) in [
        ("earshot/ice-crack.mp3", 14),
        ("earshot/fire-camp.mp3", 10),
        ("game-sounds/opengameart/ice-2.mp3", 8),
        ("asset-library/Soundscape/Details/Detail-Fire-Crackles.ogg", 8),
    ] {
        bits.extend(crumbs(&highpassed(lib.hit(name).mid(), 700.0), count, (0.008, 0.045), &mut rng));
    }
    let glints: Vec<Vec<f32>> = (0..5).map(|i| lib.hit(&format!("game-sounds/impact-sounds/impactGlass_light_00{i}.mp3")).mid()).collect();
    for runner in 0..3 {
        let density = |t: f32| [1.0, 0.8, 0.6][runner] * mix(16.0, 130.0, k(t).powf(1.3));
        scatter(&mut rng, (GOLD + 0.12 * runner as f32, end), density, |rng, t| {
            let a = angle(runner, t) + wobble(rng, 0.14);
            // Behind the listener everything is darker and a little softer.
            let behind = (-a.cos()).max(0.0);
            let mut bit = repitch(&bits[rng.below(bits.len())], rng.log_range(0.9, 1.9) * mix(0.9, 1.35, k(t)));
            crate::dsp::filter(&mut bit, &[Biquad::high_shelf(3000.0, -9.0 * behind)]);
            let level = mix(-25.0, -20.0, k(t)) - 3.0 * behind + wobble(rng, 3.5);
            stem.put_mono(&bit, at(t).db(level).pan(0.95 * a.sin()).sky(-8.0));
            if rng.unit() < 0.22 {
                let mut glint = highpassed(repitch(&glints[rng.below(5)], rng.log_range(2.0, 4.2)), 2000.0);
                glint.truncate(samples(0.18));
                crate::dsp::fade(&mut glint, 0.0, 0.14);
                stem.put_mono(&glint, at(t).db(level - 10.0).pan(0.95 * a.sin()).sky(-4.0));
            }
        });
    }
    // The metal sings: three tones that climb to the D from three sides.
    for (i, (from, to, level)) in [(69.0, 86.0, -27.0), (74.0, 93.0, -29.0), (62.0, 81.0, -28.0)].into_iter().enumerate() {
        let rise = to - from;
        let tone = glass(lib, from, 6.5, 0.3, 0.05);
        let tone = bend(&tone, |t| semitones(rise * k(GOLD + t).powf(1.8)));
        let mut tone = tone[..samples(end - GOLD).min(tone.len())].to_vec();
        for (n, v) in tone.iter_mut().enumerate() {
            let t = n as f32 / SR;
            *v *= db(curve(&[(0.0, -16.0), (0.9, -7.0), (1.8, 2.0)], t)) * (0.8 + 0.2 * (TAU * (6.0 + 5.0 * t) * t).sin());
        }
        crate::dsp::fade(&mut tone, 0.2, 0.004);
        let sound = panned(&tone, |t| 0.85 * angle(i, GOLD + t).sin());
        stem.put(&sound, at(GOLD).db(level).sky(-4.0));
    }
    // Something under the floor wakes up.
    let rumble = bed(&lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"), 1.6, 9.0)
        .filter(&[Biquad::lowpass(110.0, 0.7)])
        .shape(|t| db(curve(&[(0.0, -50.0), (1.58, -17.0)], t)))
        .fade(0.1, 0.006);
    stem.put(&rumble, at(end - 1.6));
    let air = f.wind("earshot/wind-open.mp3", (GOLD, end), 2.0, &[(GOLD, -60.0), (91.6, -38.0), (end, -19.0)], &[(GOLD, 900.0), (end, 5200.0)], 0.9);
    stem.put(&air.fade(0.1, 0.006), at(GOLD).width(1.5).sky(-12.0));
    stem
}

/// The moon comes on. The light is a sound: a floor, a stroke, a bloom, and a wave that runs
/// over the plain and is gone.
pub fn ignition(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(92);
    let mut stem = Stem::between(IGNITION - 0.3, 101.0);
    stem.put_mono(&sub(hertz(26.0), 0.9, 0.004, 1.9), at(IGNITION).db(-2.5));
    stem.put_mono(&sub(hertz(38.0), 0.5, 0.003, 0.7), at(IGNITION).db(-6.5));
    let blast = piece(lib, "earshot/explosion-huge.mp3", 0.72, 4.5).filter(&[Biquad::lowpass(3800.0, 0.6)]).peak_at(0.0);
    stem.put(&blast, at(IGNITION).db(-5.0).plain(-13.0));
    let drum = piece(lib, "earshot/bass_drum-orchestral.mp3", 0.85, 3.0);
    stem.put(&drum, at(IGNITION).db(-5.0).plain(-14.0));
    let boom = lib.get("sonic-pi/misc_cineboom.flac").peak_at(0.0).lead(0.83);
    stem.put(&boom.fade(0.3, 2.0), at(IGNITION).db(-11.0));
    let strike = lib.get("asset-library/Effects/Weather/Thunder-Close-Strike.ogg").cut(0.66, 2.4).trimmed().peak_at(0.0).fade(0.0, 1.0);
    stem.put(&strike, at(IGNITION).db(-9.0).plain(-12.0));
    // The bloom: a chord of glass over four octaves, opened at once.
    for (i, midi) in [62.0, 69.0, 74.0, 78.0, 81.0, 86.0, 90.0, 93.0, 98.0, 102.0].into_iter().enumerate() {
        for side in [-1.0_f32, 1.0] {
            let mut tone = glass(lib, midi + 0.05 * side, 5.0, 0.012, 1.5);
            let pace = rng.range(5.0, 8.5);
            for (n, v) in tone.iter_mut().enumerate() {
                let t = n as f32 / SR;
                *v *= (-t / (2.1 - 0.12 * i as f32)).exp() * (0.8 + 0.2 * (TAU * pace * t).sin());
            }
            stem.put_mono(&tone, at(IGNITION + 0.004 * i as f32).db(-20.0 - 0.8 * i as f32).pan(side * (0.25 + 0.075 * i as f32)).sky(-5.0));
        }
    }
    // Light has no weight: air above everything.
    let air = bed(&lib.get("earshot/waves-sand.mp3"), 3.4, 1.0)
        .each(|x| sweep(x, 2, 0.7, |t| curve(&[(0.0, 2200.0), (0.4, 4200.0), (3.4, 9000.0)], t)))
        .shape(|t| db(curve(&[(0.0, -26.0), (0.05, -15.0), (0.6, -20.0), (3.4, -50.0)], t)))
        .fade(0.003, 0.6);
    stem.put(&air, at(IGNITION).width(1.6).sky(-12.0));
    // The wave starts here, passes, and goes on to the horizon.
    let wave = bed(&lib.get("earshot/wind-gale.mp3"), 5.2, 0.8)
        .each(|x| sweep(x, 0, 0.8, |t| curve(&[(0.0, 9000.0), (0.35, 7000.0), (1.0, 2600.0), (2.2, 800.0), (5.2, 160.0)], t)))
        .shape(|t| db(curve(&[(0.0, -24.0), (0.12, -13.0), (0.45, -10.0), (1.2, -15.0), (2.6, -23.0), (5.2, -48.0)], t)))
        .fade(0.003, 1.0);
    stem.put(&wave, at(IGNITION).width(1.7).plain(-12.0));
    let surf = bed(&lib.get("earshot/waves-rocks.mp3"), 4.0, 1.0)
        .each(|x| sweep(x, 0, 0.7, |t| curve(&[(0.0, 1200.0), (0.8, 6000.0), (4.0, 500.0)], t)))
        .shape(|t| db(curve(&[(0.0, -40.0), (0.7, -19.0), (1.4, -21.0), (4.0, -48.0)], t)))
        .fade(0.05, 0.8);
    stem.put(&surf, at(IGNITION + 0.15).width(1.6).plain(-9.0));
    // The horizon answers.
    let far = lib.get("asset-library/Effects/Weather/Thunder-Mid-Crack-Rumble.ogg").cut(5.2, 11.0).peak_at(0.0).filter(&[Biquad::lowpass(380.0, 0.6)]).fade(0.5, 2.8);
    stem.put(&far, at(IGNITION + 1.3).db(-12.0).width(1.4).plain(-10.0));
    // A hundred thousand birds see it.
    let voices = [&f.birds.falls, &f.birds.songs, &f.birds.small];
    scatter(&mut rng, (93.3, 97.5), |t| curve(&[(93.3, 6.0), (94.0, 26.0), (96.0, 22.0), (97.5, 5.0)], t), |rng, t| {
        let list = voices[rng.below(3)];
        let note = [93.0, 98.0, 102.0, 105.0, 100.0, 107.0][rng.below(6)];
        let mut call = list[rng.below(list.len())].at_note(note, rng.range(0.55, 0.95), 0.5, rng);
        crate::dsp::filter(&mut call, &[Biquad::lowpass(5500.0, 0.6)]);
        stem.put_mono(&call, at(t).db(-27.0 + wobble(rng, 3.0)).pan(2.0 * rng.unit() - 1.0).sky(-3.0));
    });
    let mut wings = Stem::between(IGNITION, 101.0);
    f.wings.flock(&mut wings, (93.4, 100.2), |t| curve(&[(93.4, 200.0), (95.0, 520.0), (97.0, 420.0), (100.2, 60.0)], t), |t| mix(0.55, 0.95, smooth(95.0, 99.0, t)), |_| (-1.0, 1.0), at(0.0).db(-23.0).sky(-8.0), 930);
    stem.add(&wings.ride(|t| smooth(93.4, 94.4, t) * db(-14.0 * smooth(96.5, 100.2, t))));
    stem
}

/// One after the other a bird calls, and the call becomes a bell, and the bell a star.
pub fn stars(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(96);
    let mut stem = Stem::between(STARS - 0.3, HOME + 8.0);
    let tick = lib.hit("earshot/tick-glass.mp3").mid();
    let mut last = 0;
    let voices = [&f.birds.falls, &f.birds.songs, &f.birds.songs];
    scatter(&mut rng, (STARS, HOME + 1.4), |t| curve(&[(96.25, 5.0), (97.5, 7.5), (99.0, 5.0), (101.0, 2.4), (103.0, 1.1), (105.0, 0.55), (106.4, 0.4)], t), |rng, t| {
        // Late stars are higher, softer and farther away.
        let k = smooth(STARS, 104.0, t);
        let scale = [86.0_f32, 90.0, 93.0, 98.0, 102.0, 105.0, 110.0];
        last = (last + 1 + rng.below(scale.len() - 1)) % scale.len();
        let note = scale[last];
        let pan = 0.95 * (2.0 * rng.unit() - 1.0);
        let level = mix(-21.0, -30.0, k) + wobble(rng, 2.0);
        if rng.unit() < mix(0.75, 0.3, k) {
            let list = voices[rng.below(3)];
            let call = list[rng.below(list.len())].at_note(note.min(105.0), mix(0.8, 0.5, k), 0.4, rng);
            stem.put_mono(&call, at(t - 0.13).db(level - 4.0).pan(pan).sky(-3.0));
        }
        let mut bell = repitch(&tick, hertz(note) / 1295.3);
        crate::dsp::fade(&mut bell, 0.0, 0.25);
        stem.put_mono(&bell, at(t).db(level - 5.0).pan(pan).sky(0.0));
        let mut tone = glass(lib, note, 2.6, 0.01, 0.8);
        for (n, v) in tone.iter_mut().enumerate() {
            let s = n as f32 / SR;
            *v *= (-s / 0.8).exp() * (0.75 + 0.25 * (TAU * 5.1 * s + note).cos());
        }
        stem.put_mono(&tone, at(t).db(level - 9.0).pan(pan).sky(0.0));
    });
    // The night after it: soft air over water that is still again.
    let level = [(96.0, -60.0), (99.0, -47.0), (103.0, -47.0), (105.5, -52.0), (107.0, -80.0)];
    let night = f.wind("earshot/wind-open.mp3", (96.0, 107.0), 0.5, &level, &[(96.0, 700.0), (100.0, 480.0), (104.0, 620.0), (107.0, 400.0)], 0.7);
    stem.put(&night, at(96.0).width(1.4).sky(-14.0));
    stem
}
