//! Pictures of the dome of the sky that never change: clouds and the milky way, computed
//! once and stored.

use std::{
    f32::consts::{FRAC_PI_2, TAU},
    sync::LazyLock,
};

use rayon::prelude::*;

use super::{
    image::Px,
    sky::angle,
    store::stored,
    volume::{BILLOWS, CRUMBS, SMOKE},
};
use crate::math::{V3, hash, lerp, ramp, v3};

const SOURCES: [&str; 3] = [
    include_str!("weather.rs"),
    include_str!("volume.rs"),
    include_str!("../math.rs"),
];

/// The film looks north, along -Z. The moon belongs there, this high in the sky.
pub const MOON_HEIGHT: f32 = 0.30;

const WIDTH: usize = 5120;
const HEIGHT: usize = 1280;

/// A picture of the upper half of the sky. Rows are closer together at the horizon.
pub struct Panorama {
    px: Vec<Px>,
}

impl Panorama {
    fn build(name: &str, f: impl Fn(V3) -> Px + Sync) -> Self {
        let data = stored(name, &SOURCES, WIDTH * HEIGHT * 4, || {
            (0..WIDTH * HEIGHT)
                .into_par_iter()
                .flat_map_iter(|i| {
                    let (x, y) = (i % WIDTH, i / WIDTH);
                    let around = (x as f32 / WIDTH as f32 - 0.5) * TAU;
                    let v = y as f32 / (HEIGHT - 1) as f32;
                    let height = v * v * FRAC_PI_2;
                    let (s, c) = around.sin_cos();
                    let flat = height.cos();
                    f(v3(s * flat, height.sin(), -c * flat))
                })
                .collect()
        });
        Self {
            px: data
                .chunks_exact(4)
                .map(|p| [p[0], p[1], p[2], p[3]])
                .collect(),
        }
    }

    /// `turn` moves the picture around the horizon, in radians.
    #[inline]
    pub fn at(&self, d: V3, turn: f32) -> Px {
        let flat = (d.x * d.x + d.z * d.z).sqrt();
        let u = (angle(d.x, -d.z) + turn) / TAU + 0.5;
        let v = (angle(d.y.max(0.0), flat) / FRAC_PI_2).sqrt();
        let x = u.rem_euclid(1.0) * WIDTH as f32;
        let y = v * (HEIGHT - 1) as f32;
        let (x0, y0) = ((x as usize).min(WIDTH - 1), (y as usize).min(HEIGHT - 2));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let x1 = if x0 + 1 == WIDTH { 0 } else { x0 + 1 };
        let row = |y: usize| {
            let (a, b) = (&self.px[y * WIDTH + x0], &self.px[y * WIDTH + x1]);
            std::array::from_fn::<f32, 4, _>(|i| lerp(a[i], b[i], fx))
        };
        let (a, b) = (row(y0), row(y0 + 1));
        std::array::from_fn(|i| lerp(a[i], b[i], fy))
    }
}

/// A layer of clouds over a small round planet, so that it sinks behind the horizon.
pub struct Weather {
    /// Kilometers above the water.
    pub bottom: f32,
    pub top: f32,
    /// 0 for a clear sky, 1 for a closed one.
    pub cover: f32,
    pub thick: f32,
    /// How fast a cloud gets dense behind its edge, and how much the wind tears off.
    pub soft: f32,
    pub torn: f32,
    pub size: f32,
    pub seed: V3,
}

const PLANET: f32 = 900.0;

impl Weather {
    fn density(&self, p: V3) -> f32 {
        let height = (p + V3::UP * PLANET).length() - PLANET;
        let h = (height - self.bottom) / (self.top - self.bottom);
        if !(0.0..=1.0).contains(&h) {
            return 0.0;
        }
        let q = p * (1.0 / self.size) + self.seed;
        // Large open and closed areas, then the billows, then the crumbs at their edges.
        let area = SMOKE.at(q * 0.13) * 0.30;
        let shape = BILLOWS.at(v3(q.x, q.y * 1.4, q.z));
        let profile = ramp(0.0, 0.18, h) * (1.0 - ramp(0.45, 1.0, h));
        let base = (shape + area) * (0.55 + 0.45 * profile) - (1.0 - self.cover);
        if base <= 0.0 || profile <= 0.0 {
            return 0.0;
        }
        let crumbs = CRUMBS.at(q * 5.3) * 0.62 + CRUMBS.at(q * 17.9 + v3(0.3, 0.6, 0.1)) * 0.38;
        let edge = (base * self.soft - crumbs * self.torn).max(0.0);
        edge.min(1.0) * profile * self.thick
    }

