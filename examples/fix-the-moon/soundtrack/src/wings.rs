//! Wings. Every beat is one of the strokes of a real pigeon that was recorded close by, cut
//! out and played again at the pace, size and force of the bird, with the air that streams
//! around it. (Around 8 beats per second a listening model takes it for a bird in flight,
//! above 10 for a machine.)

use rayon::prelude::*;

use crate::dsp::{Biquad, Rng, SR, db, filter, mix, repitch, rms, samples, scale};
use crate::foley::texture;
use crate::mixer::{Spot, Stem};
use crate::sample::{Library, Stereo};

/// The strokes in the recording: the moments of their peaks in seconds.
const PIGEON: [f32; 14] = [
    0.151, 0.26, 0.347, 0.448, 0.533, 0.633, 0.717, 0.82, 0.907, 1.015, 1.105, 1.22, 1.313, 1.435,
];
/// A stroke starts this long before its peak and ends this long after it.
const SWELL: f32 = 0.026;
const FADE: f32 = 0.052;
/// The flight of a far bird, and how long one hears it.
const FAR: f32 = 2.2;
const HEARD: f32 = 1.1;

/// Feathers that never beat twice the same way.
#[derive(Debug)]
pub struct Wings {
    strokes: Vec<Vec<f32>>,
    air: Vec<f32>,
    /// Birds that come and go far away, darker and softer from layer to layer.
    far: Vec<Vec<Vec<f32>>>,
}

/// One bird in the air.
#[derive(Debug, Clone, Copy)]
pub struct Flyer {
    /// 1 is the size of a pigeon, the first bird is smaller.
    pub size: f32,
    /// Beats per second.
    pub rate: f32,
    pub db: f32,
}

/// The bird of the story: small, and always the same.
pub const FIRST: Flyer = Flyer {
    size: 0.7,
    rate: 8.0,
    db: 0.0,
};

/// How a bird moves. The pace (1 is its own) and the force (0 glides, 1 gives everything) are
/// asked at every beat, the path (right, up, front in meters) at every moment.
#[derive(Debug, Clone, Copy)]
pub struct Motion<R, F, P> {
    pub rate: R,
    pub force: F,
    pub path: P,
}

/// Birds that are too many to be told apart: how many are heard at once, how far they are
/// (0 near to 1 far) and between which sides.
#[derive(Debug, Clone, Copy)]
pub struct Crowd<N, D, S> {
    pub birds: N,
    pub distance: D,
    pub sides: S,
}

/// Takes the clap out of a stroke and leaves the feathers: everything that stands out of the
/// quieter part is pressed down by this share of its height in dB.
fn soften(x: &mut [f32], share: f32) {
    let reach = samples(0.004);
    let height: Vec<f32> = (0..x.len())
        .map(|i| rms(&x[i.saturating_sub(reach)..(i + reach).min(x.len())]))
        .collect();
    let top = height.iter().fold(1e-6_f32, |a, b| a.max(*b));
    for (v, h) in x.iter_mut().zip(&height) {
        *v *= (h / top).max(0.01).powf(-share);
    }
}

impl Wings {
    pub fn load(lib: &Library) -> Self {
        let flight = lib.mono("earshot/wings-flap.mp3");
        let strokes: Vec<Vec<f32>> = PIGEON
            .iter()
            .map(|peak| {
                let from = samples(peak - SWELL).min(flight.len());
                let mut stroke =
                    flight[from..(from + samples(SWELL + FADE)).min(flight.len())].to_vec();
                filter(&mut stroke, &[Biquad::highpass(120.0, 0.7)]);
                soften(&mut stroke, 0.4);
                crate::dsp::fade(&mut stroke, 0.018, 0.02);
                let gain = 0.19 / rms(&stroke).max(1e-6);
                scale(&mut stroke, gain);
                stroke
            })
            .collect();
        let mut air = Rng::new(99).noise(samples(6.0));
        filter(
            &mut air,
            &[Biquad::soft_high(80.0), Biquad::soft_low(900.0)],
        );
        let gain = 1.0 / rms(&air).max(1e-6);
        scale(&mut air, gain);
        let mut wings = Self {
            strokes,
            air,
            far: Vec::new(),
        };
        let feathers = texture(&wings.strokes.concat(), 5.0, 0.02, &mut Rng::new(98));
        // Treble that is left, seconds a stroke is smeared by water and stone, size.
        wings.far = [
            (8000.0, 0.008, 1.0),
            (2600.0, 0.018, 1.0),
            (1500.0, 0.03, 1.1),
            (850.0, 0.045, 1.3),
        ]
        .par_iter()
        .enumerate()
        .map(|(layer, &(treble, soft, size))| {
            let mut rng = Rng::new(200 + layer as u64);
            (0..20)
                .map(|_| wings.passing(&feathers, (treble, soft, size), &mut rng))
                .collect()
        })
        .collect();
        wings
    }

