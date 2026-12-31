//! One independent light path per sample. Tiles can be evaluated in any order.

use std::f32::consts::PI;

use glam::{Vec2, Vec3, Vec4};
use rayon::prelude::*;

use crate::render::prepare::LightKind;
use crate::{Background, Blending, Camera, LinearFrame, Ray, RayHit, Shading};

use super::bsdf::Surface;
use super::lights::share;
use super::optics::Media;
use super::sampling::{Sampler, basis};
use super::{PathTracer, RayScene};

impl PathTracer {
    pub(super) fn render_cpu(&self, scene: &RayScene<'_>, camera: &Camera) -> LinearFrame {
        let w = self.renderer.width.max(1);
        let h = self.renderer.height.max(1);
        let camera = camera.rays(w as f32 / h as f32);
        let size = Vec2::new(w as f32, h as f32);
        let step = 2. * camera.half_size.y / h as f32;
        let sensor = camera.half_size.normalize_or_zero();
        let cone = if camera.ortho {
            Vec2::new(step, 0.)
        } else {
            Vec2::new(0., step)
        };
        let mut data = vec![Vec4::ZERO; w as usize * h as usize];
        data.par_chunks_mut(128)
            .enumerate()
            .for_each(|(tile, pixels)| {
                for (local, pixel) in pixels.iter_mut().enumerate() {
                    let i = (tile * 128 + local) as u32;
                    let p = Vec2::new((i % w) as f32, (i / w) as f32);
                    let mut sum = Vec4::ZERO;
                    for index in 0..self.samples {
                        let mut rng = Sampler::new(i, self.seed, self.first.wrapping_add(index));
                        let jitter = rng.pair();
                        let uv = (p + if self.renderer.antialias {
                            jitter
                        } else {
                            Vec2::splat(0.5)
                        }) / size;
                        let pupil = self.aperture.sample(rng.pair());
                        let ray = camera.ray(uv, pupil);
                        let light = scene.radiance(ray, cone, &mut rng, self);
                        let field =
                            ((uv - Vec2::splat(0.5)) * Vec2::new(2., -2.) - camera.shift) * sensor;
                        sum += if camera.radius > 0. && self.aperture.clipped(pupil, field) {
                            Vec4::W * light.w
                        } else {
                            light
                        };
                    }
                    *pixel = sum / self.samples as f32;
                }
            });
        LinearFrame::from_rgba(w, h, data).expect("one pixel per camera sample location")
    }
}

/// Move the ray to its outgoing side, `epsilon` ([`RayScene::epsilon`]) off the surface.
pub(super) fn secondary(
    position: Vec3,
    face: Vec3,
    epsilon: f32,
    direction: Vec3,
    distance: f32,
) -> Ray {
    Ray {
        origin: position + face * epsilon.copysign(face.dot(direction)),
        direction,
        min: epsilon * 0.25,
        max: distance - epsilon,
    }
}

