//! The small signal processing toolbox: random numbers, filters, envelopes, resampling and
//! a fast Fourier transform.

use std::f32::consts::{PI, TAU};

/// Everything runs at 48 kHz.
pub const SR: f32 = 48_000.0;

pub fn samples(seconds: f32) -> usize {
    (seconds.max(0.0) * SR).round() as usize
}

/// Decibels to a linear gain.
pub fn db(value: f32) -> f32 {
    10_f32.powf(value / 20.0)
}

pub fn to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}

/// The frequency ratio of an interval in semitones.
pub fn semitones(interval: f32) -> f32 {
    2_f32.powf(interval / 12.0)
}

/// The frequency of a MIDI note.
pub fn hertz(midi: f32) -> f32 {
    440.0 * semitones(midi - 69.0)
}

pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 before `a`, 1 after `b`, smooth in between. `a` may be greater than `b`.
pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Straight lines through `(time, value)` points, constant outside of them.
pub fn curve(points: &[(f32, f32)], t: f32) -> f32 {
    let after = points.partition_point(|p| p.0 <= t);
    match (
        after.checked_sub(1).and_then(|i| points.get(i)),
        points.get(after),
    ) {
        (Some(a), Some(b)) => mix(a.1, b.1, (t - a.0) / (b.0 - a.0).max(1e-6)),
        (Some(p), None) | (None, Some(p)) => p.1,
        (None, None) => 0.0,
    }
}

/// `xorshift64*`: the same seed gives the same film on every machine.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut rng = Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
        for _ in 0..4 {
            rng.next();
        }
        rng
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// 0 (inclusive) to 1 (exclusive).
    pub fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1_u32 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        mix(a, b, self.unit())
    }

    /// Like `range`, even on a logarithmic scale: for frequencies and rates.
    pub fn log_range(&mut self, a: f32, b: f32) -> f32 {
        a * (b / a).powf(self.unit())
    }

    /// Around 0 with a standard deviation of 1.
    pub fn gauss(&mut self) -> f32 {
        let r = (-2.0 * (1.0 - self.unit()).ln()).sqrt();
        r * (TAU * self.unit()).cos()
    }

    pub fn below(&mut self, n: usize) -> usize {
        ((self.unit() * n as f32) as usize).min(n.saturating_sub(1))
    }

    pub fn noise(&mut self, n: usize) -> Vec<f32> {
        (0..n).map(|_| self.gauss() * 0.3).collect()
    }
}

/// A second order filter (the formulas of the "Audio EQ Cookbook").
#[derive(Debug, Clone, Copy)]
pub struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    pub fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [0.0; 2],
        }
    }

    fn angle(hz: f32, q: f32) -> (f64, f64) {
        let w = std::f64::consts::TAU * f64::from(hz.clamp(5.0, SR * 0.49)) / f64::from(SR);
        (w.cos(), w.sin() / (2.0 * f64::from(q)))
    }

    pub fn lowpass(hz: f32, q: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        Self::new(
            [(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0],
            [1.0 + al, -2.0 * c, 1.0 - al],
        )
    }

    pub fn highpass(hz: f32, q: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        Self::new(
            [f64::midpoint(1.0, c), -(1.0 + c), f64::midpoint(1.0, c)],
            [1.0 + al, -2.0 * c, 1.0 - al],
        )
    }

    /// Falls by only 6 dB per octave.
    pub fn soft_low(hz: f32) -> Self {
        let k = (std::f64::consts::PI * f64::from(hz.clamp(5.0, SR * 0.49) / SR)).tan();
        Self::new([k, k, 0.0], [k + 1.0, k - 1.0, 0.0])
    }

    /// Falls by only 6 dB per octave.
    pub fn soft_high(hz: f32) -> Self {
        let k = (std::f64::consts::PI * f64::from(hz.clamp(5.0, SR * 0.49) / SR)).tan();
        Self::new([1.0, -1.0, 0.0], [k + 1.0, k - 1.0, 0.0])
    }

    /// Unity gain at the centre.
    pub fn bandpass(hz: f32, q: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        Self::new([al, 0.0, -al], [1.0 + al, -2.0 * c, 1.0 - al])
    }

    pub fn peak(hz: f32, q: f32, gain_db: f32) -> Self {
        let (c, al) = Self::angle(hz, q);
        let a = 10_f64.powf(f64::from(gain_db) / 40.0);
        Self::new(
            [1.0 + al * a, -2.0 * c, 1.0 - al * a],
            [1.0 + al / a, -2.0 * c, 1.0 - al / a],
        )
    }

    pub fn low_shelf(hz: f32, gain_db: f32) -> Self {
        Self::shelf(hz, gain_db, 1.0)
    }

    pub fn high_shelf(hz: f32, gain_db: f32) -> Self {
        Self::shelf(hz, gain_db, -1.0)
    }

    fn shelf(hz: f32, gain_db: f32, s: f64) -> Self {
        let (c, al) = Self::angle(hz, 0.707);
        let a = 10_f64.powf(f64::from(gain_db) / 40.0);
        let k = 2.0 * a.sqrt() * al;
        Self::new(
            [
                a * ((a + 1.0) - s * (a - 1.0) * c + k),
                s * 2.0 * a * ((a - 1.0) - s * (a + 1.0) * c),
                a * ((a + 1.0) - s * (a - 1.0) * c - k),
            ],
            [
                (a + 1.0) + s * (a - 1.0) * c + k,
                s * -2.0 * ((a - 1.0) + s * (a + 1.0) * c),
                (a + 1.0) + s * (a - 1.0) * c - k,
            ],
        )
    }

    pub fn run(&mut self, x: f32) -> f32 {
        let x = f64::from(x);
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y as f32
    }
}

