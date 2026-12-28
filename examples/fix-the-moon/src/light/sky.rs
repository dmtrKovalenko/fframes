//! The dome of the night: its colors, its stars and the glow behind the clouds.

use std::{
    f32::consts::{FRAC_PI_2, PI},
    sync::LazyLock,
};

use super::{
    image::Px,
    weather::{CLEAR, GALAXY, MOON_HEIGHT, STORM, galaxy_axis},
};
use crate::math::{V3, bell, direction, hash, lerp, ramp, spread, v3};

/// `atan2` within 0.001 rad.
#[inline]
pub fn angle(y: f32, x: f32) -> f32 {
    let (ax, ay) = (x.abs(), y.abs());
    let a = ax.min(ay) / ax.max(ay).max(1e-20);
    let s = a * a;
    let r = ((-0.046_496_47 * s + 0.159_314_22) * s - 0.327_622_76) * s * a + a;
    let r = if ay > ax { FRAC_PI_2 - r } else { r };
    let r = if x < 0.0 { PI - r } else { r };
    if y < 0.0 { -r } else { r }
}

/// What the sky looks like at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Sky {
    pub zenith: [f32; 3],
    pub horizon: [f32; 3],
    /// The last light behind the pieces of the moon, in the north.
    pub glow: [f32; 3],
    /// Light on the clouds from everywhere.
    pub ambient: [f32; 3],
    /// Moonlight on the clouds.
    pub moon: [f32; 3],
    /// A faint light from the upper left behind the viewer that shows the relief of the
    /// stones.
    pub key: [f32; 3],
    /// How far the wave of light has blown the storm away, as an angle from the moon.
    pub cleared: f32,
    /// The brightness of the stars and the milky way.
    pub stars: f32,
    /// How far the clouds drifted, in radians.
    pub drift: f32,
}

impl Sky {
    /// The light from the direction `d` (a unit vector) and how much of the light behind
    /// the clouds comes through.
    #[inline]
    pub fn look(&self, d: V3) -> Px {
        let height = d.y.max(0.0);
        let low = (1.0 - height).powi(6);
        let toward = (-d.z).max(0.0);
        // A wide glow that hugs the horizon, brightest in the north.
        let spot = {
            let side = d.x * d.x * 2.2 + (height * 3.4).powi(2);
            toward * ((-side * 3.0).exp() * 0.7 + 0.6 / (1.0 + side * 26.0))
        };
        let mut color: [f32; 3] = std::array::from_fn(|i| {
            lerp(self.zenith[i], self.horizon[i], low) + self.glow[i] * spot
        });
        if self.stars > 0.0 {
            let [light, warm, pink, _] = GALAXY.at(d, 0.0);
            let k = self.stars * 0.055 * ramp(0.02, 0.35, height);
            color[0] += k * (light * 0.62 + warm * 1.15 + pink * 0.9);
            color[1] += k * (light * 0.78 + warm * 0.78 + pink * 0.25);
            color[2] += k * (light * 1.15 + warm * 0.42 + pink * 0.7);
        }
        let from_moon = if self.cleared > 0.0 {
            let to = v3(0.0, MOON_HEIGHT, -1.0).normalize();
            angle((1.0 - d.dot(to).powi(2)).max(0.0).sqrt(), d.dot(to))
        } else {
            9.0
        };
        let open = ramp(-0.10, 0.12, self.cleared - from_moon);
        let mut left = 1.0;
        let mut cover = |clouds: Px, share: f32| {
            if share <= 0.0 {
                return;
            }
            let [sky, glow, moon, through] = clouds;
            let through = lerp(1.0, through, share);
            for (i, c) in color.iter_mut().enumerate() {
                *c = *c * through
                    + share * (self.ambient[i] * sky + self.glow[i] * glow + self.moon[i] * moon);
            }
            left *= through;
        };
        if open > 0.0 {
            cover(CLEAR.at(d, self.drift), open);
        }
        if open < 1.0 {
            cover(STORM.at(d, self.drift), 1.0 - open);
        }
        [color[0], color[1], color[2], left]
    }
}

/// One star: where it is, how bright, and its color.
#[derive(Clone, Copy, Debug)]
pub struct Star {
    pub at: V3,
    pub light: f32,
    pub color: [f32; 3],
    pub seed: u32,
}

pub static STARS: LazyLock<Vec<Star>> = LazyLock::new(|| {
    let axis = galaxy_axis();
    (0..26_000u32)
        .filter_map(|i| {
            let mut at = direction(i ^ 0x5133_7000);
            if i % 5 < 3 {
                // More of them live in the milky way.
                let off = at.dot(axis);
                at = (at - axis * (off * (1.0 - 0.22 * hash(i ^ 77).sqrt()))).normalize();
                at = (at + axis * (0.10 * bell(i ^ 991))).normalize();
            }
            if at.y < 0.004 {
                return None;
            }
            // Few bright ones, many faint ones.
            let light = 0.05 * (1.0 - hash(i ^ 0xabc)).max(1e-3).powf(-0.80);
            let heat = spread(i ^ 0x77aa);
            let color = if heat > 0.55 {
                [1.0, 0.80, 0.58]
            } else if heat < -0.35 {
                [0.66, 0.80, 1.0]
            } else {
                [0.95, 0.96, 1.0]
            };
            Some(Star {
                at,
                light: light.min(4.0),
                color,
                seed: i,
            })
        })
        .collect()
});
