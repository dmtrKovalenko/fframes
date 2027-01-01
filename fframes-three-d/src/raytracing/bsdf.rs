//! Material evaluation in linear light. The path sampler draws one of three
//! lobes and divides by that lobe's selection probability.

use std::f32::consts::PI;

use glam::{Vec2, Vec3, Vec4};

use crate::render::shade;
use crate::{RayHit, Texture};

use super::RayScene;
use super::optics::fresnel;
use super::sampling::{Sampler, basis};

/// Lobes below this width are sampled exclusively by scattering. Connecting a
/// random point on the light to a near-perfect mirror would miss the highlight.
const SMOOTH: f32 = 0.045;

pub(super) struct Scatter {
    pub out: Vec3,
    pub weight: Vec3,
    pub specular_only: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Surface {
    pub base: Vec3,
    pub through: Vec3,
    pub emission: Vec3,
    pub irradiance: Vec3,
    pub opacity: f32,
    pub occlusion: f32,
    pub face: Vec3,
    /// Offset of secondary rays, see [`RayScene::epsilon`].
    pub epsilon: f32,
    pub normal: Vec3,
    pub view: Vec3,
    /// Current index divided by the index on the opposite side, zero for opaque surfaces.
    pub eta: f32,
    tangent: Vec3,
    aspect: f32,
    sheen: Vec3,
    sheen_roughness: f32,
    metalness: f32,
    roughness: f32,
    coat: f32,
    coat_roughness: f32,
}

/// The footprint of the ray cone projected onto the triangle. The long axis
/// follows the viewing direction, projected onto the tangent plane.
struct Footprint {
    du: Vec3,
    dv: Vec3,
    dx: Vec2,
    dy: Vec2,
}

impl RayScene<'_> {
    fn footprint(&self, hit: &RayHit, view: Vec3, diameter: f32) -> Footprint {
        let s = &self.world.streams;
        let [a, b, c] = self.world.tris[hit.triangle as usize].v.map(|i| i as usize);
        let (e1, e2) = (s.pos[b] - s.pos[a], s.pos[c] - s.pos[a]);
        let (d1, d2) = (s.uv[b] - s.uv[a], s.uv[c] - s.uv[a]);
        let (du, dv) = shade::uv_directions(e1, e2, d1, d2);
        let n = hit.geometric_normal;
        let cross = e1.cross(e2);
        let scale = diameter / cross.length_squared().max(1e-30);
        let a = e2.cross(cross) * scale;
        let b = cross.cross(e1) * scale;
        let project = |v: Vec3| d1 * a.dot(v) + d2 * b.dot(v);
        let x = n.cross(view).try_normalize().unwrap_or_else(|| basis(n).0);
        let y = n.cross(x) / n.dot(view).abs().max(0.01);
        Footprint {
            du,
            dv,
            dx: project(x),
            dy: project(y),
        }
    }

