//! Transmission through dielectric interfaces and their enclosed media.

use std::sync::Arc;

use glam::Vec3;

use crate::{Blending, Node, Ray, Rgb, Shading, Sheet, Texture};

use super::{Query, RayScene};

/// Optional light transport properties for the standard mesh material.
/// Attach these to a [`Node`] to keep a raster preview of the same mesh.
///
/// ```rust
/// use fframes::three_d::*;
///
/// // A 4 cm glass sphere. At 2 cm of travel the red channel loses half its light.
/// let bead = Node::mesh(Geometry::sphere(0.02, 40, 24),
///                       Material::standard(Rgb::WHITE).roughness(0.02))
///     .optics(Optics::glass(1.52).attenuation([0.5, 0.95, 0.9], 0.02));
/// ```
#[derive(Clone, Debug, Default)]
pub struct Optics {
    /// The path taken by light that crosses the surface.
    pub transmission: Transmission,
    /// Optional reverse print. Uses the mesh UVs in the same orientation as
    /// the front. Shadows and transmitted light include both sides.
    pub back_map: Option<Arc<Texture>>,
    /// Extra diffuse irradiance in the mesh UVs, such as a caustic bake.
    pub light_map: Option<crate::LightMap>,
    /// Strength of the brushed highlight from zero (isotropic) to one.
    pub anisotropy: f32,
    /// Direction of the wide axis of the highlight in radians from mesh +U.
    pub rotation: f32,
    /// Tint and strength of the grazing fiber reflection. Black disables it.
    pub sheen: Rgb,
    /// Roughness of the fiber reflection.
    pub sheen_roughness: f32,
}

/// Geometric model for transmitted light.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Transmission {
    /// Ordinary opaque material or alpha blending.
    #[default]
    Opaque,
    /// Closed dielectric volume. Use outward-facing, watertight triangles.
    Glass(Dielectric),
    /// Two sides of a single triangle, with diffuse transmission.
    Sheet(Sheet),
}

/// A transparent medium. Distances are measured in world space after scaling.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dielectric {
    /// Refractive index at green. Air is 1, water is about 1.333.
    pub ior: f32,
    /// Beer–Lambert absorption coefficients in inverse meters.
    pub absorption: Vec3,
    /// Difference between blue and red indices. Zero traces RGB together.
    pub dispersion: f32,
}

impl Optics {
    /// A solid dielectric. The base material sets surface roughness and tints
    /// the light on entry. Leave its opacity at one for a fully covered surface.
    pub fn glass(ior: f32) -> Self {
        Self {
            transmission: Transmission::Glass(Dielectric {
                ior: ior.clamp(1., 4.),
                absorption: Vec3::ZERO,
                dispersion: 0.,
            }),
            ..Self::default()
        }
    }

    /// Diffuse transmission and a separate reflectance for either side of
    /// a sheet. Pass a [`Sheet`] or compose [`crate::SheetLayer`]s first.
    pub fn sheet(sheet: impl Into<Sheet>) -> Self {
        Self {
            transmission: Transmission::Sheet(sheet.into()),
            ..Self::default()
        }
    }

    /// Sets the base color texture seen on the back face. By default both
    /// sides use the base material's map. The UVs follow the deformed mesh.
    pub fn back_map(mut self, map: impl Into<Arc<Texture>>) -> Self {
        self.back_map = Some(map.into());
        self
    }

    /// Stretches the GGX highlight in the tangent plane, as on brushed metal.
    /// The axis follows the UVs when a mesh bends. Angle is in radians.
    pub fn anisotropy(mut self, strength: f32, angle: f32) -> Self {
        self.anisotropy = strength.clamp(0., 1.);
        self.rotation = angle;
        self
    }

    /// Adds a grazing fiber lobe to a nonmetallic surface. Use a dim tint
    /// for paper or a stronger color for textiles.
    pub fn sheen(mut self, color: impl Into<Rgb>, roughness: f32) -> Self {
        self.sheen = Rgb(color.into().0.clamp(Vec3::ZERO, Vec3::ONE));
        self.sheen_roughness = roughness.clamp(0.07, 1.);
        self
    }

    /// A mutable dielectric, when the surface encloses a volume.
    pub fn volume_mut(&mut self) -> Option<&mut Dielectric> {
        match &mut self.transmission {
            Transmission::Glass(volume) => Some(volume),
            _ => None,
        }
    }

    /// Sets the linear fraction of light left after traveling `distance` meters
    /// in a glass volume. A nonpositive distance disables absorption.
    pub fn attenuation(mut self, color: impl Into<Rgb>, distance: f32) -> Self {
        if let Some(volume) = self.volume_mut() {
            let color = color.into().0.clamp(Vec3::splat(1e-12), Vec3::ONE);
            volume.absorption = if distance > 0. {
                -color.map(f32::ln) / distance
            } else {
                Vec3::ZERO
            };
        }
        self
    }

    /// Sets the difference between blue and red refractive indices for glass.
    /// Three wavelength samples approximate dispersion. Prefer a multiple of
    /// three samples per pixel to balance the color channels.
    pub fn dispersion(mut self, difference: f32) -> Self {
        if let Some(volume) = self.volume_mut() {
            volume.dispersion = difference.clamp(0., 1.);
        }
        self
    }
}

