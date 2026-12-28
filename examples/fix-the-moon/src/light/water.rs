//! A flooded plain: small waves with the speeds of real water, and rings where something
//! touches it.

use std::{
    f32::consts::{PI, TAU},
    sync::LazyLock,
};

use crate::math::{V3, bell, hash, lerp};

const N: usize = 256;

type C = [f32; 2];

#[inline]
fn cmul(a: C, b: C) -> C {
    [a[0] * b[0] - a[1] * b[1], a[0] * b[1] + a[1] * b[0]]
}

/// An inverse Fourier transform in place, without the division.
fn fft(data: &mut [C]) {
    let n = data.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            data.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let (s, c) = (TAU / size as f32).sin_cos();
        for block in data.chunks_exact_mut(size) {
            let (low, high) = block.split_at_mut(size / 2);
            let mut w = [1.0, 0.0];
            for (a, b) in low.iter_mut().zip(high) {
                let t = cmul(*b, w);
                *b = [a[0] - t[0], a[1] - t[1]];
                *a = [a[0] + t[0], a[1] + t[1]];
                w = cmul(w, [c, s]);
            }
        }
        size *= 2;
    }
}

/// The waves of one square of water that repeats.
pub struct Sea {
    /// Meters.
    size: f32,
    /// The start of every wave, scaled so that the slope has the deviation 1.
    waves: Vec<C>,
}

impl Sea {
    fn new(size: f32, longest: f32, seed: u32) -> Self {
        let mut waves = vec![[0.0; 2]; N * N];
        let mut slope2 = 0.0;
        for (i, wave) in waves.iter_mut().enumerate() {
            let (kx, kz) = wave_vector(i, size);
            let k = kx.hypot(kz);
            if k < TAU / size * 0.5 || k > PI * N as f32 / size * 0.8 {
                continue;
            }
            let wind = (kx * 0.83 + kz * 0.56) / k;
            // Phillips: mostly along the wind, few waves longer than `longest`.
            let limit = TAU / longest;
            let power = (-(limit / k).powi(2)).exp() / k.powi(4)
                * (0.35 + 0.65 * wind * wind)
                * if wind < 0.0 { 0.35 } else { 1.0 };
            let a = power.sqrt();
            *wave = [
                a * bell(i as u32 ^ seed),
                a * bell(i as u32 ^ seed.wrapping_mul(31) ^ 0x7777),
            ];
            slope2 += k * k * (wave[0] * wave[0] + wave[1] * wave[1]) * 2.0;
        }
        let scale = 1.0 / slope2.sqrt().max(1e-12);
        waves.iter_mut().flatten().for_each(|v| *v *= scale);
        Self { size, waves }
    }

    /// The slopes along x and z at a time, and coarser and coarser averages of them.
    fn at(&self, t: f32) -> Tile {
        let mut grid: Vec<C> = Vec::with_capacity(N * N);
        for (i, wave) in self.waves.iter().enumerate() {
            let (kx, kz) = wave_vector(i, self.size);
            let k = kx.hypot(kz);
            // Gravity for the long waves, surface tension for the short ones.
            let speed = (9.81 * k + 7.4e-5 * k * k * k).sqrt();
            let turn = |a: f32| [a.cos(), a.sin()];
            let ahead = cmul(*wave, turn(speed * t));
            let j = mirrored(i);
            let other = self.waves[j];
            let back = cmul([other[0], -other[1]], turn(-speed * t));
            let h = [ahead[0] + back[0], ahead[1] + back[1]];
            // i k h for both slopes, packed as the real and the imaginary part.
            let sx = [-kx * h[1], kx * h[0]];
            let sz = [-kz * h[1], kz * h[0]];
            grid.push([sx[0] - sz[1], sx[1] + sz[0]]);
        }
        for row in grid.as_chunks_mut::<N>().0 {
            fft(row);
        }
        let mut column = vec![[0.0; 2]; N];
        for x in 0..N {
            for (y, c) in column.iter_mut().enumerate() {
                *c = grid[y * N + x];
            }
            fft(&mut column);
            for (y, c) in column.iter().enumerate() {
                grid[y * N + x] = *c;
            }
        }
        Tile::new(self.size, grid)
    }
}