    pub(super) fn evaluate(&self, hit: &RayHit, view: Vec3, diameter: f32) -> Surface {
        let tri = self.world.tris[hit.triangle as usize];
        let draw = &self.world.draws[tri.draw as usize];
        let m = draw.material;
        let optics = self.scene[draw.node].optics.as_deref();
        let reverse = optics.and_then(|o| o.back_map.as_deref());
        let light_map = optics.and_then(|o| o.light_map.as_ref());
        let strength = optics.map_or(0., |o| o.anisotropy.clamp(0., 1.));
        let textured = draw.has_uv
            && (m.map.is_some()
                || m.emissive_map.is_some()
                || m.metal_rough_map.is_some()
                || m.normal_map.is_some()
                || m.ao_map.is_some()
                || reverse.is_some()
                || light_map.is_some()
                || strength > 0.);
        let fp = textured.then(|| self.footprint(hit, view, diameter));
        let sample = |texture: Option<&Texture>| match (&fp, texture) {
            (Some(fp), Some(map)) => map.sample_grad(hit.uv, fp.dx, fp.dy),
            _ => Vec4::ONE,
        };
        let front = sample(m.map.as_deref());
        let back = reverse.map_or(front, |map| sample(Some(map)));
        let tint = m.color.0.extend(m.opacity) * hit.color;
        let base = tint * if hit.front_face { front } else { back };
        let mr = sample(m.metal_rough_map.as_deref());
        let metalness = (m.metalness * mr.z).clamp(0., 1.);
        let (pigment, through) =
            if let Some(crate::Transmission::Sheet(sheet)) = optics.map(|o| o.transmission) {
                let face = if hit.front_face {
                    sheet.front
                } else {
                    sheet.back
                };
                // Average optical density, so either direction sees the same filter.
                let inks = (front.truncate() * back.truncate())
                    .max(Vec3::ZERO)
                    .map(f32::sqrt);
                (
                    face.0,
                    sheet.through.0 * tint.truncate() * inks * (1. - metalness),
                )
            } else {
                (Vec3::ONE, Vec3::ZERO)
            };
        let face = if hit.front_face {
            hit.geometric_normal
        } else {
            -hit.geometric_normal
        };
        let mut normal = hit.normal;
        let mut variance = 0.;
        if let (Some(fp), Some(map)) = (&fp, m.normal_map.as_deref()) {
            let texel = sample(Some(map));
            normal = shade::bend(normal, fp.du, fp.dv, texel, m.normal_scale);
            // The average of unit normals shortens as their directions vary.
            // Keep this lost variance in the GGX width. Ignore quantization
            // of a single 8-bit normal and bound the filter at silhouettes.
            let mean = texel.truncate() * 2. - 1.;
            variance =
                ((0.986 - mean.length_squared()) * 0.3 * m.normal_scale.powi(2)).clamp(0., 0.04);
        }
        let filtered = |value: f32| {
            let r = value.clamp(0., 1.);
            if variance > 0. {
                (r.powi(4) + variance).min(1.).sqrt().sqrt()
            } else {
                r
            }
        };
        if normal.dot(face) < 0. {
            normal = -normal;
        }
        if normal.dot(view) <= 0. {
            normal = face;
        }
        let mut tangent = basis(normal).0;
        if strength > 0. {
            if let Some(fp) = &fp {
                tangent = (fp.du - normal * normal.dot(fp.du)).normalize_or(tangent);
            }
            let (sin, cos) = optics.map_or(0., |o| o.rotation).sin_cos();
            tangent = tangent * cos + normal.cross(tangent) * sin;
        }
        Surface {
            tangent,
            irradiance: fp
                .as_ref()
                .zip(light_map)
                .map_or(Vec3::ZERO, |(f, m)| m.filtered(hit.uv, f.dx, f.dy)),
            aspect: (1. - 0.9 * strength).sqrt(),
            sheen: optics.map_or(Vec3::ZERO, |o| o.sheen.0) * (1. - metalness),
            sheen_roughness: optics.map_or(1., |o| o.sheen_roughness.clamp(0.07, 1.)),
            epsilon: self.epsilon(hit.triangle),
            base: base.truncate() * pigment,
            through,
            emission: m.emissive.0
                * m.emissive_intensity
                * sample(m.emissive_map.as_deref()).truncate(),
            opacity: if m.is_blended() {
                base.w.clamp(0., 1.)
            } else {
                1.
            },
            occlusion: sample(m.ao_map.as_deref()).x,
            face,
            normal,
            view,
            eta: 0.,
            metalness,
            roughness: filtered(m.roughness * mr.y),
            coat: m.clearcoat.clamp(0., 1.),
            coat_roughness: filtered(m.clearcoat_roughness),
        }
    }
}

fn schlick(f0: Vec3, cosine: f32) -> Vec3 {
    f0.lerp(Vec3::ONE, (1. - cosine.clamp(0., 1.)).powi(5))
}