impl RayScene<'_> {
    /// Distance in meters that clears the rounding error of a position on this triangle.
    /// The position interpolates the corners, so the error grows with their coordinates:
    /// a hit near the origin on a wide floor needs the offset of the whole floor.
    pub(super) fn epsilon(&self, triangle: u32) -> f32 {
        let corners = self.world.tris[triangle as usize].v;
        let extent = corners.iter().fold(0.1_f32, |extent, &i| {
            extent.max(self.world.streams.pos[i as usize].abs().max_element())
        });
        8. * f32::EPSILON * extent
    }

    fn background(&self, direction: Vec3) -> Vec4 {
        match self.scene.background {
            Background::Transparent => Vec4::ZERO,
            Background::Color(c) => c.0.extend(1.),
            Background::Environment { blur } => {
                self.scene.environment.radiance(direction, blur).extend(1.)
            }
        }
    }

    fn lighting(
        &self,
        hit: &RayHit,
        surface: &Surface,
        receive_shadow: bool,
        rng: &mut Sampler,
        sun_radius: f32,
        can_bounce: bool,
    ) -> (Vec3, f32) {
        let mut irradiance = self.lights.ambient + surface.irradiance;
        let mut back = self.lights.ambient;
        if let Some((sky, ground)) = self.lights.hemisphere {
            let t = surface.normal.y * 0.5 + 0.5;
            irradiance += ground.lerp(sky, t);
            back += sky.lerp(ground, t);
        }
        let mut radiance = (surface.diffuse() * irradiance + surface.transmitted(1.) * back)
            * (surface.occlusion / PI);
        let mut visibility = 1.;
        for light in &self.lights.direct {
            let (mut l, incident, distance) = light.sample(hit.position);
            let strength = match light.kind {
                LightKind::Directional { shadow, .. } => {
                    shadow.map_or(0., |i| self.lights.shadow_casters[i].1.strength)
                }
                _ => 1.,
            };
            let strength = strength.clamp(0., 1.);
            let sun = matches!(light.kind, LightKind::Directional { .. });
            if sun_radius > 0. && sun && strength > 0. {
                let (x, y) = basis(l);
                let d = rng.disk() * sun_radius;
                l = (l + x * d.x + y * d.y).normalize();
            }
            if (surface.face.dot(l) <= 0. && surface.through == Vec3::ZERO)
                || incident.max_element() <= 0.
            {
                continue;
            }
            let filter = if receive_shadow && strength > 0. {
                let shadow = secondary(hit.position, surface.face, surface.epsilon, l, distance);
                Vec3::ONE.lerp(self.transmittance(shadow).0, strength)
            } else {
                Vec3::ONE
            };
            visibility *= filter.max_element();
            radiance += surface.direct(l, false) * incident * filter;
        }
        if let Some(light) = self.sample_emitter(hit.position, rng) {
            let l = light.direction;
            let response = surface.direct(l, true);
            if response.max_element() > 0. {
                let filter = if receive_shadow {
                    let mut shadow = secondary(
                        hit.position,
                        surface.face,
                        surface.epsilon,
                        l,
                        light.distance,
                    );
                    // Stop on the near side of the sampled face, even for
                    // grazing light or an origin displaced from the surface.
                    shadow.max -= (4. * shadow.min + 1e-6 * light.distance) / light.cosine;
                    self.transmittance(shadow).0
                } else {
                    Vec3::ONE
                };
                let alternative = if can_bounce { surface.density(l) } else { 0. };
                let balance = share(light.density, alternative);
                visibility *= filter.max_element();
                radiance += response * light.radiance * filter * (balance / light.density);
            }
        }
        (radiance, visibility)
    }

    fn radiance(
        &self,
        mut ray: Ray,
        mut cone: Vec2,
        rng: &mut Sampler,
        tracer: &PathTracer,
    ) -> Vec4 {
        let bounces = tracer.bounces;
        let mut scatter_pdf = 0.;
        let mut color = Vec3::ZERO;
        let mut weight = Vec3::ONE;
        let mut coverage = 0.;
        let mut depth = 0;
        let mut env_intensity = 1.;
        let mut media = Media::air();
        let mut dispersed = false;
        let channel = rng.channel();
        let mut last = 0.;
        // Each bounce may also cross transparent or additive layers. Bound
        // those crossings separately to avoid spending scattering bounces on them.
        for _ in 0..=bounces + 24 {
            let Some(hit) = self.hit(ray) else {
                if depth == 0 {
                    let bg = self.background(ray.direction);
                    color += weight * bg.truncate();
                    coverage += (1. - coverage) * bg.w;
                } else {
                    color +=
                        weight * self.scene.environment.radiance(ray.direction, 0.) * env_intensity;
                }
                break;
            };
            let tri = self.world.tris[hit.triangle as usize];
            let draw = &self.world.draws[tri.draw as usize];
            let m = draw.material;
            let diameter = cone.x + hit.distance * cone.y;
            let mut surface = self.evaluate(&hit, -ray.direction, diameter);
            let (filter, eta) =
                media.segment(self, tri.draw, hit.front_face, hit.distance - last, channel);
            last = hit.distance;
            weight *= filter;
            surface.eta = eta;
            let area_pdf = self.emitters.density[tri.draw as usize];
            if area_pdf > 0. && scatter_pdf > 0. {
                let cosine = hit.geometric_normal.dot(ray.direction).abs().max(1e-6);
                surface.emission *=
                    share(scatter_pdf, area_pdf * hit.distance * hit.distance / cosine);
            }
            let mut alpha = surface.opacity;
            let additive = m.blending == Blending::Additive;
            let mut scatter = false;
            let mut light = match m.shading {
                Shading::Unlit => surface.base + surface.emission,
                Shading::Normals => surface.normal * 0.5 + 0.5,
                Shading::ShadowCatcher => {
                    let (_, visibility) = self.lighting(
                        &hit,
                        &surface,
                        draw.receive_shadow,
                        rng,
                        tracer.sun_radius,
                        false,
                    );
                    alpha *= 1. - visibility;
                    Vec3::ZERO
                }
                Shading::Standard => {
                    // Stochastic coverage preserves the full indirect contribution
                    // of a partially covered surface without branching the path.
                    if !additive && alpha < 1. {
                        if rng.next() >= alpha {
                            ray.min = hit.distance.next_up();
                            continue;
                        }
                        alpha = 1.;
                    }
                    if eta > 0.
                        && !dispersed
                        && self.volume(tri.draw).is_some_and(|v| v.dispersion != 0.)
                    {
                        let mut mask = Vec3::ZERO;
                        mask[channel] = 3.;
                        weight *= mask;
                        dispersed = true;
                    }
                    scatter = !additive;
                    self.lighting(
                        &hit,
                        &surface,
                        draw.receive_shadow,
                        rng,
                        tracer.sun_radius,
                        scatter && depth < bounces,
                    )
                    .0 + surface.emission
                }
            };
            let mut transmission = 1.;
            if m.fog
                && m.shading != Shading::ShadowCatcher
                && let Some(fog) = self.scene.fog
            {
                let f = fog.factor(hit.distance);
                transmission = 1. - f;
                light = if additive {
                    light * transmission
                } else {
                    light.lerp(fog.color().0, f)
                };
            }
            color += weight * light * alpha;
            if !additive {
                if depth == 0 {
                    coverage += (1. - coverage) * alpha;
                }
                if !scatter {
                    weight *= 1. - alpha;
                }
            }
            if weight.max_element() <= 0. {
                break;
            }
            if !scatter {
                ray.min = hit.distance.next_up();
                continue;
            }
            if depth == bounces {
                break;
            }
            let Some(sample) = surface.scatter(rng, depth == 0) else {
                break;
            };
            let out = sample.out;
            scatter_pdf = if !sample.specular_only && !self.emitters.entries.is_empty() {
                surface.density(out)
            } else {
                0.
            };
            if eta > 0. && out.dot(surface.face) < 0. {
                if !media.cross(tri.draw, hit.front_face) {
                    break;
                }
                if hit.front_face {
                    weight *= surface.base;
                }
            }
            weight *= sample.weight * (transmission * surface.occlusion);
            if !weight.is_finite() || weight.max_element() <= 0. {
                break;
            }
            if depth >= 3 {
                let survival = weight.max_element().clamp(0.05, 0.95);
                if rng.next() >= survival {
                    break;
                }
                weight /= survival;
            }
            env_intensity = m.env_intensity;
            last = 0.;
            cone.x = diameter;
            ray = secondary(
                hit.position,
                surface.face,
                surface.epsilon,
                out,
                f32::INFINITY,
            );
            depth += 1;
        }
        color
            .clamp(Vec3::ZERO, Vec3::splat(30_000.))
            .extend(coverage)
    }
}
