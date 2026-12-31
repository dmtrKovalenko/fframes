//! Trace incident flux from a directional source through smooth dielectric
//! interfaces and accumulate irradiance in the texture space of a receiver.

use std::sync::Arc;

use glam::{Vec2, Vec3, Vec4};
use rayon::prelude::*;

use crate::render::post::Image;
use crate::{Blending, Camera, NodeId, Optics, Ray, RayHit, Rgb, Shading};

use super::RayScene;
use super::cpu::secondary;
use super::optics::{Media, fresnel};
use super::sampling::{Sampler, basis};

/// Incident diffuse irradiance in linear RGB, before material color and the
/// Lambertian factor of 1/π. Clamps at the edges and retains HDR values.
#[derive(Clone)]
pub struct LightMap {
    pub(super) levels: Arc<[Image]>,
    pub(super) scale: Vec2,
    pub(super) offset: Vec2,
}

impl std::fmt::Debug for LightMap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LightMap")
            .field("width", &self.width())
            .field("height", &self.height())
            .finish_non_exhaustive()
    }
}

impl LightMap {
    /// Takes linear, row-major irradiance in the mesh's unit UV square.
    /// Returns `None` for a zero size or a pixel count mismatch.
    pub fn from_linear(width: u32, height: u32, pixels: Vec<Vec3>) -> Option<Self> {
        let n = (width as usize).checked_mul(height as usize)?;
        if n == 0 || n != pixels.len() {
            return None;
        }
        let data = pixels
            .into_iter()
            .map(|p| p.max(Vec3::ZERO).extend(1.))
            .collect();
        Some(Self::from_image(
            Image {
                width: width as usize,
                height: height as usize,
                data,
            },
            Vec2::ONE,
            Vec2::ZERO,
        ))
    }

    fn from_image(image: Image, scale: Vec2, offset: Vec2) -> Self {
        Self {
            levels: image.mip_chain().into(),
            scale,
            offset,
        }
    }

    /// Width of the full-resolution map.
    pub fn width(&self) -> u32 {
        self.levels[0].width as u32
    }
    /// Height of the full-resolution map.
    pub fn height(&self) -> u32 {
        self.levels[0].height as u32
    }

    /// Bilinear sample in the original mesh UV coordinates.
    pub fn sample(&self, uv: Vec2) -> Rgb {
        Rgb(self.filtered(uv, Vec2::ZERO, Vec2::ZERO))
    }

    pub(super) fn filtered(&self, uv: Vec2, dx: Vec2, dy: Vec2) -> Vec3 {
        let size = Vec2::new(self.width() as f32, self.height() as f32) * self.scale;
        let footprint = (dx * size)
            .length_squared()
            .max((dy * size).length_squared());
        let last = self.levels.len() - 1;
        let lod = (footprint.max(1.).log2() * 0.5).min(last as f32);
        let p = uv * self.scale + self.offset;
        let i = lod as usize;
        let a = self.levels[i].sample(p.x, p.y).truncate();
        if i == last || lod.fract() < 0.001 {
            a
        } else {
            a.lerp(self.levels[i + 1].sample(p.x, p.y).truncate(), lod.fract())
        }
    }
}

impl Optics {
    /// Adds precomputed irradiance to the diffuse component. The map may
    /// contain caustics or lighting from another renderer.
    pub fn light_map(mut self, map: LightMap) -> Self {
        self.light_map = Some(map);
        self
    }
}

/// A CPU light bake for the path tracer. The source is an orthographic
/// camera looking along the incoming rays. Its field of view should cover
/// the relevant glass and the receiver. A finite sun disk widens the focus.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let mut scene = Scene::new();
/// let card = scene.add(Node::mesh(Geometry::plane(2.,2.), Material::standard(Rgb::WHITE)));
/// scene.add(Node::mesh(Geometry::sphere(0.25,48,32), Material::standard(Rgb::WHITE).roughness(0.))
///     .optics(Optics::glass(1.5)).at(0.,0.,0.45));
/// let source = Camera::orthographic(2.).at(0.,0.,2.);
/// let light = CausticPass::new(256,256).samples(8).sun_radius(0.266)
///     .bake(&RayScene::new(&scene), &source, card, Rgb::WHITE * 2.);
/// if let Some(map) = light {
///     scene[card].optics = Some(Optics::default().light_map(map).into());
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct CausticPass {
    width: u32,
    height: u32,
    samples: u32,
    radius: f32,
}