fn lobe(nh: f32, nl: f32, nv: f32, roughness: f32) -> f32 {
    let a = roughness.max(0.045).powi(2);
    shade::ggx(nh, a) * shade::smith_visibility(nl, nv, a)
}

impl Surface {
    pub fn diffuse(&self) -> Vec3 {
        if self.eta > 0. {
            return Vec3::ZERO;
        }
        self.base * (1. - self.metalness)
    }

    fn widths(&self, alpha: f32) -> Vec2 {
        Vec2::new(alpha / self.aspect, alpha * self.aspect)
    }

    fn slope(&self, direction: Vec3, widths: Vec2) -> Vec2 {
        let x = self.tangent;
        let y = self.normal.cross(x);
        Vec2::new(x.dot(direction), y.dot(direction)) * widths
    }

    fn masking_ratio(&self, light: Vec3, widths: Vec2) -> f32 {
        // Smith G2 / G1 after cancelling the visible normal density.
        let g = |v: Vec3| {
            let cosine = v.dot(self.normal).abs().max(1e-5);
            (1. + self.slope(v, widths).length_squared() / (cosine * cosine)).sqrt()
        };
        let gv = g(self.view);
        (1. + gv) / (gv + g(light))
    }

    fn specular(&self, h: Vec3, light: Vec3, nh: f32, nl: f32, nv: f32) -> f32 {
        if self.aspect == 1. {
            return lobe(nh, nl, nv, self.roughness);
        }
        let widths = self.widths(self.roughness.max(0.045).powi(2));
        let v = (self.slope(self.view, widths).length_squared() + nv * nv).sqrt();
        let l = (self.slope(light, widths).length_squared() + nl * nl).sqrt();
        let area = self.slope(h, widths.recip()).length_squared() + nh * nh;
        let d = 1. / (PI * widths.x * widths.y * area * area);
        d * 0.5 / (nl * v + nv * l).max(1e-6)
    }

    /// Charlie normal distribution with Neubelt visibility. A separate
    /// color lets a dark substrate catch light along its fibers.
    fn fibers(&self, nh: f32, nl: f32, nv: f32) -> Vec3 {
        if self.sheen == Vec3::ZERO {
            return Vec3::ZERO;
        }
        let inverse = 1. / self.sheen_roughness.powi(2);
        let distribution = (2. + inverse) * (1. - nh * nh).max(0.).powf(0.5 * inverse) / (2. * PI);
        self.sheen * (distribution / (4. * (nl + nv - nl * nv)).max(1e-5))
    }

    fn fresnel(&self, cosine: f32) -> Vec3 {
        schlick(Vec3::splat(0.04).lerp(self.base, self.metalness), cosine)
    }

    fn coat_fresnel(&self, cosine: f32) -> f32 {
        self.coat * (0.04 + 0.96 * (1. - cosine.clamp(0., 1.)).powi(5))
    }

    /// A symmetric Fresnel loss at the two faces of a thin sheet.
    pub fn transmitted(&self, cosine: f32) -> Vec3 {
        let loss = |c: f32| 0.96 * (1. - (1. - c.clamp(0., 1.)).powi(5));
        self.through * (loss(cosine) * loss(self.normal.dot(self.view))).sqrt()
    }

    /// Direct illumination, including the projected area of the surface.
    pub fn direct(&self, light: Vec3, area: bool) -> Vec3 {
        let n = self.normal;
        let nl = n.dot(light);
        if nl < 0. && self.face.dot(light) < 0. {
            return self.transmitted(-nl) * (-nl / PI);
        }
        if nl <= 0. || self.face.dot(light) <= 0. {
            return Vec3::ZERO;
        }
        let nv = n.dot(self.view).max(1e-5);
        let h = (light + self.view).normalize_or(n);
        let nh = n.dot(h).clamp(0., 1.);
        let vh = self.view.dot(h);
        let specular = if area && self.roughness < SMOOTH {
            0.
        } else {
            self.specular(h, light, nh, nl, nv)
        };
        if self.eta > 0. {
            return Vec3::splat(fresnel(self.eta, vh).0 * specular * nl);
        }
        let f = self.fresnel(vh);
        let coat = self.coat_fresnel(vh);
        let base = self.diffuse() * (Vec3::ONE - f) / PI + f * specular + self.fibers(nh, nl, nv);
        let top = if area && self.coat_roughness < SMOOTH {
            0.
        } else {
            coat * lobe(nh, nl, nv, self.coat_roughness)
        };
        (base * (1. - coat) + Vec3::splat(top)) * nl
    }

