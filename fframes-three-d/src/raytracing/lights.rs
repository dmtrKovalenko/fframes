//! Area sampling of opaque mesh emitters. The same triangle stream is used
//! for light selection, visibility and specular hits, including posed meshes.

use glam::Vec3;

use crate::render::prepare::{World, WorldTri};
use crate::{Geometry, Material, Node, Rgb, Shading, Side};

use super::RayScene;
use super::sampling::Sampler;

impl Node {
    /// A one-sided luminous rectangle, centered at the origin facing +Z.
    /// Dimensions are in meters. Rotating or scaling the node moves both the
    /// emitter and its reflection. At a fixed radiance a larger panel emits
    /// more light. Its visible face also appears in the raster preview.
    ///
    /// The path tracer samples any opaque mesh with an emissive material.
    /// Use [`Material::emissive_map`] for a patterned light. Transparent and
    /// additive emissive meshes contribute only when a ray hits them.
    ///
    /// ```rust
    /// use fframes::three_d::*;
    ///
    /// let softbox = Node::rect_light(1.2, 0.6, 0xffe2bc, 10.)
    ///     .rotate_x(std::f32::consts::FRAC_PI_2)
    ///     .at(0., 2., 0.);
    /// ```
    pub fn rect_light(width: f32, height: f32, color: impl Into<Rgb>, radiance: f32) -> Self {
        Self::mesh(
            Geometry::plane(width.abs(), height.abs()),
            Material::unlit(Rgb::BLACK).emissive(color, radiance.max(0.)),
        )
    }
}

#[derive(Default)]
pub(super) struct Emitters {
    /// Cumulative distribution of radiant power in the posed scene.
    pub entries: Vec<(f32, WorldTri)>,
    /// Probability per square meter for each draw.
    pub density: Vec<f32>,
}

impl Emitters {
    pub fn new(world: &World<'_>) -> Self {
        let mut density: Vec<_> = world
            .draws
            .iter()
            .map(|draw| {
                let m = draw.material;
                if m.is_blended() || !matches!(m.shading, Shading::Unlit | Shading::Standard) {
                    return 0.;
                }
                let sides = if m.side == Side::Double { 2. } else { 1. };
                let luminance = m.emissive.0.dot(Vec3::new(0.2126, 0.7152, 0.0722));
                (sides * luminance * m.emissive_intensity).max(0.)
            })
            .collect();
        let mut entries = Vec::new();
        if density.iter().any(|&p| p > 0.) {
            let mut sum = 0_f64;
            for &tri in &world.tris {
                let power = density[tri.draw as usize];
                if power <= 0. {
                    continue;
                }
                let [a, b, c] = tri.v.map(|i| world.streams.pos[i as usize]);
                let area = 0.5 * (b - a).cross(c - a).length();
                if area > 0. && area.is_finite() && power.is_finite() {
                    sum += f64::from(area) * f64::from(power);
                    entries.push((sum as f32, tri));
                }
            }
            if sum > 0. {
                for (cdf, _) in &mut entries {
                    *cdf /= sum as f32;
                }
                for p in &mut density {
                    *p /= sum as f32;
                }
            } else {
                density.fill(0.);
            }
        }
        Self { entries, density }
    }
}

pub(super) struct LightSample {
    pub direction: Vec3,
    pub distance: f32,
    pub radiance: Vec3,
    pub density: f32,
    pub cosine: f32,
}

/// Power heuristic for two sampling techniques in solid angle. Using a ratio
/// avoids squaring a potentially very large light density at grazing angles.
pub(super) fn share(pdf: f32, alternative: f32) -> f32 {
    1. / (1. + (alternative / pdf.max(1e-25)).powi(2))
}

impl RayScene<'_> {
    pub(super) fn sample_emitter(&self, p: Vec3, rng: &mut Sampler) -> Option<LightSample> {
        let entries = &self.emitters.entries;
        if entries.is_empty() {
            return None;
        }
        let value = rng.next();
        let index = entries.partition_point(|(cdf, _)| *cdf <= value);
        let (_, tri) = entries[index.min(entries.len() - 1)];
        let draw = &self.world.draws[tri.draw as usize];
        let m = draw.material;
        let streams = &self.world.streams;
        let [a, b, c] = tri.v.map(|i| streams.pos[i as usize]);
        let x = rng.next().sqrt();
        let y = rng.next() * x;
        let w = Vec3::new(1. - x, x - y, y);
        let d = (a * w.x + b * w.y + c * w.z) - p;
        let distance = d.length();
        if distance <= 1e-7 {
            return None;
        }
        let direction = d / distance;
        let facing = -(b - a).cross(c - a).normalize_or_zero().dot(direction);
        let cosine = match m.side {
            Side::Front => facing,
            Side::Back => -facing,
            Side::Double => facing.abs(),
        };
        if cosine <= 1e-6 {
            return None;
        }
        let mut radiance = m.emissive.0 * m.emissive_intensity;
        if draw.has_uv
            && let Some(tex) = &m.emissive_map
        {
            let [u, v, t] = tri.v.map(|i| streams.uv[i as usize]);
            radiance *= tex.sample(u * w.x + v * w.y + t * w.z).truncate();
        }
        let density = self.emitters.density[tri.draw as usize] * distance * distance / cosine;
        Some(LightSample {
            direction,
            distance,
            radiance,
            density,
            cosine,
        })
    }
}
