#![doc = include_str!("README.md")]

mod bsdf;
mod bvh;
mod caustics;
mod cpu;
mod denoise;
mod error;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod gpu;
mod guides;
mod lights;
mod optics;
mod sampling;
mod sheet;
mod tracer;

pub use caustics::{CausticPass, LightMap};
pub use denoise::Denoiser;
pub use error::TraceError;
pub use guides::{GuideFrame, GuidePass, Motion, SurfaceGuide};
pub use optics::{Dielectric, Optics, Transmission};
pub use sheet::{Sheet, SheetLayer, Spectrum};
pub use tracer::{PathTracer, TraceBackend, TraceDevice};

use std::sync::OnceLock;

use glam::{Vec2, Vec3, Vec3A, Vec4};

use crate::render::prepare::{self, Lights, World};
use crate::{Aabb, Material, NodeId, Ray, Scene, Shading, Side};

use bvh::Bvh;

/// An intersection in world space. The node ID belongs to the source scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub node: NodeId,
    /// Index in the posed triangle stream, before spatial sorting. It is stable
    /// across poses with the same visible meshes, instances and topology.
    pub triangle: u32,
    /// Distance along the ray in meters.
    pub distance: f32,
    pub position: Vec3,
    /// Unit normal of the front side, given by the triangle winding.
    pub geometric_normal: Vec3,
    /// Interpolated front-side normal before applying a normal map.
    pub normal: Vec3,
    /// True when the ray approached the front side of the surface.
    pub front_face: bool,
    /// Weights of the three corners in winding order.
    pub barycentric: Vec3,
    /// Mesh texture coordinates before the texture's scale or offset.
    pub uv: Vec2,
    /// Linear vertex color including the instance tint.
    pub color: Vec4,
}

/// A read-only snapshot of mesh geometry at one moment. Build once for a pose,
/// then reuse it for all cameras, samples and threads. Particles have no mesh.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let mut scene = Scene::new();
/// let id = scene.add(Node::mesh(Geometry::plane(1., 1.), Material::standard(0xeeeeee)));
/// let rays = Camera::perspective(40.).at(0., 0., 2.).rays(16. / 9.);
/// let ray = rays.ray(vec2(0.5, 0.5), Vec2::ZERO);
/// let posed = RayScene::new(&scene);
/// assert_eq!(posed.hit(ray).unwrap().node, id);
/// ```
pub struct RayScene<'s> {
    scene: &'s Scene,
    lights: Lights,
    emitters: lights::Emitters,
    filtered_shadows: bool,
    /// For each draw, whether it stops all light, see [`blocks_light`].
    solid: Vec<bool>,
    world: World<'s>,
    bvh: OnceLock<Bvh>,
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    compute: OnceLock<Result<gpu::Uploaded, TraceError>>,
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    native: OnceLock<Result<gpu::Uploaded, TraceError>>,
}

impl<'s> RayScene<'s> {
    /// Prepares world-space triangles. Each backend builds its acceleration
    /// structure on first use. Native ray queries never need the CPU hierarchy.
    pub fn new(scene: &'s Scene) -> Self {
        let (world, lights) = prepare::build_world(scene);
        let solid: Vec<_> = (world.draws.iter())
            .map(|d| blocks_light(d.material, scene[d.node].optics.as_deref()))
            .collect();
        let filtered_shadows = (world.draws.iter().zip(&solid)).any(|(d, s)| d.cast_shadow && !s);
        Self {
            emitters: lights::Emitters::new(&world),
            filtered_shadows,
            solid,
            scene,
            lights,
            world,
            bvh: OnceLock::new(),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            compute: OnceLock::new(),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            native: OnceLock::new(),
        }
    }

    fn hierarchy(&self) -> &Bvh {
        self.bvh.get_or_init(|| Bvh::build(&self.world))
    }

    /// Closest geometric hit in the inclusive interval of `ray`. Respects
    /// material sides. Textures, opacity and shadow settings do not affect picking.
    pub fn hit(&self, ray: Ray) -> Option<RayHit> {
        let intersection = self.trace(ray, Query::Closest)?;
        Some(self.surface(intersection))
    }

    /// Whether a shadow-casting mesh intersects the ray segment. This geometric
    /// test treats even a transparent surface as a blocker. For filtered light
    /// through transparent blockers, use [`Self::transmittance`].
    pub fn occluded(&self, ray: Ray) -> bool {
        self.trace(ray, Query::AnyShadow).is_some()
    }

    fn surface(&self, hit: Intersection) -> RayHit {
        let tri = self.world.tris[hit.triangle as usize];
        let draw = &self.world.draws[tri.draw as usize];
        let [a, b, c] = tri.v.map(|i| i as usize);
        let s = &self.world.streams;
        let geometric_normal = (s.pos[b] - s.pos[a])
            .cross(s.pos[c] - s.pos[a])
            .normalize_or_zero();
        let Vec3 { x, y, z } = hit.weights;
        let normal = if draw.material.flat_shading {
            geometric_normal
        } else {
            (x * s.nrm[a] + y * s.nrm[b] + z * s.nrm[c]).normalize_or(geometric_normal)
        };
        RayHit {
            node: draw.node,
            triangle: hit.triangle,
            distance: hit.distance,
            // Reconstruct on the triangle. Subtracting two long, nearly equal
            // camera vectors can put an outgoing ray on the wrong side of a sheet.
            position: x * s.pos[a] + y * s.pos[b] + z * s.pos[c],
            geometric_normal,
            normal,
            front_face: hit.front_face,
            barycentric: hit.weights,
            uv: x * s.uv[a] + y * s.uv[b] + z * s.uv[c],
            color: x * s.col[a] + y * s.col[b] + z * s.col[c],
        }
    }

