//! Plays the score of the film into `media/seven.flac`. Every sound is synthesized here.
//! The clock comes from `score.rs`, and the noise of the wings from the simulation.
//!
//! `cargo run --release -p murmuration --bin murmuration-soundtrack`

use std::{
    f32::consts::{PI, TAU},
    path::Path,
    process::Command,
};

use murmuration::{
    flock::Flock,
    math::{hash, lerp, ramp, spread, track, wave_noise},
    score::{
        BAR, BEAT, CASCADE, FIRST_SONG, LANDINGS, POUR, SECONDS, STRIKES, TAKEOFF, THREADS, TUNE,
        WIRE_MIDI, landing,
    },
};

const RATE: f32 = 48_000.0;

fn hertz(midi: f32) -> f32 {
    440.0 * 2f32.powf((midi - 69.0) / 12.0)
}

/// A stereo buffer.
#[derive(Clone)]
struct Track([Vec<f32>; 2]);

impl Track {
    fn new() -> Self {
        let n = (SECONDS * RATE) as usize;
        Self([vec![0.0; n], vec![0.0; n]])
    }

    /// Adds a mono sound. `pan` is -1 left, 1 right.
    fn add(&mut self, start: f32, sound: &[f32], gain: f32, pan: f32) {
        let angle = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
        let offset = (start * RATE).max(0.0) as usize;
        for (side, g) in self.0.iter_mut().zip([angle.cos(), angle.sin()]) {
            for (out, x) in side.iter_mut().skip(offset).zip(sound) {
                *out += x * g * gain;
            }
        }
    }

    fn mix(&mut self, other: &Self, gain: f32) {
        for (a, b) in self.0.iter_mut().zip(&other.0) {
            for (a, b) in a.iter_mut().zip(b) {
                *a += b * gain;
            }
        }
    }

    fn shape(&mut self, f: impl Fn(f32) -> f32) {
        for side in &mut self.0 {
            for (i, x) in side.iter_mut().enumerate() {
                *x *= f(i as f32 / RATE);
            }
        }
    }
}

/// A state variable filter, stable while its frequency moves.
#[derive(Default, Clone, Copy)]
struct Filter {
    a: f32,
    b: f32,
}

impl Filter {
    /// Returns (low, band, high).
    fn run(&mut self, x: f32, freq: f32, q: f32) -> (f32, f32, f32) {
        let g = (PI * freq.clamp(15.0, 20_000.0) / RATE).tan();
        let k = 1.0 / q;
        let high = (x - (g + k) * self.a - self.b) / (1.0 + g * (g + k));
        let band = g * high + self.a;
        self.a = g * high + band;
        let low = g * band + self.b;
        self.b = g * band + low;
        (low, band, high)
    }
}

struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}

fn samples(seconds: f32) -> usize {
    (seconds * RATE) as usize
}

/// A plucked string (Karplus-Strong) with a soft finger. `bright` from 0 to 1.
fn pluck(midi: f32, seconds: f32, bright: f32, seed: u32) -> Vec<f32> {
    let freq = hertz(midi);
    let period = RATE / freq;
    let size = period as usize + 2;
    let mut noise = Noise(seed.wrapping_mul(2_654_435_761) | 1);
    let mut finger = Filter::default();
    let mut line: Vec<f32> = (0..size)
        .map(|_| finger.run(noise.next(), freq * (2.0 + 7.0 * bright), 0.6).0)
        .collect();
    // The finger sits at a seventh of the string.
    let comb = (period / 7.0) as usize;
    let copy = line.clone();
    for (i, x) in line.iter_mut().enumerate() {
        *x -= copy[(i + size - comb) % size];
    }
    let mean = line.iter().sum::<f32>() / size as f32;
    for x in &mut line {
        *x -= mean;
    }
    let loss = 0.001f32.powf(period / RATE / (seconds * 1.25));
    let damp = 0.22 + 0.24 * (1.0 - bright);
    let (mut at, mut last) = (0usize, 0.0);
    let delay = period - damp;
    let mut out = Vec::with_capacity(samples(seconds));
    for n in 0..samples(seconds) {
        let read = (at as f32 - delay).rem_euclid(size as f32);
        let i = read as usize;
        let x = lerp(line[i % size], line[(i + 1) % size], read.fract());
        let y = (x * (1.0 - damp) + last * damp) * loss;
        last = x;
        line[at] = y;
        at = (at + 1) % size;
        let edge = ramp(seconds, seconds * 0.7, n as f32 / RATE);
        out.push(y * edge * (n as f32 / 60.0).min(1.0));
    }
    let peak = out.iter().fold(1e-6f32, |m, x| m.max(x.abs()));
    for x in &mut out {
        *x /= peak;
    }
    out
}

