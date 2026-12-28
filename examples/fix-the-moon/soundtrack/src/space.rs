//! The places the film is set in, as impulse responses: a quiet room, the flooded plain with
//! its echoes from the fallen pieces, a scoring stage for the orchestra and the open sky.

use rayon::prelude::*;

use crate::dsp::{Biquad, Complex, Fft, Rng, SR, curve, db, filter, samples};
use crate::sample::Stereo;

/// A single reflection: from a wall, or from a piece of the moon a hundred meters away.
#[derive(Debug, Clone, Copy)]
struct Echo {
    at: f32,
    db: f32,
    pan: f32,
    /// Seconds the reflection is smeared over.
    smear: f32,
    lowpass: f32,
}

#[derive(Debug, Clone)]
struct Design {
    seed: u64,
    echoes: Vec<Echo>,
    predelay: f32,
    /// Seconds until the tail is dense.
    build: f32,
    /// Seconds to fall by 60 dB, by frequency.
    decay: &'static [(f32, f32)],
    /// Loudness of the tail in dB, by frequency.
    color: &'static [(f32, f32)],
    seconds: f32,
    /// Level of the tail against the echoes.
    tail_db: f32,
}

#[derive(Debug)]
pub struct Space {
    ir: Stereo,
}

impl Space {
    /// The room of the person at the keyboard: small, soft, close.
    pub fn room() -> Self {
        let mut rng = Rng::new(11);
        let echoes = (0..14)
            .map(|i| {
                let at = 0.0018 + 0.0021 * i as f32 * rng.range(0.8, 1.25);
                Echo {
                    at,
                    db: -7.0 - 500.0 * at + rng.range(-2.0, 2.0),
                    pan: rng.range(-0.9, 0.9),
                    smear: 0.0006,
                    lowpass: rng.range(3500.0, 9000.0),
                }
            })
            .collect();
        Self::build(&Design {
            seed: 12,
            echoes,
            predelay: 0.004,
            build: 0.006,
            decay: &[
                (63.0, 0.42),
                (250.0, 0.36),
                (1000.0, 0.28),
                (4000.0, 0.2),
                (12000.0, 0.12),
            ],
            color: &[(80.0, -4.0), (200.0, 0.0), (2000.0, 0.0), (8000.0, -7.0)],
            seconds: 0.6,
            tail_db: -1.0,
        })
    }

    /// Open air over still water: hardly any tail, but the pieces of the moon answer.
    pub fn plain() -> Self {
        let echo = |at, db, pan, smear, lowpass| Echo {
            at,
            db,
            pan,
            smear,
            lowpass,
        };
        Self::build(&Design {
            seed: 21,
            echoes: vec![
                echo(0.0075, -9.0, 0.05, 0.001, 9000.0),
                echo(0.347, -8.0, -0.75, 0.022, 3600.0),
                echo(0.52, -15.0, 0.35, 0.04, 2700.0),
                echo(0.73, -11.0, 0.8, 0.03, 3000.0),
                echo(1.16, -14.0, -0.55, 0.05, 2500.0),
                echo(1.71, -18.0, 0.6, 0.07, 2000.0),
                echo(2.4, -22.0, -0.85, 0.09, 1700.0),
            ],
            predelay: 0.09,
            build: 0.35,
            decay: &[
                (63.0, 4.2),
                (250.0, 3.6),
                (1000.0, 3.0),
                (4000.0, 1.7),
                (12000.0, 0.7),
            ],
            color: &[
                (60.0, -5.0),
                (250.0, -2.0),
                (1000.0, 0.0),
                (4000.0, -3.0),
                (10000.0, -10.0),
            ],
            seconds: 5.0,
            tail_db: -5.0,
        })
    }

    /// A scoring stage: warm, wide, about two seconds.
    pub fn stage() -> Self {
        let mut rng = Rng::new(31);
        let echoes = (0..22)
            .map(|i| {
                let at = 0.011 + 0.0043 * i as f32 * rng.range(0.85, 1.18);
                Echo {
                    at,
                    db: -8.0 - 75.0 * at + rng.range(-2.5, 1.5),
                    pan: rng.range(-1.0, 1.0),
                    smear: 0.002,
                    lowpass: rng.range(3000.0, 8000.0),
                }
            })
            .collect();
        Self::build(&Design {
            seed: 32,
            echoes,
            predelay: 0.024,
            build: 0.05,
            decay: &[
                (63.0, 2.5),
                (250.0, 2.35),
                (1000.0, 2.15),
                (4000.0, 1.5),
                (12000.0, 0.8),
            ],
            color: &[
                (60.0, -5.0),
                (200.0, -2.0),
                (700.0, 0.0),
                (4000.0, -1.5),
                (10000.0, -8.0),
            ],
            seconds: 3.2,
            tail_db: 2.0,
        })
    }

