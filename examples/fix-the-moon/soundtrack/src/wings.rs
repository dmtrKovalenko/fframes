//! Wings. A beat is a soft puff of real feathers, cloth, leaves and paper: it swells and
//! falls within 35 ms, with a trace of the way up between two of them, and the air never
//! stops. (A listening model chose these proportions: it takes the result for a pigeon in
//! flight, and anything harder for hooves or gunfire.)

use rayon::prelude::*;

use crate::dsp::{Biquad, Rng, SR, db, filter, mix, rms, samples, scale};
use crate::foley::texture;
use crate::mixer::{Spot, Stem};
use crate::sample::{Library, Stereo};

/// Feathers that never beat twice the same way.
#[derive(Debug)]
pub struct Wings {
    feathers: Vec<Vec<f32>>,
    air: Vec<f32>,
    /// Finished beats of far birds, darker and darker.
    far: Vec<Vec<Vec<f32>>>,
}

/// One bird in the air.
#[derive(Debug, Clone, Copy)]
pub struct Flyer {
    /// 1 is the size of a pigeon, the first bird is smaller.
    pub size: f32,
    /// Beats per second. From 10 on it is no longer heard as a bird.
    pub rate: f32,
    pub db: f32,
    /// What the feathers are made of. The first bird always has the same.
    pub feathers: usize,
}

/// The feathers of the first bird.
pub const FIRST: usize = 1;

impl Wings {
    pub fn load(lib: &Library) -> Self {
        // Dry leaves and paper sound like feathers. Cloth does not.
        let sources = [
            &["game-sounds/opengameart/leaves-1.mp3", "game-sounds/opengameart/leaves-2.mp3"][..],
            &["game-sounds/opengameart/leaves-3.mp3", "game-sounds/opengameart/leaves-5.mp3"],
            &["game-sounds/opengameart/paper-1.mp3", "game-sounds/opengameart/paper-2.mp3"],
            &["earshot/page-turn.mp3", "game-sounds/rpg-audio/bookFlip1.mp3"],
        ];
        let feathers: Vec<Vec<f32>> = sources
            .par_iter()
            .enumerate()
            .map(|(i, files)| {
                let mut all: Vec<f32> = Vec::new();
                for file in *files {
                    all.extend(lib.hit(file).mid());
                }
                let mut out = texture(&all, 5.0, 0.03, &mut Rng::new(100 + i as u64));
                // No single crackle may stick out.
                for v in &mut out {
                    *v /= 1.0 + 0.3 * v.abs();
                }
                out
            })
            .collect();
        let mut air = Rng::new(99).noise(samples(6.0));
        filter(&mut air, &[Biquad::soft_high(80.0), Biquad::soft_low(900.0)]);
        let gain = 1.0 / rms(&air).max(1e-6);
        scale(&mut air, gain);
        let mut wings = Self { feathers, air, far: Vec::new() };
        wings.far = [(5000.0, 1.0), (2400.0, 1.15), (1200.0, 1.4), (560.0, 1.8)]
            .par_iter()
            .enumerate()
            .map(|(layer, &(cutoff, size))| {
                let mut rng = Rng::new(200 + layer as u64);
                (0..64)
                    .map(|_| {
                        let mut beat = wings.puff(size * rng.range(0.7, 1.35), &mut rng);
                        filter(&mut beat, &[Biquad::lowpass(cutoff, 0.6)]);
                        beat
                    })
                    .collect()
            })
            .collect();
        wings
    }

    /// Adds one stroke to a buffer, not yet filtered.
    fn stroke(&self, out: &mut [f32], start: usize, size: f32, gain: f32, kind: usize, rng: &mut Rng) {
        let body = size.powf(0.4);
        let (rise, fall) = (0.0165 * body * rng.range(0.96, 1.05), 0.0175 * body * rng.range(0.96, 1.05));
        let n = samples(rise + fall);
        let feathers = &self.feathers[kind % self.feathers.len()];
        let from = rng.below(feathers.len() - n);
        for (k, (o, x)) in out.iter_mut().skip(start).zip(&feathers[from..from + n]).enumerate() {
            let t = k as f32 / SR;
            let place = if t < rise { t / rise } else { 1.0 - (t - rise) / fall };
            *o += x * gain * (0.5 - 0.5 * (std::f32::consts::PI * place.clamp(0.0, 1.0)).cos()).powi(3);
        }
    }

    /// The puff of a single stroke, about 1 at its loudest.
    pub fn puff(&self, size: f32, rng: &mut Rng) -> Vec<f32> {
        let mut out = vec![0.0; samples(0.055 * size.powf(0.4))];
        let kind = rng.below(self.feathers.len());
        self.stroke(&mut out, 0, size, 0.6, kind, rng);
        filter(&mut out, &colour(size));
        crate::dsp::fade(&mut out, 0.0, 0.01);
        out
    }