impl CausticPass {
    /// The dimensions set the source grid and the output map size.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width: width.max(1),
            height: height.max(1),
            samples: 4,
            radius: 0.,
        }
    }

    /// Rays per source cell. One samples the cell center.
    pub fn samples(mut self, n: u32) -> Self {
        self.samples = n.max(1);
        self
    }

    /// Angular radius of the source in degrees, as in [`crate::PathTracer::sun_radius`].
    pub fn sun_radius(mut self, degrees: f32) -> Self {
        self.radius = degrees.clamp(0., 89.).to_radians().tan();
        self
    }

    /// Bakes all light from this source, including unblocked paths and shadows.
    /// Do not add a second copy of this light on the same surface. Use one
    /// nonoverlapping UV layout per receiver. Rebuild when the light, water
    /// or receiver moves. The dielectric model uses ideal refraction, total
    /// internal reflection and colored absorption, with no diffuse bounces.
    ///
    /// Returns `None` for invalid projection, missing receiver or degenerate UVs.
    pub fn bake(
        &self,
        scene: &RayScene<'_>,
        source: &Camera,
        receiver: NodeId,
        irradiance: Rgb,
    ) -> Option<LightMap> {
        let height = source.ortho_height?;
        if !height.is_finite() || height <= 0. {
            return None;
        }
        let (scale, offset) = scene.receiver_bounds(receiver)?;
        let size = Vec2::new(self.width as f32, self.height as f32);
        let rays = source.rays(size.x / size.y);
        let pitch = height / size.y;
        let flux = irradiance.0.max(Vec3::ZERO) * (pitch * pitch / self.samples as f32);
        let density = (scale * size).element_product();
        let count = (self.width as usize).checked_mul(self.height as usize)?;
        let total = count.checked_mul(self.samples as usize)?;
        let mut image = Image {
            width: self.width as usize,
            height: self.height as usize,
            data: vec![Vec4::ZERO; count],
        };
        // Trace bounded batches in parallel. Deposit in source order so the
        // result is reproducible and scratch space is independent of samples.
        const BATCH: usize = 32768;
        let mut hits = vec![None; total.min(BATCH)];
        for start in (0..total).step_by(BATCH) {
            let block = &mut hits[..(total - start).min(BATCH)];
            block.par_iter_mut().enumerate().for_each(|(j, deposit)| {
                let i = start + j;
                let cell = i % count;
                let mut rng = Sampler::new(cell as u32, 0x4a71_03fb, (i / count) as u32);
                let jitter = if self.samples == 1 {
                    Vec2::splat(0.5)
                } else {
                    rng.pair()
                };
                let origin = Vec2::new((cell % image.width) as f32, (cell / image.width) as f32);
                let mut ray = rays.ray((origin + jitter) / size, Vec2::ZERO);
                if self.radius > 0. {
                    let (x, y) = basis(ray.direction);
                    let disk = rng.disk() * self.radius;
                    ray.direction = (ray.direction + x * disk.x + y * disk.y).normalize();
                }
                *deposit = scene.photon(ray, receiver, pitch, rng.channel());
            });
            for &(uv, through) in block.iter().flatten() {
                let coord = (uv * scale + offset) * size - Vec2::splat(0.5);
                deposit_flux(&mut image, coord, flux * through * density);
            }
        }
        Some(LightMap::from_image(image, scale, offset))
    }
}