    /// A far bird comes and goes: a steady pace, but strokes without an edge.
    fn passing(
        &self,
        feathers: &[f32],
        (treble, soft, size): (f32, f32, f32),
        rng: &mut Rng,
    ) -> Vec<f32> {
        let bird = Flyer {
            size: size * rng.range(0.7, 1.4),
            rate: rng.range(6.6, 8.8),
            db: 0.0,
        };
        let mut sound = self.flight(bird, (0.0, FAR), |_| 1.0, |_| 1.0, rng);
        // The strokes shape the sound of many feathers.
        let pull = 1.0 - (-1.0 / (soft * SR)).exp();
        let mut power = [0.0_f32; 2];
        let offset = rng.below(feathers.len());
        for (i, v) in sound.iter_mut().enumerate() {
            power[0] += (*v * *v - power[0]) * pull;
            power[1] += (power[0] - power[1]) * pull;
            let x = (i as f32 / SR - 0.5 * FAR) / (0.56 * HEARD);
            *v = power[1].sqrt() * feathers[(offset + i) % feathers.len()] * (-x * x).exp();
        }
        filter(
            &mut sound,
            &[Biquad::lowpass(treble, 0.6), Biquad::soft_low(1.5 * treble)],
        );
        crate::dsp::fade(&mut sound, 0.05, 0.05);
        let gain = 0.17
            / rms(&sound[samples(0.5 * (FAR - HEARD))..samples(f32::midpoint(FAR, HEARD))])
                .max(1e-6);
        scale(&mut sound, gain);
        sound
    }

    /// One of the strokes, as a bird of this size does it.
    pub fn puff(&self, size: f32, rng: &mut Rng) -> Vec<f32> {
        let stroke = &self.strokes[rng.below(self.strokes.len())];
        let mut out = repitch(stroke, size.powf(-0.4) * rng.range(0.93, 1.07));
        filter(&mut out, &[Biquad::soft_high(700.0 / size)]);
        out
    }

    /// The sound of a bird that flies for a while.
    pub fn flight(
        &self,
        bird: Flyer,
        (from, to): (f32, f32),
        rate: impl Fn(f32) -> f32,
        force: impl Fn(f32) -> f32,
        rng: &mut Rng,
    ) -> Vec<f32> {
        let n = samples(to - from + 0.12);
        let mut out = vec![0.0; n];
        let mut t = from + 0.004;
        while t < to {
            // It keeps its pace, but no stroke is quite in time.
            let beats = (bird.rate * rate(t)).max(0.5);
            let late = 0.045 * rng.gauss().clamp(-1.6, 1.6) / beats;
            let power = force(t);
            if power > 0.01 {
                let gain = db(24.0 * (power - 1.0) + rng.gauss().clamp(-2.0, 2.0) * 0.8);
                for (o, v) in out
                    .iter_mut()
                    .skip(samples((t + late - from).max(0.0)))
                    .zip(&self.puff(bird.size, rng))
                {
                    *o += v * gain;
                }
            }
            t += 1.0 / beats;
        }
        // The air follows the average level of the strokes.
        let stroke = 0.17 * ((SWELL + FADE) * bird.size.powf(0.4) * bird.rate).sqrt();
        let offset = rng.below(self.air.len());
        let mut power = 0.0;
        for (i, o) in out.iter_mut().enumerate() {
            if i % 64 == 0 {
                power = 0.5 * stroke * db(24.0 * (force(from + i as f32 / SR).max(0.35) - 1.0));
            }
            *o += self.air[(offset + i) % self.air.len()] * power;
        }
        crate::dsp::fade(&mut out, 0.015, 0.06);
        out
    }