/// The wave numbers of a cell of the spectrum.
fn wave_vector(i: usize, size: f32) -> (f32, f32) {
    let wrap = |v: usize| {
        if v < N / 2 {
            v as f32
        } else {
            v as f32 - N as f32
        }
    };
    (wrap(i % N) * TAU / size, wrap(i / N) * TAU / size)
}

/// The cell of the wave that runs the other way.
fn mirrored(i: usize) -> usize {
    let flip = |v: usize| (N - v) % N;
    flip(i / N) * N + flip(i % N)
}

struct Tile {
    size: f32,
    /// Half the resolution each time.
    levels: Vec<Vec<C>>,
    /// The part of the slope that a level no longer shows, as a variance per axis.
    lost: Vec<f32>,
}

impl Tile {
    fn new(size: f32, first: Vec<C>) -> Self {
        let energy = |level: &[C]| {
            level.iter().map(|s| s[0] * s[0] + s[1] * s[1]).sum::<f32>() / level.len() as f32 / 2.0
        };
        let all = energy(&first);
        let mut levels = vec![first];
        let mut lost = vec![0.0];
        let mut n = N;
        while n > 4 {
            let from = &levels[levels.len() - 1];
            let half = n / 2;
            let next: Vec<C> = (0..half * half)
                .map(|i| {
                    let (x, y) = (i % half * 2, i / half * 2);
                    let at = |x: usize, y: usize| from[(y % n) * n + x % n];
                    let (a, b, c, d) = (at(x, y), at(x + 1, y), at(x, y + 1), at(x + 1, y + 1));
                    [
                        (a[0] + b[0] + c[0] + d[0]) * 0.25,
                        (a[1] + b[1] + c[1] + d[1]) * 0.25,
                    ]
                })
                .collect();
            lost.push((all - energy(&next)).max(0.0));
            levels.push(next);
            n = half;
        }
        Self { size, levels, lost }
    }

    #[inline]
    fn level(&self, k: usize, x: f32, z: f32) -> C {
        let n = N >> k;
        let (u, v) = (x / self.size * n as f32, z / self.size * n as f32);
        let (fu, fv) = (u.floor(), v.floor());
        let (x0, y0) = (fu as i32 as usize & (n - 1), fv as i32 as usize & (n - 1));
        let (x1, y1) = ((x0 + 1) & (n - 1), (y0 + 1) & (n - 1));
        let (tu, tv) = (u - fu, v - fv);
        let data = &self.levels[k];
        std::array::from_fn(|i| {
            lerp(
                lerp(data[y0 * n + x0][i], data[y0 * n + x1][i], tu),
                lerp(data[y1 * n + x0][i], data[y1 * n + x1][i], tu),
                tv,
            )
        })
    }

    /// The slope averaged over `width` meters, and the variance hidden by that.
    #[inline]
    fn slope(&self, x: f32, z: f32, width: f32) -> (C, f32) {
        let cell = self.size / N as f32;
        let level = (width / cell)
            .max(1.0)
            .log2()
            .min(self.levels.len() as f32 - 1.001);
        let k = level as usize;
        let t = level - k as f32;
        let (a, b) = (self.level(k, x, z), self.level(k + 1, x, z));
        (
            [lerp(a[0], b[0], t), lerp(a[1], b[1], t)],
            lerp(self.lost[k], self.lost[k + 1], t),
        )
    }
}

pub static LONG: LazyLock<Sea> = LazyLock::new(|| Sea::new(61.0, 5.5, 5));
pub static SHORT: LazyLock<Sea> = LazyLock::new(|| Sea::new(8.7, 0.9, 17));

/// A ring that runs over the water.
#[derive(Clone, Copy, Debug)]
pub struct Ring {
    pub at: V3,
    pub start: f32,
    /// How steep its crest is at first.
    pub height: f32,
    /// Meters per second and meters between crests.
    pub speed: f32,
    pub length: f32,
    /// Seconds until it is half as high.
    pub life: f32,
    /// Light that the crest carries.
    pub light: [f32; 3],
}