/// A small glass bell.
fn bell(midi: f32, seconds: f32) -> Vec<f32> {
    let f = hertz(midi);
    (0..samples(seconds))
        .map(|n| {
            let t = n as f32 / RATE;
            let partial = |ratio: f32, gain: f32, decay: f32| {
                (t * f * ratio * TAU).sin() * gain * (-t * decay).exp()
            };
            let body = partial(1.0, 0.7, 1.6)
                + partial(2.003, 0.22, 2.6)
                + partial(3.01, 0.10, 4.5)
                + partial(5.43, 0.05, 9.0);
            body * (t / 0.004).min(1.0) * ramp(seconds, seconds * 0.6, t)
        })
        .collect()
}

/// Bowed strings: a section of slightly different saws behind a slow filter.
fn strings(out: &mut Track, start: f32, seconds: f32, midi: f32, gain: f32, tone: f32, pan: f32) {
    let release = 1.9;
    let n = samples(seconds + release);
    for player in 0..5u32 {
        let seed = (start * 10.0) as u32 * 31 + midi as u32 * 7 + player;
        let mut phase = hash(seed);
        let mut filter = Filter::default();
        let mut second = Filter::default();
        let detune = 2f32.powf(spread(seed + 1) * 0.085 / 12.0);
        let speed = 4.6 + 1.1 * hash(seed + 2);
        let attack = (0.9 + 0.5 * hash(seed + 3)).min(seconds * 0.5);
        let mut sound = Vec::with_capacity(n);
        for i in 0..n {
            let t = i as f32 / RATE;
            let vibrato = 1.0 + 0.0028 * ramp(0.4, 1.6, t) * (t * speed * TAU).sin();
            let dt = hertz(midi) * detune * vibrato / RATE;
            phase = (phase + dt).fract();
            let mut saw = 2.0 * phase - 1.0;
            // Rounds the corner of the saw, so that high notes do not alias (polyBLEP).
            if phase < dt {
                let x = phase / dt;
                saw -= x + x - x * x - 1.0;
            } else if phase > 1.0 - dt {
                let x = (phase - 1.0) / dt;
                saw -= x * x + x + x + 1.0;
            }
            let level = ramp(0.0, attack, t) * ramp(seconds + release, seconds, t);
            let cutoff = (hertz(midi) * 1.6 + 420.0) * tone * (0.6 + 0.55 * level);
            let x = filter.run(saw, cutoff, 0.6).0;
            sound.push(second.run(x, cutoff * 1.7, 0.6).0 * level);
        }
        out.add(start, &sound, gain * 0.32, pan + 0.55 * spread(seed + 5));
    }
}

/// One low sine with a little warmth.
fn bass(out: &mut Track, start: f32, seconds: f32, midi: f32, gain: f32) {
    let f = hertz(midi);
    let sound: Vec<f32> = (0..samples(seconds + 0.8))
        .map(|i| {
            let t = i as f32 / RATE;
            let level = ramp(0.0, 0.18, t) * ramp(seconds + 0.8, seconds - 0.2, t);
            let x = (t * f * TAU).sin()
                + 0.28 * (t * f * 2.0 * TAU).sin()
                + 0.10 * (t * f * 3.0 * TAU).sin();
            (x * 1.1).tanh() * level
        })
        .collect();
    out.add(start, &sound, gain, 0.0);
}