impl Node {
    /// Sets optical properties on a mesh. Both sides of a volume must be
    /// visible for a ray to enter and leave. Other node types ignore this.
    pub fn optics(mut self, optics: impl Into<Arc<Optics>>) -> Self {
        if let Some(mesh) = self.mesh_mut() {
            let optics = optics.into();
            if optics.transmission != Transmission::Opaque || optics.back_map.is_some() {
                mesh.material.side = crate::Side::Double;
            }
            self.optics = Some(optics);
        }
        self
    }

    /// Edits this instance's optical properties, copying shared data on write.
    pub fn optics_mut(&mut self) -> Option<&mut Optics> {
        self.optics.as_mut().map(Arc::make_mut)
    }
}

impl Dielectric {
    /// Linear fraction of incident light that survives a segment of this medium.
    pub fn transmittance(&self, distance: f32) -> Rgb {
        let absorption = self.absorption.max(Vec3::ZERO);
        Rgb((-absorption * distance.clamp(0., 1e30)).exp())
    }

    fn index(self, channel: usize) -> f32 {
        (self.ior + (channel as f32 - 1.) * 0.5 * self.dispersion).clamp(1., 4.)
    }
}

/// Power reflectance and the cosine on the transmitted side. A zero cosine
/// with full reflection denotes total internal reflection.
pub(super) fn fresnel(eta: f32, cosine: f32) -> (f32, f32) {
    let a = cosine.clamp(0., 1.);
    if eta == 1. {
        return (0., a);
    }
    let sin2 = eta * eta * (1. - a * a);
    if sin2 >= 1. {
        return (1., 0.);
    }
    let b = (1. - sin2).sqrt();
    let rs = (eta * a - b) / (eta * a + b);
    let rp = (a - eta * b) / (a + eta * b);
    (f32::midpoint(rs * rs, rp * rp), b)
}

const AIR: u32 = u32::MAX;

/// Four nested closed shells. Reflection leaves the medium unchanged.
pub(super) struct Media([u32; 4]);

impl Media {
    pub fn air() -> Self {
        Self([AIR; 4])
    }

    pub fn cross(&mut self, draw: u32, entering: bool) -> bool {
        let [a, b, c, d] = self.0;
        if entering {
            if d != AIR {
                return false;
            }
            self.0 = [draw, a, b, c];
        } else if a == draw {
            self.0 = [b, c, d, AIR];
        }
        true
    }

    pub fn segment(
        &self,
        scene: &RayScene<'_>,
        draw: u32,
        front: bool,
        distance: f32,
        channel: usize,
    ) -> (Vec3, f32) {
        let medium = |id| scene.volume(id);
        let surface = medium(draw);
        let current = medium(self.0[0]);
        // A camera can start inside a volume. Its first back face identifies it.
        let inside = if front { current } else { surface.or(current) };
        let filter = inside.map_or(Vec3::ONE, |v| v.transmittance(distance).0);
        let Some(glass) = surface else {
            return (filter, 0.);
        };
        let index = |id| medium(id).map_or(1., |v| v.index(channel));
        let eta = if front {
            index(self.0[0]) / glass.index(channel)
        } else {
            glass.index(channel)
                / index(if self.0[0] == draw {
                    self.0[1]
                } else {
                    self.0[0]
                })
        };
        (filter, eta)
    }
}

impl RayScene<'_> {
    pub(super) fn volume(&self, draw: u32) -> Option<Dielectric> {
        let draw = self.world.draws.get(draw as usize)?;
        if draw.material.shading != Shading::Standard {
            return None;
        }
        match self.scene[draw.node].optics.as_ref()?.transmission {
            Transmission::Glass(volume) => Some(volume),
            _ => None,
        }
    }

    /// Light that reaches the end of a straight shadow ray. Includes material
    /// opacity, interface reflection and absorption in up to four nested volumes.
    /// A straight segment estimates tinted shadows and does not focus caustics.
    /// The traversal stops after 24 crossings and treats any remainder as opaque.
    pub fn transmittance(&self, mut ray: Ray) -> Rgb {
        if !self.filtered_shadows {
            return if self.occluded(ray) {
                Rgb::BLACK
            } else {
                Rgb::WHITE
            };
        }
        let mut media = Media::air();
        let mut weight = Vec3::ONE;
        let mut last = ray.min;
        for _ in 0..24 {
            let Some(intersection) = self.trace(ray, Query::ClosestShadow) else {
                let (filter, _) = media.segment(self, AIR, true, ray.max - last, 1);
                return Rgb(weight * filter);
            };
            let draw = self.world.tris[intersection.triangle as usize].draw;
            if self.solid[draw as usize] {
                return Rgb::BLACK;
            }
            let hit = self.surface(intersection);
            let (filter, eta) = media.segment(self, draw, hit.front_face, hit.distance - last, 1);
            weight *= filter;
            last = hit.distance;
            ray.min = hit.distance.next_up();
            let m = self.world.draws[draw as usize].material;
            if m.blending == Blending::Additive || m.shading == Shading::ShadowCatcher {
                continue;
            }
            let s = self.evaluate(&hit, -ray.direction, 0.);
            let through = if eta > 0. {
                let (reflection, _) = fresnel(eta, s.normal.dot(s.view));
                if !media.cross(draw, hit.front_face) {
                    return Rgb::BLACK;
                }
                let tint = if hit.front_face { s.base } else { Vec3::ONE };
                tint * (1. - reflection)
            } else {
                s.transmitted(s.normal.dot(s.view))
            };
            weight *= Vec3::ONE.lerp(through, s.opacity);
            if weight.max_element() <= 0. {
                return Rgb::BLACK;
            }
        }
        Rgb::BLACK
    }
}
