//! Noise baked into a cube that repeats, for everything that asks for it per pixel.

use std::sync::LazyLock;

use rayon::prelude::*;

use crate::math::{V3, cells, fbm, lerp, v3};

pub struct Volume {
    size: usize,
    data: Vec<f32>,
}

impl Volume {
    fn bake(size: usize, f: impl Fn(V3) -> f32 + Sync) -> Self {
        assert!(size.is_power_of_two());
        let data = (0..size * size * size)
            .into_par_iter()
            .map(|i| {
                let (x, y, z) = (i % size, i / size % size, i / size / size);
                f(v3(x as f32, y as f32, z as f32) * (1.0 / size as f32))
            })
            .collect();
        Self { size, data }
    }

    /// The value at `p`. The cube repeats every 1.
    #[inline]
    pub fn at(&self, p: V3) -> f32 {
        let n = self.size as f32;
        let mask = self.size - 1;
        let split = |v: f32| {
            let v = v * n;
            let f = v.floor();
            ((f as i64 as usize) & mask, v - f)
        };
        let ((x0, fx), (y0, fy), (z0, fz)) = (split(p.x), split(p.y), split(p.z));
        let (x1, y1, z1) = ((x0 + 1) & mask, (y0 + 1) & mask, (z0 + 1) & mask);
        let row = |y: usize, z: usize| {
            let base = (z * self.size + y) * self.size;
            lerp(self.data[base + x0], self.data[base + x1], fx)
        };
        lerp(
            lerp(row(y0, z0), row(y1, z0), fy),
            lerp(row(y0, z1), row(y1, z1), fy),
            fz,
        )
    }
}

/// Smooth hills and valleys, about -1 to 1.
pub static SMOKE: LazyLock<Volume> =
    LazyLock::new(|| Volume::bake(64, |p| fbm(p * 4.0, 4, 4, 11) * 1.35));

/// The billows of clouds, 0 to 1.
pub static BILLOWS: LazyLock<Volume> = LazyLock::new(|| {
    Volume::bake(128, |p| {
        let smooth = fbm(p * 4.0, 5, 4, 23) * 0.62 + 0.5;
        let round = 1.0
            - (0.625 * cells(p * 6.0, 6, 31)
                + 0.25 * cells(p * 12.0, 12, 32)
                + 0.125 * cells(p * 24.0, 24, 33));
        // Perlin noise with the round edges of Worley noise.
        ((smooth - (1.0 - round)) / round.max(0.05)).clamp(0.0, 1.0) * 0.55 + round * 0.45
    })
});

/// Fine round detail that eats into edges, 0 to 1.
pub static CRUMBS: LazyLock<Volume> = LazyLock::new(|| {
    Volume::bake(64, |p| {
        1.0 - (0.6 * cells(p * 5.0, 5, 41)
            + 0.28 * cells(p * 10.0, 10, 42)
            + 0.12 * cells(p * 20.0, 20, 43))
    })
});