    fn specular_chance(&self, nv: f32) -> f32 {
        let f = self.fresnel(nv);
        let spec = f.max_element();
        let diffuse = (self.diffuse() * (Vec3::ONE - f) + self.sheen).max_element();
        spec / (spec + diffuse).max(1e-6)
    }

    /// Solid-angle density of the continuous scattering lobes for the power
    /// heuristic. The Jacobian of reflection cancels the view/half cosine.
    pub fn density(&self, light: Vec3) -> f32 {
        let nl = self.normal.dot(light);
        let transmission = if self.through.max_element() > 0. {
            self.through.max_element().clamp(0.05, 0.95)
        } else {
            0.
        };
        if nl <= 0. {
            return transmission * (-nl / PI);
        }
        let nv = self.normal.dot(self.view).max(1e-5);
        let h = (self.view + light).normalize_or(self.normal);
        let nh = self.normal.dot(h);
        let ggx = |roughness: f32, widths: Vec2| {
            if roughness < SMOOTH {
                return 0.;
            }
            let area = self.slope(h, widths.recip()).length_squared() + nh * nh;
            let v = (self.slope(self.view, widths).length_squared() + nv * nv).sqrt();
            0.5 / (PI * widths.x * widths.y * area * area * (nv + v))
        };
        let base = ggx(self.roughness, self.widths(self.roughness.powi(2)));
        if self.eta > 0. {
            return fresnel(self.eta, self.view.dot(h)).0 * base;
        }
        let coat = self.coat_fresnel(nv);
        let p = self.specular_chance(nv);
        let mut pdf = (1. - coat) * ((1. - p) * nl / PI + p * base);
        if coat > 0. {
            pdf += coat
                * ggx(
                    self.coat_roughness,
                    Vec2::splat(self.coat_roughness.powi(2)),
                );
        }
        pdf * (1. - transmission)
    }

    /// A rough dielectric samples a visible microfacet, then chooses specular
    /// reflection or Snell refraction by the unpolarized Fresnel probability.
    fn glass(&self, rng: &mut Sampler, primary: bool) -> Option<Scatter> {
        let n = self.normal;
        let v = self.view;
        let nv = n.dot(v).max(1e-5);
        let (x, y) = (self.tangent, n.cross(self.tangent));
        let widths = self.widths(self.roughness * self.roughness);
        let h = visible_normal(Vec3::new(v.dot(x), v.dot(y), nv), widths, rng.disk());
        let half = x * h.x + y * h.y + n * h.z;
        let cosine = v.dot(half).clamp(0., 1.);
        let (probability, transmitted) = fresnel(self.eta, cosine);
        let reflect = rng.choice(primary) < probability;
        let (out, scale) = if reflect {
            ((-v).reflect(half), 1.)
        } else {
            (
                -v * self.eta + half * (self.eta * cosine - transmitted),
                self.eta * self.eta,
            )
        };
        if reflect != (out.dot(self.face) > 0.) || reflect != (out.dot(n) > 0.) {
            return None;
        }
        let weight = scale * self.masking_ratio(out, widths);
        Some(Scatter {
            out: out.normalize_or(-v),
            weight: Vec3::splat(weight),
            specular_only: !reflect || self.roughness < SMOOTH,
        })
    }

