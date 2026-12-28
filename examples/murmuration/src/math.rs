//! Vectors, easing and repeatable noise.

use std::ops::{Add, AddAssign, Mul, Neg, Sub};

/// A point or a direction in meters. Y is up and Z leads away from the viewer.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct V3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

pub const fn v3(x: f32, y: f32, z: f32) -> V3 {
    V3 { x, y, z }
}

impl V3 {
    pub const ZERO: Self = v3(0.0, 0.0, 0.0);

    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    pub fn cross(self, o: Self) -> Self {
        v3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    pub fn normalize(self) -> Self {
        self * (1.0 / self.length().max(1e-6))
    }

    /// The same direction, at most `max` long.
    pub fn limit(self, max: f32) -> Self {
        let length = self.length();
        if length > max {
            self * (max / length)
        } else {
            self
        }
    }

    pub fn lerp(self, o: Self, t: f32) -> Self {
        self + (o - self) * t
    }
}

impl Add for V3 {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl AddAssign for V3 {
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}

impl Sub for V3 {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for V3 {
    type Output = Self;
    fn mul(self, s: f32) -> Self {
        v3(self.x * s, self.y * s, self.z * s)
    }
}

impl Neg for V3 {
    type Output = Self;
    fn neg(self) -> Self {
        self * -1.0
    }
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 before `a`, 1 after `b`, smooth between.
pub fn ramp(a: f32, b: f32, t: f32) -> f32 {
    let t = ((t - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Like [`ramp`] with no jump in the acceleration, for the camera.
pub fn glide(a: f32, b: f32, t: f32) -> f32 {
    let t = ((t - a) / (b - a)).clamp(0.0, 1.0);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Fast start, soft landing.
pub fn settle(a: f32, b: f32, t: f32) -> f32 {
    let t = ((t - a) / (b - a)).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// A repeatable random number from 0 to 1.
pub fn hash(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

/// A repeatable random number from -1 to 1.
pub fn spread(seed: u32) -> f32 {
    hash(seed) * 2.0 - 1.0
}

/// Smooth noise along a line, from -1 to 1.
pub fn wave_noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let cell = i as i32 as u32;
    let at = |k: u32| spread(cell.wrapping_add(k).wrapping_mul(7919) ^ seed.wrapping_mul(104_729));
    lerp(at(0), at(1), ramp(0.0, 1.0, x - i))
}

/// Tangents of a curve through `keys` that never overshoots a key (Fritsch-Carlson).
fn slope(keys: &[(f32, f32)], i: usize) -> f32 {
    if i == 0 || i + 1 == keys.len() {
        return 0.0;
    }
    let secant = |a: usize| (keys[a + 1].1 - keys[a].1) / (keys[a + 1].0 - keys[a].0);
    let (left, right) = (secant(i - 1), secant(i));
    if left * right <= 0.0 {
        0.0
    } else {
        2.0 * left * right / (left + right)
    }
}

/// The value at `t` of a smooth curve through `(second, value)` keys.
pub fn track(keys: &[(f32, f32)], t: f32) -> f32 {
    let last = keys.len() - 1;
    if t <= keys[0].0 {
        return keys[0].1;
    }
    if t >= keys[last].0 {
        return keys[last].1;
    }
    let i = keys.partition_point(|k| k.0 <= t) - 1;
    let ((t0, a), (t1, b)) = (keys[i], keys[i + 1]);
    let h = t1 - t0;
    hermite(
        a,
        slope(keys, i) * h,
        b,
        slope(keys, i + 1) * h,
        (t - t0) / h,
    )
}

/// A cubic from `a` to `b` with the tangents `ta` and `tb`.
pub fn hermite(a: f32, ta: f32, b: f32, tb: f32, t: f32) -> f32 {
    let (t2, t3) = (t * t, t * t * t);
    a * (2.0 * t3 - 3.0 * t2 + 1.0)
        + ta * (t3 - 2.0 * t2 + t)
        + b * (3.0 * t2 - 2.0 * t3)
        + tb * (t3 - t2)
}

pub fn hermite3(a: V3, ta: V3, b: V3, tb: V3, t: f32) -> V3 {
    v3(
        hermite(a.x, ta.x, b.x, tb.x, t),
        hermite(a.y, ta.y, b.y, tb.y, t),
        hermite(a.z, ta.z, b.z, tb.z, t),
    )
}