    /// A bird that flies along a path.
    pub fn fly<R, F, P>(
        &self,
        stem: &mut Stem,
        bird: Flyer,
        span: (f32, f32),
        motion: Motion<R, F, P>,
        spot: Spot,
        rng: &mut Rng,
    ) where
        R: Fn(f32) -> f32,
        F: Fn(f32) -> f32,
        P: Fn(f32) -> [f32; 3],
    {
        let sound = self.flight(bird, span, motion.rate, motion.force, rng);
        stem.fly(&sound, spot.starting(span.0).db(bird.db), motion.path);
    }

    /// Everybody beats at once: one stroke of this many birds, `apart` seconds from first to
    /// last, all around.
    pub fn stroke(&self, birds: usize, size: (f32, f32), apart: f32, rng: &mut Rng) -> Stereo {
        let mut out = Stereo::silence(samples(apart + 0.2));
        let gain = 1.0 / (birds as f32).sqrt();
        for _ in 0..birds {
            let beat = self.puff(rng.log_range(size.0, size.1), rng);
            let start = samples(apart * rng.unit());
            let (l, r) = crate::space::pan_gains(2.0 * rng.unit() - 1.0);
            for ((v, a), b) in beat
                .iter()
                .zip(&mut out.l[start..])
                .zip(&mut out.r[start..])
            {
                *a += v * gain * l;
                *b += v * gain * r;
            }
        }
        out
    }

    /// Many birds. Each keeps its own pace, and passes a little.
    pub fn flock<N, D, S>(
        &self,
        stem: &mut Stem,
        (from, to): (f32, f32),
        crowd: &Crowd<N, D, S>,
        spot: Spot,
        seed: u64,
    ) where
        N: Fn(f32) -> f32 + Sync,
        D: Fn(f32) -> f32 + Sync,
        S: Fn(f32) -> (f32, f32) + Sync,
    {
        // Each fifth of a second is made on its own.
        const SLICE: f32 = 0.2;
        let slices = ((to - from) / SLICE).ceil() as usize;
        let parts: Vec<(f32, Stereo)> = (0..slices)
            .into_par_iter()
            .map(|slice| {
                let mut rng = Rng::new(seed * 7919 + slice as u64);
                let start = from + slice as f32 * SLICE;
                let mut part = Stereo::silence(samples(SLICE + FAR + 0.2));
                let birds = (crowd.birds)(start);
                let (left, right) = (crowd.sides)(start);
                // Many quiet ones sound like few loud ones: keep the energy.
                let gain = 1.0 / birds.max(1.0).sqrt();
                for _ in 0..(birds * SLICE / HEARD + rng.unit()) as usize {
                    let depth = ((crowd.distance)(start) + rng.gauss() * 0.14).clamp(0.0, 0.999);
                    let layer = &self.far[(depth * self.far.len() as f32) as usize];
                    let flight = &layer[rng.below(layer.len())];
                    let begin = samples(rng.range(0.0, SLICE));
                    let level = gain * db(rng.gauss() * 3.0);
                    let place = rng.unit();
                    let drift = rng.range(-0.35, 0.35);
                    for (block, piece) in flight.chunks(256).enumerate() {
                        let k = block as f32 * 256.0 / flight.len() as f32;
                        let (l, r) = crate::space::pan_gains(mix(
                            left,
                            right,
                            (place + drift * k).clamp(0.0, 1.0),
                        ));
                        let at = begin + block * 256;
                        for ((v, a), b) in
                            piece.iter().zip(&mut part.l[at..]).zip(&mut part.r[at..])
                        {
                            *a += v * level * l;
                            *b += v * level * r;
                        }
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