    /// Draws a direction and returns the corresponding radiance multiplier.
    pub fn scatter(&self, rng: &mut Sampler, primary: bool) -> Option<Scatter> {
        if self.eta > 0. {
            return self.glass(rng, primary);
        }
        if self.through.max_element() > 0. {
            let p = self.through.max_element().clamp(0.05, 0.95);
            if rng.choice(primary) < p {
                let sample = rng.disk();
                let cosine = (1. - sample.length_squared()).max(0.).sqrt();
                let (x, y) = basis(self.normal);
                let out = x * sample.x + y * sample.y - self.normal * cosine;
                return (out.dot(self.face) < 0.).then_some(Scatter {
                    out,
                    weight: self.transmitted(cosine) / p,
                    specular_only: false,
                });
            }
            let mut sample = self.reflection(rng)?;
            sample.weight /= 1. - p;
            return Some(sample);
        }
        self.reflection(rng)
    }

    fn reflection(&self, rng: &mut Sampler) -> Option<Scatter> {
        let n = self.normal;
        let v = self.view;
        let nv = n.dot(v).max(1e-5);
        let coat = self.coat_fresnel(nv);
        let p = self.specular_chance(nv);
        let selection = rng.next();
        let disk = rng.disk();
        let (x, y) = (self.tangent, n.cross(self.tangent));
        let is_coat = selection < coat;
        let is_specular = selection < coat + (1. - coat) * p;
        let (out, weight, specular_only) = if is_coat || is_specular {
            let roughness = if is_coat {
                self.coat_roughness
            } else {
                self.roughness
            };
            let a = roughness * roughness;
            let widths = if is_coat {
                Vec2::splat(a)
            } else {
                self.widths(a)
            };
            let local = Vec3::new(v.dot(x), v.dot(y), nv);
            let h = visible_normal(local, widths, disk);
            let half = x * h.x + y * h.y + n * h.z;
            let out = (-v).reflect(half);
            let nl = n.dot(out);
            if nl <= 0. {
                return None;
            }
            let vh = v.dot(half);
            let fc = self.coat_fresnel(vh);
            let scale = if is_coat {
                Vec3::splat(fc / coat)
            } else {
                self.fresnel(vh) * ((1. - fc) / ((1. - coat) * p))
            };
            (
                out,
                scale * self.masking_ratio(out, widths),
                roughness < SMOOTH,
            )
        } else {
            let z = (1. - disk.length_squared()).max(0.).sqrt();
            let out = x * disk.x + y * disk.y + n * z;
            let half = (v + out).normalize_or(n);
            let vh = v.dot(half);
            let scale = (1. - self.coat_fresnel(vh)) / ((1. - coat) * (1. - p));
            let fiber = self.fibers(n.dot(half), z, nv);
            (
                out,
                (self.diffuse() * (Vec3::ONE - self.fresnel(vh)) + fiber * PI) * scale,
                false,
            )
        };
        (out.dot(self.face) > 0. && weight.is_finite()).then_some(Scatter {
            out,
            weight,
            specular_only,
        })
    }
}

/// GGX visible normal sampling in the stretched tangent frame (Heitz, 2018).
fn visible_normal(v: Vec3, widths: Vec2, disk: Vec2) -> Vec3 {
    if widths == Vec2::ZERO {
        return Vec3::Z;
    }
    let stretch = widths.extend(1.);
    let view = (v * stretch).normalize();
    let t = Vec3::new(-view.y, view.x, 0.).normalize_or(Vec3::X);
    let side = view.cross(t);
    let blend = f32::midpoint(1., view.z);
    let y = (1. - blend) * (1. - disk.x * disk.x).max(0.).sqrt() + blend * disk.y;
    let z = (1. - disk.x * disk.x - y * y).max(0.).sqrt();
    let h = t * disk.x + side * y + view * z;
    (stretch * Vec3::new(h.x, h.y, h.z.max(0.))).normalize_or(Vec3::Z)
}