fn deposit_flux(image: &mut Image, p: Vec2, flux: Vec3) {
    let cell = p.floor();
    let q = p - cell;
    for y in 0..2 {
        for x in 0..2 {
            let u = ((cell.x + x as f32) as usize).min(image.width - 1);
            let v = ((cell.y + y as f32) as usize).min(image.height - 1);
            let w = (1. - (x as f32 - q.x).abs()) * (1. - (y as f32 - q.y).abs());
            image.data[v * image.width + u] += (flux * w).extend(0.);
        }
    }
}

impl RayScene<'_> {
    fn receiver_bounds(&self, node: NodeId) -> Option<(Vec2, Vec2)> {
        let draw = self
            .world
            .draws
            .iter()
            .position(|d| d.node == node && d.has_uv)? as u32;
        let (mut min, mut max) = (Vec2::splat(f32::MAX), Vec2::splat(f32::MIN));
        let mut valid = false;
        for tri in self.world.tris.iter().filter(|t| t.draw == draw) {
            let [a, b, c] = tri.v.map(|i| self.world.streams.uv[i as usize]);
            if !a.is_finite() || !b.is_finite() || !c.is_finite() {
                return None;
            }
            valid |= (b - a).perp_dot(c - a) != 0.;
            min = min.min(a.min(b).min(c));
            max = max.max(a.max(b).max(c));
        }
        if !valid {
            return None;
        }
        let scale = (max - min).recip();
        Some((scale, -min * scale))
    }

    fn texel_density(&self, hit: &RayHit) -> f32 {
        let tri = self.world.tris[hit.triangle as usize];
        let [a, b, c] = tri.v.map(|i| self.world.streams.pos[i as usize]);
        let [u, v, w] = tri.v.map(|i| self.world.streams.uv[i as usize]);
        (v - u).perp_dot(w - u).abs() / (b - a).cross(c - a).length().max(1e-20)
    }

    fn photon(
        &self,
        mut ray: Ray,
        receiver: NodeId,
        pitch: f32,
        channel: usize,
    ) -> Option<(Vec2, Vec3)> {
        let mut media = Media::air();
        let mut weight = Vec3::ONE;
        let mut dispersed = false;
        let mut start = 0.;
        for _ in 0..24 {
            let hit = self.hit(ray)?;
            let draw = self.world.tris[hit.triangle as usize].draw;
            let mesh = &self.world.draws[draw as usize];
            let (absorption, eta) =
                media.segment(self, draw, hit.front_face, hit.distance - start, channel);
            weight *= absorption;
            if hit.node == receiver {
                return Some((hit.uv, weight * self.texel_density(&hit)));
            }
            start = hit.distance;
            ray.min = start.next_up();
            if !mesh.cast_shadow
                || mesh.material.blending == Blending::Additive
                || mesh.material.shading == Shading::ShadowCatcher
            {
                continue;
            }
            let surface = self.evaluate(&hit, -ray.direction, pitch);
            if eta <= 0. {
                weight *= Vec3::ONE.lerp(
                    surface.transmitted(surface.view.dot(surface.normal)),
                    surface.opacity,
                );
                if weight.max_element() <= 0. {
                    return None;
                }
                continue;
            }
            if !dispersed && self.volume(draw).is_some_and(|v| v.dispersion != 0.) {
                let mut mask = Vec3::ZERO;
                mask[channel] = 3.;
                weight *= mask;
                dispersed = true;
            }
            let n = surface.normal;
            let cosine = surface.view.dot(n).clamp(0., 1.);
            let (reflection, exit) = fresnel(eta, cosine);
            let direction = if reflection >= 1. {
                ray.direction.reflect(n)
            } else {
                weight *= 1. - reflection;
                if hit.front_face {
                    weight *= surface.base;
                }
                if !media.cross(draw, hit.front_face) {
                    return None;
                }
                ray.direction * eta + n * (eta * cosine - exit)
            };
            start = 0.;
            ray = secondary(
                hit.position,
                hit.geometric_normal,
                self.epsilon(hit.triangle),
                direction.normalize_or_zero(),
                f32::INFINITY,
            );
        }
        None
    }
}
