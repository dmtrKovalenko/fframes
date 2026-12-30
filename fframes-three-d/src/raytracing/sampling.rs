//! Stateless across frames. All integer operations wrap explicitly, as in WGSL.

use std::f32::consts::TAU;

use glam::{Vec2, Vec3};

pub(super) struct Sampler {
    pixel: u32,
    index: u32,
    dimension: u32,
}

fn mix(mut v: u32) -> u32 {
    v ^= v >> 16;
    v = v.wrapping_mul(0x7feb_352d);
    v ^= v >> 15;
    v = v.wrapping_mul(0x846c_a68b);
    v ^ (v >> 16)
}

impl Sampler {
    pub fn new(pixel: u32, seed: u32, index: u32) -> Self {
        Self {
            pixel: mix(pixel ^ mix(seed)),
            index,
            dimension: 0,
        }
    }

    /// Cranley-Patterson rotations of additive sequences for the camera,
    /// pupil and first scatter. Hash later dimensions independently.
    #[inline]
    pub fn next(&mut self) -> f32 {
        let dim = self.dimension;
        self.dimension += 1;
        let shift = mix(self
            .pixel
            .wrapping_add(dim.wrapping_mul(0x9e37_79b9))
            .wrapping_add(1));
        let value = if let Some(&step) = [
            0xc13f_a9a9,
            0x91e1_0da5,
            0x6a09_e667,
            0xbb67_ae85,
            0x3c6e_f373,
            0xa54f_f53b,
            0x510e_527f,
            0x9b05_688d,
        ]
        .get(dim as usize)
        {
            shift.wrapping_add(self.index.wrapping_mul(step))
        } else {
            mix(shift ^ self.index)
        };
        (value >> 8) as f32 * (1. / 16_777_216.)
    }

    /// Use a digitally shifted van der Corput sequence for the first
    /// reflection/transmission decision. Every aligned block of 2^k paths
    /// visits all 2^k probability bins once, even across separate passes.
    /// Later bounces must draw from independent dimensions.
    #[inline]
    pub fn choice(&mut self, primary: bool) -> f32 {
        if !primary {
            return self.next();
        }
        self.dimension += 1;
        let value = self.index.reverse_bits() ^ mix(self.pixel ^ 0x52dc_e729);
        (value >> 8) as f32 * (1. / 16_777_216.)
    }

    /// Cycles the three wavelength samples at each pixel. Different pixels
    /// begin the cycle on different channels.
    pub fn channel(&self) -> usize {
        ((self.pixel % 3 + self.index % 3) % 3) as usize
    }

    pub fn pair(&mut self) -> Vec2 {
        Vec2::new(self.next(), self.next())
    }

    /// Uniform by area over a unit aperture.
    pub fn disk(&mut self) -> Vec2 {
        let radius = self.next().sqrt();
        let (sin, cos) = (self.next() * TAU).sin_cos();
        Vec2::new(cos, sin) * radius
    }
}

/// Stable orthonormal basis even at the poles.
pub(super) fn basis(n: Vec3) -> (Vec3, Vec3) {
    let t = if n.z.abs() < 0.999 {
        Vec3::Z.cross(n)
    } else {
        Vec3::Y.cross(n)
    }
    .normalize();
    (t, n.cross(t))
}
