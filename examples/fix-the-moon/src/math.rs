//! Vectors, rotations, easing and repeatable noise.

use std::ops::{Add, AddAssign, Mul, Neg, Sub};

/// A point or a direction in meters. Y is up.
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
    pub const UP: Self = v3(0.0, 1.0, 0.0);

    #[inline]
    pub fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }

    #[inline]
    pub fn cross(self, o: Self) -> Self {
        v3(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }

    #[inline]
    pub fn length(self) -> f32 {
        self.dot(self).sqrt()
    }

    #[inline]
    pub fn normalize(self) -> Self {
        self * (1.0 / self.length().max(1e-9))
    }

    #[inline]
    pub fn lerp(self, o: Self, t: f32) -> Self {
        self + (o - self) * t
    }

    /// Component by component.
    #[inline]
    pub fn times(self, o: Self) -> Self {
        v3(self.x * o.x, self.y * o.y, self.z * o.z)
    }

    /// Not lower than `y`.
    pub fn max_y(self, y: f32) -> Self {
        v3(self.x, self.y.max(y), self.z)
    }

    /// The reflection in the water, the plane `y = 0`.
    #[inline]
    pub fn mirror(self) -> Self {
        v3(self.x, -self.y, self.z)
    }

    /// Turned about the unit vector `axis`, counterclockwise when it points at the viewer.
    pub fn turn(self, axis: Self, angle: f32) -> Self {
        let (s, c) = angle.sin_cos();
        self * c + axis.cross(self) * s + axis * (axis.dot(self) * (1.0 - c))
    }

    /// Any unit vector at a right angle to this unit vector.
    pub fn side(self) -> Self {
        let other = if self.y.abs() < 0.9 {
            Self::UP
        } else {
            v3(1.0, 0.0, 0.0)
        };
        self.cross(other).normalize()
    }
}

impl Add for V3 {
    type Output = Self;
    #[inline]
    fn add(self, o: Self) -> Self {
        v3(self.x + o.x, self.y + o.y, self.z + o.z)
    }
}

impl AddAssign for V3 {
    #[inline]
    fn add_assign(&mut self, o: Self) {
        *self = *self + o;
    }
}

impl Sub for V3 {
    type Output = Self;
    #[inline]
    fn sub(self, o: Self) -> Self {
        v3(self.x - o.x, self.y - o.y, self.z - o.z)
    }
}

impl Mul<f32> for V3 {
    type Output = Self;
    #[inline]
    fn mul(self, s: f32) -> Self {
        v3(self.x * s, self.y * s, self.z * s)
    }
}

impl Neg for V3 {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        self * -1.0
    }
}

/// Three unit vectors at right angles: where the own x, y and z axes of a thing point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame3 {
    pub x: V3,
    pub y: V3,
    pub z: V3,
}

impl Frame3 {
    pub const IDENTITY: Self = Self {
        x: v3(1.0, 0.0, 0.0),
        y: v3(0.0, 1.0, 0.0),
        z: v3(0.0, 0.0, 1.0),
    };

    /// X points along `ahead` and Y as close to `up` as possible.
    pub fn facing(ahead: V3, up: V3) -> Self {
        let x = ahead.normalize();
        let z = x.cross(up).normalize();
        Self {
            x,
            y: z.cross(x),
            z,
        }
    }

    #[inline]
    pub fn out(&self, local: V3) -> V3 {
        self.x * local.x + self.y * local.y + self.z * local.z
    }

    #[inline]
    pub fn into_local(&self, world: V3) -> V3 {
        v3(self.x.dot(world), self.y.dot(world), self.z.dot(world))
    }

    /// Turned about a unit vector of the world.
    pub fn turn(&self, axis: V3, angle: f32) -> Self {
        Self {
            x: self.x.turn(axis, angle),
            y: self.y.turn(axis, angle),
            z: self.z.turn(axis, angle),
        }
    }

    /// This rotation after `first`.
    pub fn after(&self, first: &Self) -> Self {
        Self {
            x: self.out(first.x),
            y: self.out(first.y),
            z: self.out(first.z),
        }
    }