/// A large soft drum.
fn drum(size: f32, seconds: f32) -> Vec<f32> {
    let mut noise = Noise(77);
    let mut skin = Filter::default();
    let mut phase = 0.0f32;
    (0..samples(seconds))
        .map(|i| {
            let t = i as f32 / RATE;
            phase += (size * (1.0 + 1.3 * (-t * 32.0).exp())) / RATE;
            let tone = (phase * TAU).sin() * (-t * 4.2 / seconds).exp();
            let stick = skin.run(noise.next(), 420.0, 0.8).0 * (-t * 38.0).exp();
            (tone + stick * 0.8) * (t / 0.003).min(1.0) * ramp(seconds, seconds * 0.6, t)
        })
        .collect()
}

/// A starling whistles one note: a scoop from below, a trill, and a fall.
fn whistle(midi: f32, seconds: f32, seed: u32) -> Vec<f32> {
    let f = hertz(midi);
    let mut phase = 0.0f32;
    let mut noise = Noise(seed | 1);
    let mut breath = Filter::default();
    (0..samples(seconds + 0.12))
        .map(|i| {
            let t = i as f32 / RATE;
            let scoop = -2.6 * (-t * 34.0).exp();
            let trill = 0.16 * ramp(0.10, 0.34, t) * (t * TAU * (6.4 + hash(seed))).sin();
            let fall = -1.6 * ramp(seconds * 0.86, seconds + 0.12, t);
            let now = f * 2f32.powf((scoop + trill + fall) / 12.0);
            phase = (phase + now / RATE).fract();
            let level = ramp(0.0, 0.035, t) * ramp(seconds + 0.11, seconds * 0.45, t);
            let air = breath.run(noise.next(), now * 1.0, 9.0).1;
            let tone = (phase * TAU).sin()
                + 0.09 * (phase * 2.0 * TAU).sin()
                + 0.03 * (phase * 3.0 * TAU).sin();
            (tone + air * 0.05) * level
        })
        .collect()
}

/// Wings of one bird: short puffs of air.
fn flutter(seconds: f32, beats: f32, seed: u32) -> Vec<f32> {
    let mut noise = Noise(seed | 1);
    let mut air = Filter::default();
    (0..samples(seconds))
        .map(|i| {
            let t = i as f32 / RATE;
            let beat = (t * beats * PI).sin().abs().powi(3);
            let x = air.run(noise.next(), 500.0 + 900.0 * beat, 0.8).1;
            x * beat * ramp(0.0, 0.03, t) * ramp(seconds, seconds * 0.3, t)
        })
        .collect()
}

/// A room: eight delay lines that feed each other (a Householder network).
fn reverb(input: &Track, seconds: f32, damp: f32) -> Track {
    const LINES: [usize; 8] = [1823, 2251, 2687, 3109, 3677, 4243, 4801, 5503];
    let mut out = Track::new();
    let mut lines: Vec<Vec<f32>> = LINES.iter().map(|n| vec![0.0; n * 2]).collect();
    let mut stores = [0.0f32; 8];
    let mut spreaders: Vec<(Vec<f32>, usize)> = [331, 487, 743, 1109]
        .iter()
        .flat_map(|n| [(vec![0.0; *n], 0), (vec![0.0; n + 41], 0)])
        .collect();
    let gains = LINES.map(|n| 0.001f32.powf((n * 2) as f32 / RATE / seconds));
    // `at` runs over the samples; every line wraps it at its own length.
    for at in 0..input.0[0].len() {
        let mut sides = [input.0[0][at], input.0[1][at]];
        for (k, (line, head)) in spreaders.iter_mut().enumerate() {
            let x = &mut sides[k % 2];
            let held = line[*head];
            let y = *x + held * 0.62;
            line[*head] = y;
            *x = held - y * 0.62;
            *head = (*head + 1) % line.len();
        }
        let mut heard = [0.0f32; 8];
        for (k, line) in lines.iter().enumerate() {
            let x = line[at % line.len()] * gains[k];
            stores[k] = x * (1.0 - damp) + stores[k] * damp;
            heard[k] = stores[k];
        }
        let sum = heard.iter().sum::<f32>() * 0.25;
        for (k, line) in lines.iter_mut().enumerate() {
            let n = line.len();
            line[at % n] = heard[k] - sum + sides[k % 2] * 0.35;
        }
        out.0[0][at] = heard[0] - heard[2] + heard[4] - heard[6];
        out.0[1][at] = heard[1] - heard[3] + heard[5] - heard[7];
    }
    out
}