impl Ring {
    pub fn touch(at: V3, start: f32, height: f32) -> Self {
        Self {
            at,
            start,
            height,
            speed: 1.1,
            length: 0.32,
            life: 0.9,
            light: [0.0; 3],
        }
    }
}

/// The surface at one moment.
pub struct Surface {
    long: Tile,
    short: Tile,
    /// The deviation of the slope of long and short waves.
    pub swell: f32,
    pub chop: f32,
    rings: Vec<(Ring, f32, f32)>,
}

/// What the water is like at one place.
#[derive(Clone, Copy, Debug, Default)]
pub struct Spot {
    pub slope: C,
    /// The variance of the slope of waves too small to see.
    pub hidden: f32,
    pub light: [f32; 3],
}

impl Surface {
    pub fn new(t: f32, swell: f32, chop: f32, rings: &[Ring]) -> Self {
        let (long, short) = rayon::join(|| LONG.at(t), || SHORT.at(t));
        let rings = rings
            .iter()
            .filter(|r| t > r.start)
            .map(|r| {
                let age = t - r.start;
                // The rings lose height while they grow.
                let fade = 0.5f32.powf(age / r.life);
                (*r, age, fade)
            })
            .filter(|(r, _, fade)| fade * (r.height + r.light[0] + r.light[2]) > 1e-3)
            .collect();
        Self {
            long,
            short,
            swell,
            chop,
            rings,
        }
    }

    /// `width` is how much water one pixel covers in meters.
    #[inline]
    pub fn at(&self, x: f32, z: f32, width: f32) -> Spot {
        let (a, lost_a) = self.long.slope(x, z, width);
        let (b, lost_b) = self
            .short
            .slope(x * 0.8 + z * 0.6, z * 0.8 - x * 0.6, width);
        // The second square is turned, so that the two never repeat together.
        let b = [b[0] * 0.8 - b[1] * 0.6, b[0] * 0.6 + b[1] * 0.8];
        let mut spot = Spot {
            slope: [
                a[0] * self.swell + b[0] * self.chop,
                a[1] * self.swell + b[1] * self.chop,
            ],
            hidden: lost_a * self.swell * self.swell + lost_b * self.chop * self.chop,
            light: [0.0; 3],
        };
        for (ring, age, fade) in &self.rings {
            let (dx, dz) = (x - ring.at.x, z - ring.at.z);
            let front = ring.speed * age;
            let train = ring.length * 3.2 + front * 0.12;
            let r2 = dx * dx + dz * dz;
            if r2 > (front + ring.length * 2.0).powi(2) || r2 < 1e-6 {
                continue;
            }
            let r = r2.sqrt();
            let behind = front - r;
            // A steep front and a tail of smaller waves behind it.
            let shape = if behind < 0.0 {
                (-(behind / ring.length * 1.6).powi(2)).exp()
            } else {
                (-behind / train).exp()
            };
            let near = (r / (r + ring.length * 0.5)) / (1.0 + r / (ring.length * 14.0));
            let blur = (width / ring.length * 2.0).min(4.0);
            let filter = (-blur * blur).exp();
            let wave = (TAU * behind / ring.length).sin() * shape * fade * near * filter;
            spot.slope[0] += dx / r * wave * ring.height;
            spot.slope[1] += dz / r * wave * ring.height;
            let crest = shape
                * fade
                * (0.5 + 0.5 * (TAU * behind / ring.length).cos()).powi(3)
                * (0.25 + 0.75 * filter);
            for (l, c) in spot.light.iter_mut().zip(ring.light) {
                *l += c * crest / (1.0 + r * 0.02);
            }
        }
        spot
    }
}

/// A repeatable number for a place on the water, for sparkles.
pub fn glint(x: f32, z: f32) -> f32 {
    hash((x * 37.0).floor() as i32 as u32 ^ ((z * 37.0).floor() as i32 as u32).wrapping_mul(7919))
}