    /// The sky after the light: seven seconds, slow to answer, no walls.
    pub fn sky() -> Self {
        Self::build(&Design {
            seed: 41,
            echoes: Vec::new(),
            predelay: 0.045,
            build: 0.3,
            decay: &[
                (63.0, 6.0),
                (250.0, 6.6),
                (1000.0, 7.0),
                (4000.0, 4.6),
                (12000.0, 2.0),
            ],
            color: &[
                (60.0, -8.0),
                (200.0, -4.0),
                (800.0, 0.0),
                (4000.0, -1.0),
                (10000.0, -7.0),
            ],
            seconds: 8.0,
            tail_db: 0.0,
        })
    }

    fn build(design: &Design) -> Self {
        let n = samples(design.seconds);
        let mut ir = tail(design, n);
        let energy = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let level =
            db(design.tail_db) / f32::midpoint(energy(&ir.l), energy(&ir.r)).sqrt().max(1e-9);
        ir = ir.gain(level);
        let mut rng = Rng::new(design.seed + 1);
        for echo in &design.echoes {
            let (left, right) = pan_gains(echo.pan);
            for (out, side) in [(&mut ir.l, left), (&mut ir.r, right)] {
                let mut burst = smear(&mut rng, echo.smear);
                filter(&mut burst, &[Biquad::lowpass(echo.lowpass, 0.6)]);
                let gain = side * db(echo.db) / energy(&burst).sqrt().max(1e-9);
                let start = samples(echo.at);
                for (o, v) in out.iter_mut().skip(start).zip(&burst) {
                    *o += v * gain;
                }
            }
        }
        let total = f32::midpoint(energy(&ir.l), energy(&ir.r)).sqrt().max(1e-9);
        Self {
            ir: ir.gain(1.0 / total),
        }
    }

    /// The input as it sounds in this space, without the direct sound.
    pub fn apply(&self, input: &Stereo) -> Stereo {
        let taps = self.ir.len();
        let fft = Fft::new((taps * 4).max(1 << 16));
        let step = fft.len() - taps;
        let pack = |l: &[f32], r: &[f32]| {
            let mut x: Vec<Complex> = l
                .iter()
                .zip(r)
                .map(|(&re, &im)| Complex { re, im })
                .collect();
            x.resize(fft.len(), Complex::default());
            fft.forward(&mut x);
            x
        };
        let ir = pack(&self.ir.l, &self.ir.r);
        let n = input.len();
        let blocks: Vec<(usize, Vec<Complex>)> = (0..n.div_ceil(step))
            .into_par_iter()
            .filter_map(|b| {
                let (from, to) = (b * step, ((b + 1) * step).min(n));
                let silent = |x: &[f32]| x.iter().all(|v| v.abs() < 1e-9);
                if silent(&input.l[from..to]) && silent(&input.r[from..to]) {
                    return None;
                }
                let mut x = pack(&input.l[from..to], &input.r[from..to]);
                convolve_channels(&mut x, &ir);
                fft.inverse(&mut x);
                Some((from, x))
            })
            .collect();
        let mut out = Stereo::silence(n);
        for (from, x) in blocks {
            let room = n - from;
            for ((l, r), v) in out.l[from..]
                .iter_mut()
                .zip(&mut out.r[from..])
                .zip(x.iter().take(room))
            {
                *l += v.re;
                *r += v.im;
            }
        }
        out
    }
}