/// Runs the filters one after the other over the signal.
pub fn filter(x: &mut [f32], filters: &[Biquad]) {
    let mut chain = filters.to_vec();
    for v in x {
        *v = chain.iter_mut().fold(*v, |v, f| f.run(v));
    }
}

/// A filter whose cutoff may move with every sample (state variable, trapezoidal).
#[derive(Debug, Clone, Copy, Default)]
pub struct Sweep {
    s1: f32,
    s2: f32,
}

impl Sweep {
    /// Returns the low, band and high pass of the input.
    pub fn run(&mut self, x: f32, hz: f32, q: f32) -> [f32; 3] {
        let g = (PI * hz.clamp(10.0, SR * 0.45) / SR).tan();
        let k = 1.0 / q;
        let a1 = 1.0 / (1.0 + g * (g + k));
        let v3 = x - self.s2;
        let band = a1 * self.s1 + g * a1 * v3;
        let low = self.s2 + g * band;
        self.s1 = 2.0 * band - self.s1;
        self.s2 = 2.0 * low - self.s2;
        [low, band * k, x - k * band - low]
    }
}

/// Reads between the samples (cubic Hermite). 0 outside of the signal.
pub fn read(x: &[f32], position: f64) -> f32 {
    if position < 0.0 {
        return 0.0;
    }
    let i = position as usize;
    let t = (position - i as f64) as f32;
    let at = |k: usize| x.get(k).copied().unwrap_or(0.0);
    let (a, b, c, d) = (
        if i > 0 { at(i - 1) } else { 0.0 },
        at(i),
        at(i + 1),
        at(i + 2),
    );
    let c1 = 0.5 * (c - a);
    let c2 = a - 2.5 * b + 2.0 * c - 0.5 * d;
    let c3 = 0.5 * (d - a) + 1.5 * (b - c);
    ((c3 * t + c2) * t + c1) * t + b
}

/// Plays the signal `ratio` times as fast. Above 1 the part that would alias is removed.
pub fn repitch(x: &[f32], ratio: f32) -> Vec<f32> {
    if (ratio - 1.0).abs() < 1e-5 {
        return x.to_vec();
    }
    let mut source = x.to_vec();
    if ratio > 1.02 {
        let edge = SR * 0.47 / ratio;
        filter(
            &mut source,
            &[Biquad::lowpass(edge, 0.54), Biquad::lowpass(edge, 1.31)],
        );
    }
    let n = (x.len() as f32 / ratio) as usize;
    (0..n)
        .map(|i| read(&source, i as f64 * f64::from(ratio)))
        .collect()
}

/// Half a cosine up over `rise` seconds and half a cosine down over the last `fall` seconds.
pub fn fade(x: &mut [f32], rise: f32, fall: f32) {
    let n = x.len();
    let up = samples(rise).min(n);
    for (i, v) in x.iter_mut().take(up).enumerate() {
        *v *= 0.5 - 0.5 * (PI * i as f32 / up as f32).cos();
    }
    let down = samples(fall).min(n);
    for (i, v) in x.iter_mut().rev().take(down).enumerate() {
        *v *= 0.5 - 0.5 * (PI * i as f32 / down as f32).cos();
    }
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| v.abs().max(m))
}

pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Mean level of short windows, one value per `hop` samples.
pub fn envelope(x: &[f32], hop: usize) -> Vec<f32> {
    x.chunks(hop.max(1)).map(rms).collect()
}

pub fn scale(x: &mut [f32], gain: f32) {
    for v in x {
        *v *= gain;
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Complex {
    pub re: f32,
    pub im: f32,
}

impl Complex {
    pub fn mul(self, o: Self) -> Self {
        Self {
            re: self.re * o.re - self.im * o.im,
            im: self.re * o.im + self.im * o.re,
        }
    }

    pub fn conj(self) -> Self {
        Self {
            re: self.re,
            im: -self.im,
        }
    }

    pub fn abs(self) -> f32 {
        self.re.hypot(self.im)
    }
}

impl std::ops::Add for Complex {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self {
            re: self.re + o.re,
            im: self.im + o.im,
        }
    }
}

impl std::ops::Sub for Complex {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self {
            re: self.re - o.re,
            im: self.im - o.im,
        }
    }
}

/// A Fourier transform of a power of two length, with its table of twiddle factors.
#[derive(Debug)]
pub struct Fft {
    twiddles: Vec<Complex>,
    len: usize,
}

impl Fft {
    /// Rounds the length up to a power of two.
    pub fn new(at_least: usize) -> Self {
        let len = at_least.next_power_of_two().max(2);
        let twiddles = (0..len / 2)
            .map(|k| {
                let angle = -std::f64::consts::TAU * k as f64 / len as f64;
                Complex {
                    re: angle.cos() as f32,
                    im: angle.sin() as f32,
                }
            })
            .collect();
        Self { twiddles, len }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn forward(&self, x: &mut [Complex]) {
        let n = self.len;
        let bits = n.trailing_zeros();
        for i in 0..n {
            let j = i.reverse_bits() >> (usize::BITS - bits);
            if i < j {
                x.swap(i, j);
            }
        }
        let mut half = 1;
        while half < n {
            let stride = n / (2 * half);
            for block in x.chunks_exact_mut(2 * half) {
                let (a, b) = block.split_at_mut(half);
                for (k, (a, b)) in a.iter_mut().zip(b).enumerate() {
                    let t = b.mul(self.twiddles[k * stride]);
                    (*a, *b) = (*a + t, *a - t);
                }
            }
            half *= 2;
        }
    }

    pub fn inverse(&self, x: &mut [Complex]) {
        for v in x.iter_mut() {
            *v = v.conj();
        }
        self.forward(x);
        let k = 1.0 / self.len as f32;
        for v in x {
            *v = Complex {
                re: v.re * k,
                im: -v.im * k,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_inverse_transform_restores_the_signal() {
        let fft = Fft::new(1 << 12);
        let mut rng = Rng::new(3);
        let x: Vec<Complex> = (0..fft.len())
            .map(|_| Complex {
                re: rng.gauss(),
                im: rng.gauss(),
            })
            .collect();
        let mut y = x.clone();
        fft.forward(&mut y);
        fft.inverse(&mut y);
        assert!(x.iter().zip(&y).all(|(a, b)| (*a - *b).abs() < 1e-4));
    }

    #[test]
    fn a_curve_stays_constant_outside_of_its_points() {
        let c = [(1.0, 2.0), (3.0, 6.0)];
        assert_eq!(
            [0.0, 1.0, 2.0, 3.0, 9.0].map(|t| curve(&c, t)),
            [2.0, 2.0, 4.0, 6.0, 6.0]
        );
    }

    #[test]
    fn a_shelf_and_a_peak_reach_their_gain() {
        let gain_at = |filter: Biquad, hz: f32| {
            let mut f = filter;
            let y: Vec<f32> = (0..48_000)
                .map(|i| f.run((TAU * hz * i as f32 / SR).sin()))
                .collect();
            to_db(rms(&y[24_000..]) * std::f32::consts::SQRT_2)
        };
        assert!((gain_at(Biquad::low_shelf(500.0, 6.0), 40.0) - 6.0).abs() < 0.2);
        assert!((gain_at(Biquad::high_shelf(500.0, -6.0), 9000.0) + 6.0).abs() < 0.2);
        assert!((gain_at(Biquad::peak(1000.0, 1.0, 4.0), 1000.0) - 4.0).abs() < 0.2);
    }
}