    /// Halfway rotations, close enough for small and large turns alike.
    pub fn blend(&self, o: &Self, t: f32) -> Self {
        let x = self.x.lerp(o.x, t);
        let y = self.y.lerp(o.y, t);
        if x.length() < 1e-3 || x.cross(y).length() < 1e-3 {
            return if t < 0.5 { *self } else { *o };
        }
        Self::facing(x, y)
    }
}

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 at `a`, 1 at `b`, held outside.
#[inline]
pub fn unit(a: f32, b: f32, t: f32) -> f32 {
    ((t - a) / (b - a)).clamp(0.0, 1.0)
}

/// 0 before `a`, 1 after `b`, smooth between.
#[inline]
pub fn ramp(a: f32, b: f32, t: f32) -> f32 {
    let t = unit(a, b, t);
    t * t * (3.0 - 2.0 * t)
}

/// Like [`ramp`] with no jump in the acceleration, for the camera.
pub fn glide(a: f32, b: f32, t: f32) -> f32 {
    let t = unit(a, b, t);
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Fast start, soft landing.
pub fn settle(a: f32, b: f32, t: f32) -> f32 {
    1.0 - (1.0 - unit(a, b, t)).powi(3)
}

/// Slow start, full speed at the end.
pub fn launch(a: f32, b: f32, t: f32) -> f32 {
    unit(a, b, t).powi(3)
}

/// Jumps to 1 at `at` and fades with the half-life `half`.
pub fn flash(at: f32, half: f32, t: f32) -> f32 {
    if t < at {
        0.0
    } else {
        0.5f32.powf((t - at) / half)
    }
}

/// Rises over `[a, b]`, stays, and falls over `[c, d]`.
pub fn window(a: f32, b: f32, c: f32, d: f32, t: f32) -> f32 {
    ramp(a, b, t) * (1.0 - ramp(c, d, t))
}

/// A swing that starts at 1 and rests at 0.
pub fn ring(at: f32, hertz: f32, half: f32, t: f32) -> f32 {
    flash(at, half, t) * (std::f32::consts::TAU * hertz * (t - at)).cos()
}

#[inline]
fn scramble(seed: u32) -> u32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

/// A repeatable random number from 0 to 1.
#[inline]
pub fn hash(seed: u32) -> f32 {
    (scramble(seed) >> 8) as f32 / 16_777_216.0
}

/// A repeatable random number from -1 to 1.
#[inline]
pub fn spread(seed: u32) -> f32 {
    hash(seed) * 2.0 - 1.0
}

/// Bell shaped around 0 with the deviation 1.
#[inline]
pub fn bell(seed: u32) -> f32 {
    (hash(seed) + hash(seed ^ 0x51ed_270b) + hash(seed ^ 0x2f3a_11c7) + hash(seed ^ 0x7c15_9d43)
        - 2.0)
        * 1.732
}

/// A repeatable direction, even over the sphere.
pub fn direction(seed: u32) -> V3 {
    let y = spread(seed);
    let r = (1.0 - y * y).max(0.0).sqrt();
    let (s, c) = (hash(seed ^ 0x1b56_c4e9) * std::f32::consts::TAU).sin_cos();
    v3(r * c, y, r * s)
}

/// The point `i` of `n` spread evenly over the sphere.
pub fn fibonacci(i: usize, n: usize) -> V3 {
    let y = 1.0 - 2.0 * (i as f32 + 0.5) / n as f32;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let (s, c) = (i as f32 * 2.399_963_1).sin_cos();
    v3(r * c, y, r * s)
}

/// Smooth noise along a line, from -1 to 1.
pub fn wave_noise(x: f32, seed: u32) -> f32 {
    let i = x.floor();
    let cell = i as i32 as u32;
    let at = |k: u32| spread(cell.wrapping_add(k).wrapping_mul(7919) ^ seed.wrapping_mul(104_729));
    lerp(at(0), at(1), ramp(0.0, 1.0, x - i))
}

/// A slowly wandering vector, each component from -1 to 1.
pub fn wander(t: f32, seed: u32) -> V3 {
    v3(
        wave_noise(t, seed) * 0.7 + 0.3 * wave_noise(t * 2.3, seed + 11),
        wave_noise(t, seed + 1) * 0.7 + 0.3 * wave_noise(t * 2.3, seed + 12),
        wave_noise(t, seed + 2) * 0.7 + 0.3 * wave_noise(t * 2.3, seed + 13),
    )
}

#[inline]
fn corner(x: i32, y: i32, z: i32, wrap: i32, seed: u32) -> u32 {
    let (x, y, z) = if wrap > 0 {
        (x.rem_euclid(wrap), y.rem_euclid(wrap), z.rem_euclid(wrap))
    } else {
        (x, y, z)
    };
    scramble(
        (x as u32).wrapping_mul(0x8da6_b343)
            ^ (y as u32).wrapping_mul(0xd816_3841)
            ^ (z as u32).wrapping_mul(0xcb1a_b31f)
            ^ seed.wrapping_mul(0x9e37_79b9),
    )
}

/// Gradient noise in space, about -1 to 1. It repeats every `wrap` cells when `wrap > 0`.
pub fn noise3(p: V3, wrap: i32, seed: u32) -> f32 {
    let (fx, fy, fz) = (p.x.floor(), p.y.floor(), p.z.floor());
    let (ix, iy, iz) = (fx as i32, fy as i32, fz as i32);
    let (x, y, z) = (p.x - fx, p.y - fy, p.z - fz);
    let fade = |t: f32| t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
    let (u, v, w) = (fade(x), fade(y), fade(z));
    let grad = |dx: i32, dy: i32, dz: i32| {
        let h = corner(ix + dx, iy + dy, iz + dz, wrap, seed);
        let (a, b, c) = (x - dx as f32, y - dy as f32, z - dz as f32);
        let sign = |bit: u32, v: f32| if h & bit == 0 { v } else { -v };
        match (h >> 4) % 3 {
            0 => sign(1, a) + sign(2, b),
            1 => sign(1, b) + sign(2, c),
            _ => sign(1, c) + sign(2, a),
        }
    };
    let row = |dy: i32, dz: i32| lerp(grad(0, dy, dz), grad(1, dy, dz), u);
    lerp(
        lerp(row(0, 0), row(1, 0), v),
        lerp(row(0, 1), row(1, 1), v),
        w,
    )
}

/// Several octaves of [`noise3`], about -1 to 1.
pub fn fbm(p: V3, octaves: u32, wrap: i32, seed: u32) -> f32 {
    let (mut sum, mut amplitude, mut scale) = (0.0, 0.5, 1.0);
    for i in 0..octaves {
        sum += amplitude * noise3(p * scale, wrap * (1 << i), seed + i);
        amplitude *= 0.5;
        scale *= 2.0;
    }
    sum
}

/// The distance to the closest of the points scattered one per cell, 0 to about 1.
pub fn cells(p: V3, wrap: i32, seed: u32) -> f32 {
    let (ix, iy, iz) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
    let mut best = 9.0f32;
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (cx, cy, cz) = (ix + dx, iy + dy, iz + dz);
                let h = corner(cx, cy, cz, wrap, seed);
                let q = v3(
                    cx as f32 + hash(h),
                    cy as f32 + hash(h ^ 0x55aa_1234),
                    cz as f32 + hash(h ^ 0x1234_55aa),
                ) - p;
                best = best.min(q.dot(q));
            }
        }
    }
    best.sqrt().min(1.0)
}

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

/// The value at `t` of a smooth curve through `(second, value)` keys that never overshoots
/// a key (Fritsch-Carlson).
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
#[inline]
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

/// The point at `t` on a smooth curve through `(second, point)` keys (Catmull-Rom with
/// uneven steps). The curve rests at both ends.
pub fn path(keys: &[(f32, V3)], t: f32) -> V3 {
    let last = keys.len() - 1;
    if t <= keys[0].0 {
        return keys[0].1;
    }
    if t >= keys[last].0 {
        return keys[last].1;
    }
    let speed = |i: usize| {
        if i == 0 || i == last {
            V3::ZERO
        } else {
            (keys[i + 1].1 - keys[i - 1].1) * (1.0 / (keys[i + 1].0 - keys[i - 1].0))
        }
    };
    let i = keys.partition_point(|k| k.0 <= t) - 1;
    let ((t0, a), (t1, b)) = (keys[i], keys[i + 1]);
    let h = t1 - t0;
    hermite3(a, speed(i) * h, b, speed(i + 1) * h, (t - t0) / h)
}