    /// Light from the open sky, from the glow at the horizon, from the moon, and what is
    /// left of the light behind the cloud.
    pub fn march(&self, d: V3) -> Px {
        const STEPS: usize = 56;
        let shell = |height: f32| {
            let r = PLANET + height;
            let b = d.y * PLANET;
            -b + (b * b + r * r - PLANET * PLANET).max(0.0).sqrt()
        };
        let (near, far) = (shell(self.bottom), shell(self.top));
        let step = (far - near) / STEPS as f32;
        let jitter = hash((d.x * 9e5) as i32 as u32 ^ ((d.y * 7e6) as i32 as u32) << 3);
        let glow = v3(0.0, 0.05, -1.0).normalize();
        let moon = v3(0.0, MOON_HEIGHT, -1.0).normalize();
        let phase = |to: V3, g: f32| {
            let c = d.dot(to);
            (1.0 - g * g) / (1.0 + g * g - 2.0 * g * c).powf(1.5)
        };
        let (glow_phase, moon_phase) = (
            0.30 * phase(glow, 0.72) + 0.10 * phase(glow, -0.2),
            0.50 * phase(moon, 0.68) + 0.4 * phase(moon, -0.25),
        );
        let shade = |p: V3, to: V3, reach: f32| {
            let mut sum = 0.0;
            let mut at = 0.0;
            for k in 0..5 {
                let step = reach * [0.08, 0.14, 0.22, 0.30, 0.40][k];
                sum += self.density(p + to * (at + step * 0.5)) * step;
                at += step;
            }
            // The second term stands for light that bounced around in the cloud.
            (-sum).exp() * 0.86 + (-sum * 0.22).exp() * 0.14
        };
        let (mut sky, mut from_glow, mut from_moon, mut left) = (0.0, 0.0, 0.0, 1.0f32);
        for i in 0..STEPS {
            let at = near + (i as f32 + jitter) * step;
            let p = d * at;
            let density = self.density(p);
            if density <= 0.0 {
                continue;
            }
            let through = (-density * step).exp();
            let height =
                ((p + V3::UP * PLANET).length() - PLANET - self.bottom) / (self.top - self.bottom);
            let caught = left * (1.0 - through) * (-at / 60.0).exp();
            sky += caught * lerp(0.22, 1.0, height);
            from_glow += caught * shade(p, glow, 2.4) * glow_phase;
            from_moon += caught * shade(p, moon, 1.6) * moon_phase;
            left *= through;
            if left < 0.01 {
                left = 0.0;
                break;
            }
        }
        [sky, from_glow, from_moon, left]
    }
}

pub static STORM: LazyLock<Panorama> = LazyLock::new(|| {
    let weather = Weather {
        bottom: 1.3,
        top: 3.6,
        cover: 0.86,
        thick: 8.0,
        soft: 2.6,
        torn: 0.75,
        size: 9.0,
        seed: v3(0.31, 0.0, 0.62),
    };
    Panorama::build("storm", |d| weather.march(d))
});

pub static CLEAR: LazyLock<Panorama> = LazyLock::new(|| {
    let weather = Weather {
        bottom: 1.8,
        top: 2.6,
        cover: 0.76,
        thick: 5.0,
        soft: 2.2,
        torn: 0.9,
        size: 11.0,
        seed: v3(0.77, 0.0, 0.18),
    };
    Panorama::build("clear", |d| weather.march(d))
});

/// The milky way: its light, its warm core and how dense its stars are.
pub static GALAXY: LazyLock<Panorama> = LazyLock::new(|| {
    let axis = galaxy_axis();
    let core = galaxy_core();
    Panorama::build("galaxy", |d| {
        let noise = |f: f32, seed: f32| SMOKE.at(d * f + v3(seed, seed * 0.7, seed * 0.3));
        let bend = 0.10 * noise(0.55, 0.1) + 0.04 * noise(1.7, 0.4);
        let off = d.dot(axis) + bend;
        let toward = ramp(-0.3, 1.0, d.dot(core));
        let width = 0.12 + 0.12 * toward;
        let band = (-(off / width).powi(2)).exp();
        let lanes = {
            let ragged = off + 0.05 * noise(2.4, 0.9) + 0.03 * noise(6.1, 0.2);
            (-(ragged / (0.030 + 0.028 * toward)).powi(2)).exp()
                * ramp(-0.35, 0.25, noise(1.9, 0.55) + 0.25)
        };
        let clouds = 0.72 + 0.5 * noise(3.1, 0.7) + 0.3 * noise(8.3, 0.33);
        let light = (band * clouds * (0.35 + 0.9 * toward)).max(0.0) * (1.0 - 0.82 * lanes);
        let warm = band * band * toward * (1.0 - 0.6 * lanes) * (0.8 + 0.5 * noise(2.2, 0.15));
        let pink = (noise(4.4, 0.81) - 0.35).max(0.0) * band * 1.6;
        [light, warm.max(0.0), pink, band]
    })
});

pub fn galaxy_axis() -> V3 {
    v3(0.80, 0.52, -0.30).normalize()
}

/// Its brightest place.
pub fn galaxy_core() -> V3 {
    v3(-0.42, 0.34, -0.85).normalize()
}