    fn trace(&self, mut ray: Ray, query: Query) -> Option<Intersection> {
        if !(ray.origin.is_finite()
            && ray.direction.is_finite()
            && ray.direction != Vec3::ZERO
            && ray.min.is_finite()
            && ray.min >= 0.0
            && ray.min <= ray.max)
        {
            return None;
        }
        let projection = Projection::new(ray.direction);
        let origin = Vec3A::from(ray.origin);
        let inverse = Vec3A::from(ray.direction).recip();
        let parallel = !inverse.is_finite();
        let mut closest = None;
        let mut index = 0;
        let hierarchy = self.hierarchy();
        while let Some(node) = hierarchy.nodes.get(index) {
            let inside = if parallel {
                intersects_parallel(ray, Vec3::from(inverse), node.bounds)
            } else {
                let a = (Vec3A::from(node.bounds.min) - origin) * inverse;
                let b = (Vec3A::from(node.bounds.max) - origin) * inverse;
                let far = a.max(b).min_element() * SLAB_ERROR;
                a.min(b).max_element().max(ray.min) <= far.min(ray.max)
            };
            if node.first == u32::MAX && !inside {
                index = node.end as usize;
                continue;
            }
            index += 1;
            if !inside || node.first == u32::MAX {
                continue;
            }
            for &triangle in &hierarchy.order[node.first as usize..node.end as usize] {
                let tri = self.world.tris[triangle as usize];
                let draw = &self.world.draws[tri.draw as usize];
                if query != Query::Closest && !draw.cast_shadow {
                    continue;
                }
                let [a, b, c] = tri.v;
                let pos = &self.world.streams.pos;
                let points = [pos[a as usize], pos[b as usize], pos[c as usize]];
                // Both sides cast shadows, as in the shadow map of the rasterizer.
                let side = if query == Query::Closest {
                    draw.material.side
                } else {
                    Side::Double
                };
                if let Some(hit) = projection.intersect(ray, points, side, triangle) {
                    // No light passes a solid surface, whatever is in front of it.
                    if query == Query::AnyShadow
                        || (query == Query::ClosestShadow && self.solid[tri.draw as usize])
                    {
                        return Some(hit);
                    }
                    ray.max = hit.distance;
                    closest = Some(hit);
                }
            }
        }
        closest
    }
}

/// Whether no light passes through the surface, so that a shadow ray can stop at any hit
/// without its material.
fn blocks_light(material: &Material, optics: Option<&Optics>) -> bool {
    !material.is_blended()
        && material.shading != Shading::ShadowCatcher
        && optics.is_none_or(|o| o.transmission == Transmission::Opaque)
}

/// Widens the far side of a box by the rounding of the slab test, so that a grazing ray
/// does not miss a triangle on the edge of its box.
const SLAB_ERROR: f32 = 1. + 4. * f32::EPSILON;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Query {
    Closest,
    AnyShadow,
    /// The closest caster, or any solid one on the ray.
    ClosestShadow,
}

#[derive(Clone, Copy)]
struct Intersection {
    triangle: u32,
    distance: f32,
    weights: Vec3,
    front_face: bool,
}

#[inline]
fn intersects_parallel(ray: Ray, inverse: Vec3, bounds: Aabb) -> bool {
    // A parallel ray can lie on the face of a box. Avoid 0 * infinity there.
    let (mut near, mut far) = (ray.min, ray.max);
    for axis in 0..3 {
        if inverse[axis].is_finite() {
            let a = (bounds.min[axis] - ray.origin[axis]) * inverse[axis];
            let b = (bounds.max[axis] - ray.origin[axis]) * inverse[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b) * SLAB_ERROR);
        } else if ray.origin[axis] < bounds.min[axis] || ray.origin[axis] > bounds.max[axis] {
            return false;
        }
    }
    near <= far
}

/// Shear along the dominant ray axis. Adjacent faces use the same projected
/// endpoints for a shared edge, including on thin sheets viewed at a low angle.
struct Projection {
    x: usize,
    y: usize,
    z: usize,
    shear: Vec2,
    scale: f32,
}

impl Projection {
    fn new(direction: Vec3) -> Self {
        let z = direction.abs().max_position();
        let x = (z + 1) % 3;
        let y = (z + 2) % 3;
        let scale = direction[z].recip();
        Self {
            x,
            y,
            z,
            shear: Vec2::new(direction[x], direction[y]) * scale,
            scale,
        }
    }

    #[inline]
    fn intersect(
        &self,
        ray: Ray,
        points: [Vec3; 3],
        side: Side,
        triangle: u32,
    ) -> Option<Intersection> {
        let project = |v: Vec3| Vec2::new(v[self.x], v[self.y]) - self.shear * v[self.z];
        let p = points[0] - ray.origin;
        let q = points[1] - ray.origin;
        let r = points[2] - ray.origin;
        let (a, b, c) = (project(p), project(q), project(r));
        let edges = Vec3::new(b.perp_dot(c), c.perp_dot(a), a.perp_dot(b));
        if edges.min_element() < 0.0 && edges.max_element() > 0.0 {
            return None;
        }
        let det = edges.element_sum();
        let front_face = det * self.scale < 0.;
        if det == 0. || (front_face && side == Side::Back) || (!front_face && side == Side::Front) {
            return None;
        }
        let weights = edges / det;
        let distance = weights.dot(Vec3::new(p[self.z], q[self.z], r[self.z])) * self.scale;
        (distance.is_finite() && distance >= ray.min && distance <= ray.max).then_some(
            Intersection {
                triangle,
                distance,
                weights,
                front_face,
            },
        )
    }
}