/// The harmony: when it starts, the bass, and the notes above it.
const HARMONY: [(f32, f32, [f32; 5]); 20] = [
    (0.0, 40.0, [52.0, 59.0, 59.0, 66.0, 71.0]), // E, wide and empty
    (5.0, 40.0, [55.0, 59.0, 62.0, 66.0, 71.0]), // Em9
    (10.0, 36.0, [55.0, 59.0, 62.0, 64.0, 71.0]), // Cmaj9
    (15.0, 43.0, [55.0, 59.0, 62.0, 66.0, 71.0]), // Gmaj7
    (20.0, 40.0, [55.0, 59.0, 62.0, 66.0, 74.0]), // Em9
    (25.0, 36.0, [55.0, 60.0, 62.0, 67.0, 76.0]), // C add9
    (27.5, 38.0, [54.0, 57.0, 62.0, 69.0, 76.0]), // D add9
    (30.0, 40.0, [55.0, 59.0, 66.0, 71.0, 79.0]), // Em9, the whole flock
    (35.0, 36.0, [55.0, 59.0, 64.0, 71.0, 76.0]), // Cmaj7
    (40.0, 43.0, [55.0, 62.0, 66.0, 71.0, 74.0]), // Gmaj7
    (45.0, 38.0, [54.0, 62.0, 64.0, 69.0, 78.0]), // D add9
    (50.0, 33.0, [52.0, 55.0, 59.0, 60.0, 64.0]), // Am9, close together
    (55.0, 41.0, [53.0, 57.0, 59.0, 64.0, 65.0]), // F with a sharp fourth
    (60.0, 36.0, [55.0, 60.0, 64.0, 67.0, 74.0]), // C add9
    (62.5, 38.0, [54.0, 57.0, 62.0, 66.0, 74.0]), // D
    (65.0, 33.0, [55.0, 60.0, 64.0, 71.0, 76.0]), // Am9
    (70.0, 36.0, [55.0, 59.0, 64.0, 66.0, 71.0]), // Cmaj7, sharp fourth
    (75.0, 36.0, [55.0, 59.0, 62.0, 64.0, 71.0]), // Cmaj9 under the tune
    (LANDINGS + 6.0 * BEAT, 38.0, [57.0, 62.0, 62.0, 67.0, 69.0]), // D sus4: it waits
    (LANDINGS + 9.0 * BEAT, 40.0, [55.0, 59.0, 62.0, 66.0, 71.0]), // Em9: it is home
];

fn chord(t: f32) -> (f32, [f32; 5]) {
    let i = HARMONY.partition_point(|h| h.0 <= t + 0.01).max(1) - 1;
    (HARMONY[i].1, HARMONY[i].2)
}

fn tune(k: usize) -> f32 {
    WIRE_MIDI[TUNE[k]]
}

const UP: [usize; 14] = [0, 2, 1, 3, 0, 2, 1, 4, 0, 2, 3, 4, 3, 2];