    /// The sound of a bird that flies for a while. `rate` and `force` (0 glides, 1 gives
    /// everything) are asked at every beat.
    pub fn flight(&self, bird: Flyer, (from, to): (f32, f32), rate: impl Fn(f32) -> f32, force: impl Fn(f32) -> f32, rng: &mut Rng) -> Vec<f32> {
        let n = samples(to - from + 0.12);
        let kind = bird.feathers % self.feathers.len();
        let mut out = vec![0.0; n];
        let mut t = from + 0.004;
        while t < to {
            let beats = (bird.rate * rate(t)).max(0.5);
            let power = force(t);
            if power > 0.01 {
                let gain = db(24.0 * (power - 1.0) + rng.gauss().clamp(-2.0, 2.0) * 0.4);
                let start = samples(t - from);
                self.stroke(&mut out, start, bird.size, gain, kind, rng);
                self.stroke(&mut out, start + samples(0.5 / beats), bird.size * 0.7, gain * 0.14, kind, rng);
            }
            t += (1.0 + 0.05 * rng.gauss().clamp(-2.0, 2.0)) / beats;
        }
        filter(&mut out, &colour(bird.size));
        // Feathers rub against each other, and the air streams around them.
        let rub = &self.feathers[kind];
        let (a, b) = (rng.below(rub.len()), rng.below(self.air.len()));
        let mut soft: Vec<f32> = (0..n).map(|i| rub[(a + i) % rub.len()]).collect();
        filter(&mut soft, &colour(bird.size));
        // Both follow the average level of the strokes.
        let stroke = (0.0077 * bird.size.sqrt() * bird.rate).sqrt();
        let (rub_gain, air_gain) = (0.22 * stroke, 0.38 * stroke * rms(&soft));
        let mut power = 0.0;
        for (i, o) in out.iter_mut().enumerate() {
            if i % 64 == 0 {
                power = db(24.0 * (force(from + i as f32 / SR).max(0.35) - 1.0));
            }
            *o += (soft[i] * rub_gain + self.air[(b + i) % self.air.len()] * air_gain) * power;
        }
        crate::dsp::fade(&mut out, 0.03, 0.06);
        out
    }

    /// A bird that flies along a path.
    pub fn fly(
        &self,
        stem: &mut Stem,
        bird: Flyer,
        span: (f32, f32),
        rate: impl Fn(f32) -> f32,
        force: impl Fn(f32) -> f32,
        path: impl Fn(f32) -> [f32; 3],
        spot: Spot,
        rng: &mut Rng,
    ) {
        let sound = self.flight(bird, span, rate, force, rng);
        stem.fly(&sound, spot.starting(span.0).db(bird.db), path);
    }

    /// Many birds that are too far to be told apart: beats per second, distance (0 near to 1
    /// far) and level at every moment, spread between two sides.
    pub fn flock(
        &self,
        stem: &mut Stem,
        (from, to): (f32, f32),
        density: impl Fn(f32) -> f32 + Sync,
        distance: impl Fn(f32) -> f32 + Sync,
        sides: impl Fn(f32) -> (f32, f32) + Sync,
        spot: Spot,
        seed: u64,
    ) {
        // Each tenth of a second is made on its own.
        let slices = ((to - from) * 10.0).ceil() as usize;
        let parts: Vec<(f32, Stereo)> = (0..slices)
            .into_par_iter()
            .map(|slice| {
                let mut rng = Rng::new(seed * 7919 + slice as u64);
                let start = from + slice as f32 * 0.1;
                let mut part = Stereo::silence(samples(0.25));
                let count = density(start) * 0.1;
                let (left, right) = sides(start);
                // Many quiet ones sound like few loud ones: keep the energy.
                let gain = 1.0 / count.max(1.0).sqrt();
                for _ in 0..count as usize {
                    let depth = (distance(start) + rng.gauss() * 0.16).clamp(0.0, 0.999);
                    let layer = &self.far[(depth * self.far.len() as f32) as usize];
                    let beat = &layer[rng.below(layer.len())];
                    let at = samples(rng.range(0.0, 0.1));
                    let level = gain * db(rng.gauss() * 4.0);
                    let (l, r) = crate::space::pan_gains(mix(left, right, rng.unit()));
                    for ((v, a), b) in beat.iter().zip(&mut part.l[at..]).zip(&mut part.r[at..]) {
                        *a += v * level * l;
                        *b += v * level * r;
                    }
                }
                (start, part)
            })
            .collect();
        for (start, part) in &parts {
            stem.put(part, spot.starting(*start));
        }
    }
}

/// Small wings sound higher than large ones.
fn colour(size: f32) -> [Biquad; 2] {
    [Biquad::soft_high(1000.0 / size.sqrt()), Biquad::soft_low(3500.0 / size.sqrt())]
}