/// Multiplies two spectra that each hold a left channel in the real and a right channel in
/// the imaginary part of their signals: left with left, right with right.
fn convolve_channels(x: &mut [Complex], h: &[Complex]) {
    let n = x.len();
    let split = |a: Complex, b: Complex| {
        // a = X[k], b = conj(X[n - k])
        let l = Complex {
            re: f32::midpoint(a.re, b.re),
            im: f32::midpoint(a.im, b.im),
        };
        let r = Complex {
            re: 0.5 * (a.im - b.im),
            im: 0.5 * (b.re - a.re),
        };
        (l, r)
    };
    let join = |l: Complex, r: Complex| Complex {
        re: l.re - r.im,
        im: l.im + r.re,
    };
    for k in 0..=n / 2 {
        let m = (n - k) % n;
        let (xl, xr) = split(x[k], x[m].conj());
        let (hl, hr) = split(h[k], h[m].conj());
        let (yl, yr) = (xl.mul(hl), xr.mul(hr));
        x[k] = join(yl, yr);
        x[m] = join(yl.conj(), yr.conj());
    }
}

/// Noise that decays at its own pace in every octave.
fn tail(design: &Design, n: usize) -> Stereo {
    let fft = Fft::new(n + samples(0.1));
    let mut rng = Rng::new(design.seed);
    let mut noise: Vec<Complex> = (0..fft.len())
        .map(|_| Complex {
            re: rng.gauss(),
            im: rng.gauss(),
        })
        .collect();
    fft.forward(&mut noise);
    let octaves: Vec<f32> = (0..10).map(|i| 31.25 * 2_f32.powi(i)).collect();
    let bands: Vec<Vec<Complex>> = octaves
        .par_iter()
        .enumerate()
        .map(|(b, &center)| {
            let gain = db(curve(design.color, center));
            let mut x = noise.clone();
            for (k, v) in x.iter_mut().enumerate() {
                let bin = k.min(fft.len() - k) as f32 * SR / fft.len() as f32;
                let mut d = (bin.max(1.0) / center).log2();
                if (b == 0 && d < 0.0) || (b + 1 == octaves.len() && d > 0.0) {
                    d = 0.0;
                }
                let w = if d.abs() < 1.0 {
                    (0.5 * std::f32::consts::PI * d).cos().powi(2)
                } else {
                    0.0
                };
                *v = Complex {
                    re: v.re * w * gain,
                    im: v.im * w * gain,
                };
            }
            fft.inverse(&mut x);
            let fall = -6.9078 / curve(design.decay, center);
            // The lowest octaves reach both ears alike.
            let shared = (1.0 - (center / 180.0).log2()).clamp(0.0, 1.0);
            for (i, v) in x.iter_mut().take(n).enumerate() {
                let t = i as f32 / SR - design.predelay;
                let rise = (t / design.build).clamp(0.0, 1.0);
                let e = if t < 0.0 {
                    0.0
                } else {
                    rise * (2.0 - rise) * (fall * t).exp()
                };
                let mid = f32::midpoint(v.re, v.im) * std::f32::consts::SQRT_2;
                v.re = e * (v.re + (mid - v.re) * shared);
                v.im = e * (v.im + (mid - v.im) * shared);
            }
            x.truncate(n);
            x
        })
        .collect();
    let mut out = Stereo::silence(n);
    for band in &bands {
        for ((l, r), v) in out.l.iter_mut().zip(&mut out.r).zip(band) {
            *l += v.re;
            *r += v.im;
        }
    }
    out.fade(0.0, 0.3 * design.seconds)
}

fn smear(rng: &mut Rng, seconds: f32) -> Vec<f32> {
    let n = samples(seconds * 4.0).max(8);
    let k = 1.0 / samples(seconds).max(2) as f32;
    (0..n)
        .map(|i| {
            let x = i as f32 * k;
            // A clear first arrival, then the rough surface.
            let direct = if i == 0 { 1.5 } else { 0.0 };
            direct + rng.gauss() * k.sqrt() * (-x).exp()
        })
        .collect()
}

/// Constant power gains for a position from -1 (left) to 1 (right).
pub fn pan_gains(pan: f32) -> (f32, f32) {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * std::f32::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_returns_the_impulse_response() {
        let space = Space::room();
        let mut click = Stereo::silence(1 << 17);
        click.l[70_000] = 1.0;
        let out = space.apply(&click);
        assert!(out.l[..70_000].iter().all(|v| v.abs() < 1e-5));
        assert!(out.r.iter().all(|v| v.abs() < 1e-4));
        for (i, v) in space.ir.l.iter().enumerate().step_by(97) {
            assert!((out.l[70_000 + i] - v).abs() < 1e-4);
        }
    }
}