const ANSWER: [f32; 7] = [79.0, 78.0, 74.0, 71.0, 74.0, 76.0, 74.0];

fn main() {
    let flock = Flock::new();
    // `near` is almost dry, `hall` goes mostly into the reverb.
    let mut near = Track::new();
    let mut hall = Track::new();
    let mut pads = Track::new();

    // ------------------------------------------------------------------ The air
    let mut wind = [Filter::default(); 2];
    let mut wash = [[Filter::default(); 2]; 2];
    let mut noise = [Noise(1234), Noise(98765)];
    let steps: Vec<(f32, f32, f32)> = (0..(SECONDS * 20.0) as usize + 2)
        .map(|k| flock.activity(k as f32 / 20.0))
        .collect();
    let mut air = Track::new();
    for i in 0..air.0[0].len() {
        let t = i as f32 / RATE;
        let k = (t * 20.0) as usize;
        let f = (t * 20.0).fract();
        let birds = lerp(steps[k].0, steps[k + 1].0, f);
        let alarm = lerp(steps[k].1, steps[k + 1].1, f);
        // Close while the camera is inside the flock, then far, then close again.
        let close = ramp(20.2, 22.6, t) * ramp(27.5, 24.0, t);
        for side in 0..2 {
            let x = noise[side].next();
            let gust = 0.5 + 0.5 * wave_noise(t * 0.31 + side as f32 * 0.4, 3);
            let still = track(
                &[
                    (0.0, 1.0),
                    (12.0, 0.8),
                    (30.0, 0.35),
                    (62.0, 0.4),
                    (76.0, 0.8),
                    (91.0, 0.9),
                ],
                t,
            );
            let blow =
                wind[side].run(x, 180.0 + 420.0 * gust, 0.9).0 * (0.020 + 0.034 * gust) * still;
            // Thousands of wings: noise with the shimmer of many beats.
            let shimmer = 0.72 + 0.28 * wave_noise(t * 23.0 + side as f32 * 9.0, 8);
            let [a, b] = &mut wash[side];
            let tone = 750.0 + 900.0 * alarm.min(1.0) * 2.0 + 700.0 * close;
            let wings = a.run(x, tone, 0.7).1;
            let wings = b.run(wings, 5200.0, 0.7).0 * shimmer;
            let level =
                0.030 * birds * ramp(20.0, 27.0, t) + 0.10 * alarm.sqrt() * birds + 0.085 * close;
            air.0[side][i] = blow + wings * level;
        }
    }

    // ------------------------------------------------------------------ Harmony
    for (k, &(at, low, notes)) in HARMONY.iter().enumerate() {
        let end = HARMONY.get(k + 1).map_or(SECONDS - 1.5, |h| h.0);
        let long = end - at;
        // How much of the orchestra plays.
        let full = track(
            &[
                (0.0, 0.25),
                (5.0, 0.42),
                (15.0, 0.42),
                (20.0, 0.6),
                (30.0, 1.0),
                (45.0, 1.1),
                (50.0, 0.55),
                (55.0, 0.8),
                (60.0, 0.95),
                (65.0, 0.6),
                (75.0, 0.36),
                (80.0, 0.42),
                (81.4, 0.66),
                (91.0, 0.6),
            ],
            at,
        );
        let tone = 0.75 + 0.75 * full;
        for (v, &midi) in notes.iter().enumerate() {
            if at < 4.0 && v > 1 {
                continue;
            }
            strings(
                &mut pads,
                at,
                long,
                midi,
                0.052 * full,
                tone,
                spread(v as u32 * 3) * 0.5,
            );
        }
        strings(&mut pads, at, long, low + 12.0, 0.06 * full, tone, 0.15);
        bass(&mut near, at, long, low, 0.10 * full.min(0.95));
    }

    // ------------------------------------------------------------------ The harp
    // Fourteen notes to a bar. The pattern climbs in twos and threes: 2 + 2 + 3 beats.
    let mut n = 0u32;
    while (n as f32) * BEAT / 2.0 < SECONDS - 8.0 {
        let at = n as f32 * BEAT / 2.0;
        let step = n as usize % 14;
        n += 1;
        let level = track(
            &[
                (4.9, 0.0),
                (5.0, 0.62),
                (14.9, 0.62),
                (15.0, 0.28),
                (20.0, 0.75),
                (30.0, 1.0),
                (49.9, 1.0),
                (50.1, 0.0),
                (59.9, 0.0),
                (60.0, 0.85),
                (65.0, 0.8),
                (72.0, 0.35),
                (74.9, 0.25),
                (75.0, 0.0),
            ],
            at,
        );
        if level < 0.02 || (at < 20.0 && n.is_multiple_of(2) && hash(n) > 0.45) {
            continue;
        }
        let (_, notes) = chord(at);
        let octave = if at < 20.0 || step.is_multiple_of(3) {
            0.0
        } else {
            12.0
        };
        let sound = pluck(notes[UP[step]] + octave, 2.6, 0.25 + 0.25 * level, n);
        let accent = if [0, 4, 8].contains(&step) {
            1.25
        } else {
            0.8 + 0.2 * hash(n + 7)
        };
        let late = 0.008 * hash(n + 3);
        let pan = 0.6 * (step as f32 / 6.5 - 1.0);
        near.add(at + late, &sound, 0.052 * level * accent, pan);
        hall.add(at + late, &sound, 0.050 * level * accent, pan);
    }

    // ------------------------------------------------------------------ The tune
    let mut sing = |at: f32, midi: f32, gain: f32, pan: f32, seed: u32| {
        let string = pluck(midi, 4.2, 0.62, seed);
        near.add(at, &string, 0.15 * gain, pan);
        hall.add(at, &string, 0.13 * gain, pan);
        hall.add(at, &bell(midi + 12.0, 3.6), 0.050 * gain, pan);
    };
    // Seven threads, seven notes.
    for k in 0..7 {
        sing(
            THREADS + k as f32 * BEAT,
            tune(k),
            1.0,
            [-0.3, 0.2, 0.4, -0.5, 0.25, -0.1, 0.0][k],
            k as u32 + 50,
        );
    }
    // The threads run on through the flock: the same tune as a round for seven voices.
    for voice in 0..7u32 {
        let start = CASCADE + BEAT * (0.5 + 0.5 * voice as f32);
        let octave = [12.0, 0.0, 12.0, 24.0, 0.0, 12.0, 24.0][voice as usize];
        for k in 0..7 {
            let at = start + k as f32 * BEAT * 0.5;
            let gain = 0.46
                * ramp(CASCADE + 10.0, CASCADE + 5.0, at)
                * if octave > 20.0 { 0.45 } else { 1.0 };
            sing(
                at,
                tune(k) + octave,
                gain,
                spread(voice * 9 + 2) * 0.8,
                voice * 11 + k as u32,
            );
        }
    }
    // The whole flock: tune, answer, tune, answer. Then once more after the falcon.
    for (bar, answers, gain) in [
        (6.0, false, 0.85),
        (7.0, true, 0.7),
        (8.0, false, 0.95),
        (9.0, true, 0.85),
        (12.0, false, 0.75),
        (13.0, true, 0.45),
    ] {
        for (k, answer) in ANSWER.into_iter().enumerate() {
            let midi = if answers { answer } else { tune(k) + 12.0 };
            let at = bar * BAR + k as f32 * BEAT;
            sing(
                at,
                midi,
                gain * 0.62,
                0.25 * spread(k as u32),
                k as u32 + 200,
            );
            let long = if k == 6 { BEAT * 0.9 } else { BEAT * 0.98 };
            strings(&mut pads, at - 0.06, long, midi, 0.075 * gain, 1.25, -0.2);
        }
    }

    // ------------------------------------------------------------------ Drums
    let (deep, high, great) = (drum(46.0, 0.9), drum(88.0, 0.4), drum(36.0, 2.6));
    for bar in 6..10u32 {
        for (beat, gain) in [(0.0, 1.0), (2.0, 0.62), (4.0, 0.8), (6.5, 0.4)] {
            let at = bar as f32 * BAR + beat * BEAT;
            let grow = 0.7 + 0.1 * (bar - 6) as f32;
            near.add(at, &deep, 0.17 * gain * grow, 0.0);
            hall.add(at, &deep, 0.05 * gain * grow, 0.0);
        }
        for beat in [1.0, 3.0, 5.0, 6.0] {
            hall.add(bar as f32 * BAR + beat * BEAT, &high, 0.035, 0.25);
        }
    }
    // The falcon: a heart that beats faster, two strikes, and the air it cuts.
    let mut at = 10.0 * BAR;
    while at < STRIKES[0] - 0.2 {
        let near_it = ramp(10.0 * BAR, STRIKES[0], at);
        for (late, gain) in [(0.0, 1.0), (0.19, 0.55)] {
            near.add(at + late, &deep, 0.15 * gain * (0.4 + 0.8 * near_it), 0.0);
        }
        at += lerp(BEAT * 1.5, BEAT * 0.5, near_it);
    }
    for (k, &strike) in STRIKES.iter().enumerate() {
        let gain = [1.0, 0.7][k];
        near.add(strike, &great, 0.27 * gain, 0.0);
        hall.add(strike, &great, 0.20 * gain, 0.0);
        let mut source = Noise(555 + k as u32);
        let mut cut = Filter::default();
        let dive: Vec<f32> = (0..samples(2.6))
            .map(|i| {
                let t = i as f32 / RATE - 1.5;
                let close = (-(t / if t < 0.0 { 0.55 } else { 0.28 }).powi(2)).exp();
                let pitch = lerp(2600.0, 500.0, ramp(-0.5, 0.5, t));
                cut.run(source.next(), pitch, 2.2).1 * close
            })
            .collect();
        let from = [-0.8, 0.8][k];
        near.add(strike - 1.5, &dive[..samples(1.5)], 0.17 * gain, from * 0.5);
        near.add(strike, &dive[samples(1.5)..], 0.17 * gain, from * 0.2);
        hall.add(strike - 1.5, &dive, 0.12 * gain, -from);
    }
    // Strings that shake while it hunts.
    for (midi, gain) in [(64.0, 1.0), (65.0, 0.8), (71.0, 0.6)] {
        let mut shaken = Track::new();
        strings(&mut shaken, 52.0, 7.6, midi, 0.075 * gain, 1.5, 0.0);
        shaken.shape(|t| ramp(52.0, 55.0, t) * (0.55 + 0.45 * (t * TAU * 8.4).sin()));
        pads.mix(&shaken, 1.0);
    }

    // ------------------------------------------------------------------ Into the reeds
    // Birds that land are drops of the harp, lower and lower.
    let mut waiting = 0.0;
    let mut drop = 0u32;
    for k in 0..(12.0 * 24.0) as u32 {
        let t = POUR + k as f32 / 24.0;
        let (_, _, landing_now) = flock.activity(t);
        waiting += landing_now * 3.4;
        while waiting > 0.12 && t < LANDINGS - 0.4 {
            waiting -= 0.12;
            drop += 1;
            let (_, notes) = chord(t);
            let down = ramp(POUR, LANDINGS, t);
            let octave =
                12.0 * lerp(2.4, 0.4, (down + 0.35 * spread(drop)).clamp(0.0, 1.0)).round();
            let sound = pluck(
                notes[(hash(drop * 3) * 5.0) as usize % 5] + octave,
                1.4,
                0.35,
                drop + 900,
            );
            let at = t + hash(drop * 5) * 0.12;
            let gain = 0.030 * (0.5 + 0.5 * hash(drop * 7)) * ramp(LANDINGS, LANDINGS - 4.0, t);
            hall.add(at, &sound, gain, 0.8 * spread(drop * 11));
            near.add(at, &sound, gain * 0.5, 0.8 * spread(drop * 11));
        }
    }

    // ------------------------------------------------------------------ The birds
    for (k, &at) in FIRST_SONG.iter().enumerate() {
        let song = whistle(tune(6) + 12.0, 0.7, k as u32 + 3);
        near.add(at, &song, 0.075, 0.5);
        hall.add(at, &song, 0.060, 0.5);
    }
    near.add(TAKEOFF - 0.12, &flutter(1.5, 11.0, 5), 0.34, 0.45);
    for k in 0..7 {
        let at = landing(k);
        let pan = -0.6 + 0.2 * k as f32;
        let last = k == 6;
        near.add(
            at - 0.62,
            &flutter(0.85, 10.0 + hash(k as u32), k as u32 * 5 + 9),
            0.15,
            pan,
        );
        let song = whistle(tune(k) + 12.0, if last { 1.8 } else { 0.62 }, k as u32 + 30);
        near.add(at + 0.05, &song, 0.052, pan);
        hall.add(at + 0.05, &song, 0.055, pan);
        let string = pluck(tune(k), if last { 7.0 } else { 4.5 }, 0.5, k as u32 + 300);
        near.add(at, &string, 0.16, pan * 0.6);
        hall.add(at, &string, 0.14, pan * 0.6);
        hall.add(at, &bell(tune(k) + 12.0, 4.0), 0.030, pan * 0.6);
    }
    // One last chord under the last line: C, with the E of the first bird on top.
    for (k, midi) in [36.0, 43.0, 52.0, 59.0, 62.0, 67.0, 76.0]
        .into_iter()
        .enumerate()
    {
        let at = 17.0 * BAR + 0.055 * k as f32;
        let sound = pluck(midi, 6.0, 0.35, k as u32 + 700);
        near.add(at, &sound, 0.075, spread(k as u32) * 0.5);
        hall.add(at, &sound, 0.085, spread(k as u32) * 0.5);
    }

    // ------------------------------------------------------------------ Mix
    let mut send = hall.clone();
    send.mix(&near, 0.10);
    send.mix(&pads, 0.55);
    let room = reverb(&send, 3.6, 0.32);
    let mut master = air;
    master.mix(&near, 1.0);
    master.mix(&hall, 0.35);
    master.mix(&pads, 0.85);
    master.mix(&room, 0.62);
    master.shape(|t| 3.1 * ramp(SECONDS, SECONDS - 3.0, t));
    let mut low = [Filter::default(); 2];
    for (side, low) in master.0.iter_mut().zip(&mut low) {
        for x in side.iter_mut() {
            // No rumble below the bass, and soft peaks.
            let y = low.run(*x, 28.0, 0.7).2;
            *x = if y.abs() > 0.6 {
                y.signum() * (0.6 + 0.32 * ((y.abs() - 0.6) / 0.32).tanh())
            } else {
                y
            };
        }
    }

    write(
        &master,
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/media/seven.flac")),
    );
}

fn write(track: &Track, path: &Path) {
    let raw = std::env::temp_dir().join("murmuration-score.f32");
    let bytes: Vec<u8> = track.0[0]
        .iter()
        .zip(&track.0[1])
        .flat_map(|(l, r)| [l.to_le_bytes(), r.to_le_bytes()])
        .flatten()
        .collect();
    std::fs::write(&raw, bytes).expect("temporary file");
    let status = Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i",
        ])
        .arg(&raw)
        .args(["-sample_fmt", "s16", "-compression_level", "12"])
        .arg(path)
        .status()
        .expect("ffmpeg packs the score");
    assert!(status.success(), "ffmpeg failed");
    let _ = std::fs::remove_file(raw);
}
