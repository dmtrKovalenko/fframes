//! Per-pixel geometry for reconstruction, depth compositing and motion.
//! A guide records the center ray. No color samples or history are retained.

use std::ops::Range;
use std::sync::Arc;

use glam::{Vec2, Vec3};
use rayon::prelude::*;

use crate::render::prepare::WorldTri;
use crate::{Blending, Camera, CameraRays, NodeId, Object, Ray, RayHit, Renderer, Rgb, Scene};

use super::bsdf::Surface;
use super::cpu::secondary;
use super::{Intersection, RayScene};

const NONE: u32 = u32::MAX;

/// The visible subject at a pixel, optionally seen in a reflector. Colors
/// and normals are compact guides for filtering. Use [`RayScene::hit`] for
/// full-precision attributes.
#[derive(Clone, Copy, Debug)]
pub struct SurfaceGuide {
    /// Axial depth in meters, including the virtual distance behind a mirror.
    /// Zero denotes the background.
    pub depth: f32,
    node: u32,
    mirror: u32,
    normal: u32,
    base: [u8; 3],
}

impl SurfaceGuide {
    const EMPTY: Self = Self {
        depth: 0.,
        node: NONE,
        mirror: NONE,
        normal: 0,
        base: [0; 3],
    };

    /// Node of the subject, or `None` for the background.
    pub fn node(self) -> Option<NodeId> {
        (self.node != NONE).then_some(NodeId(self.node))
    }

    /// Reflecting mesh, if this sample followed a reflection.
    pub fn reflector(self) -> Option<NodeId> {
        (self.mirror != NONE).then_some(NodeId(self.mirror))
    }

    /// World-space shading normal facing the incident ray, or zero on a miss.
    pub fn normal(self) -> Vec3 {
        if self.node == NONE {
            return Vec3::ZERO;
        }
        let channel = |shift: u32| ((self.normal >> shift) & 1023) as f32 * (2. / 1023.) - 1.;
        Vec3::new(channel(0), channel(10), channel(20)).normalize_or_zero()
    }

    /// Linear base reflectance, rounded through 8-bit sRGB.
    pub fn albedo(self) -> Rgb {
        Rgb::srgb8(self.base[0], self.base[1], self.base[2])
    }

    /// Squared distance in the encoded guide colors.
    pub(super) fn color_distance(self, other: Self) -> f32 {
        let rgb = |p: Self| Vec3::from_array(p.base.map(f32::from));
        rgb(self).distance_squared(rgb(other)) / (255. * 255.)
    }

    pub(super) fn same_subject(self, other: Self) -> bool {
        self.node == other.node && self.mirror == other.mirror
    }
}

/// A backward motion vector for a surface visible in both frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    /// Add this offset in pixels to the current pixel center to sample the
    /// previous frame. Positive X is right and positive Y is down.
    pub offset: Vec2,
    /// Expected axial depth at the previous position, in meters.
    pub depth: f32,
}

/// A row-major frame of geometry guides, independent of the source scene.
#[derive(Clone, Debug)]
pub struct GuideFrame {
    width: u32,
    height: u32,
    surfaces: Vec<SurfaceGuide>,
    motion: Vec<Motion>,
    focus: f32,
    blur: f32,
}

impl GuideFrame {
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }

    /// One guide per pixel, starting at the top left.
    pub fn surfaces(&self) -> &[SurfaceGuide] {
        &self.surfaces
    }

    /// Whether a previous pose was provided when capturing these guides.
    pub fn has_motion(&self) -> bool {
        !self.motion.is_empty()
    }

    /// A vector is available only if the previous view saw the same subject
    /// at its projected position. Occlusions and topology changes return `None`.
    pub fn motion(&self, x: u32, y: u32) -> Option<Motion> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let m = *self
            .motion
            .get(y as usize * self.width as usize + x as usize)?;
        (m.depth > 0.).then_some(m)
    }

    /// Signed circle of confusion in pixels. Negative is in front of focus.
    /// The background is at infinity.
    pub fn defocus(&self, surface: SurfaceGuide) -> f32 {
        if surface.depth > 0. {
            self.blur * (1. - self.focus / surface.depth)
        } else {
            self.blur
        }
    }
}

/// Captures one unjittered center ray per pixel using the CPU hierarchy.
/// Optional motion needs the previous pose and view explicitly, so different
/// video frames can render independently.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let mut scene = Scene::new();
/// let floor = scene.add(Node::mesh(Geometry::floor(4.,4.), Material::metal(Rgb::WHITE,0.)));
/// let camera = Camera::perspective(30.).at(0.,1.,2.);
/// let posed = RayScene::new(&scene);
/// let pass = Renderer::new(640,360).guide_pass().reflect(floor);
/// let guides = pass.capture(&posed, &camera, None);
/// ```
#[derive(Clone, Debug)]
pub struct GuidePass {
    width: u32,
    height: u32,
    mirrors: Vec<NodeId>,
}

impl Renderer {
    /// A geometry pass at this renderer's resolution.
    pub fn guide_pass(&self) -> GuidePass {
        GuidePass {
            width: self.width.max(1),
            height: self.height.max(1),
            mirrors: Vec::new(),
        }
    }
}

impl GuidePass {
    /// Follow one specular reflection at this mesh. A flat mirror gives
    /// exact virtual positions. For a curved surface the previous tangent
    /// plane supplies an estimate, checked against actual visibility.
    pub fn reflect(mut self, node: NodeId) -> Self {
        self.mirrors.push(node);
        self
    }

    /// Captures geometry and, when `previous` is supplied, backward motion.
    /// Both poses should be clones of the same scene with stable node IDs,
    /// vertex order and instance order. Pass `None` across a cut.
    pub fn capture(
        &self,
        scene: &RayScene<'_>,
        camera: &Camera,
        previous: Option<(&RayScene<'_>, &Camera)>,
    ) -> GuideFrame {
        let size = Vec2::new(self.width as f32, self.height as f32);
        let rays = camera.rays(size.x / size.y);
        let count = self.width as usize * self.height as usize;
        let mut surfaces = vec![SurfaceGuide::EMPTY; count];
        let mut motion = Vec::new();
        let center = |i: usize| {
            Vec2::new(
                (i % self.width as usize) as f32 + 0.5,
                (i / self.width as usize) as f32 + 0.5,
            )
        };
        let capture =
            |pixel: Vec2| self.observe(scene, rays.ray(pixel / size, Vec2::ZERO), &rays, size);
        if let Some((old, view)) = previous {
            let links = Links::new(scene, old);
            let past = view.rays(size.x / size.y);
            motion.resize(count, Motion::default());
            surfaces
                .par_iter_mut()
                .zip(motion.par_iter_mut())
                .enumerate()
                .for_each(|(i, (guide, m))| {
                    let pixel = center(i);
                    if let Some(observation) = capture(pixel) {
                        *guide = observation.guide;
                        if let Some(projected) =
                            self.reproject(&observation, &links, old, &past, size)
                        {
                            *m = Motion {
                                offset: projected.truncate() - pixel,
                                depth: projected.z,
                            };
                        }
                    }
                });
        } else {
            surfaces.par_iter_mut().enumerate().for_each(|(i, guide)| {
                if let Some(observation) = capture(center(i)) {
                    *guide = observation.guide;
                }
            });
        }
        let (focus, blur) = camera
            .focus
            .filter(|_| !rays.ortho && rays.radius > 0.)
            .map_or((0., 0.), |f| (f.distance, f.blur * size.y / 1080.));
        GuideFrame {
            width: self.width,
            height: self.height,
            surfaces,
            motion,
            focus,
            blur,
        }
    }

    /// The subject that `ray` sees, directly or in one of the mirrors.
    fn follow(
        &self,
        scene: &RayScene<'_>,
        ray: Ray,
        rays: &CameraRays,
        size: Vec2,
    ) -> Option<Subject> {
        let pitch = 2. * rays.half_size.y / size.y;
        let diameter = |t| if rays.ortho { pitch } else { t * pitch };
        let first = scene.visible(ray, diameter, 0.)?;
        if self.mirrors.contains(&first.hit.node) {
            let distance = first.hit.distance;
            let normal = first.surface(scene).normal;
            let out = secondary(
                first.hit.position,
                first.hit.geometric_normal,
                scene.epsilon(first.hit.triangle),
                ray.direction.reflect(normal),
                f32::INFINITY,
            );
            if let Some(second) = scene.visible(out, diameter, distance) {
                return Some(Subject {
                    distance: distance + second.hit.distance,
                    visible: second,
                    mirror: Some(first.hit),
                });
            }
        }
        Some(Subject {
            distance: first.hit.distance,
            visible: first,
            mirror: None,
        })
    }

    fn observe(
        &self,
        scene: &RayScene<'_>,
        ray: Ray,
        rays: &CameraRays,
        size: Vec2,
    ) -> Option<Observation> {
        let Subject {
            visible,
            mirror,
            distance,
        } = self.follow(scene, ray, rays, size)?;
        let hit = visible.hit;
        let surface = visible.surface(scene);
        let [x, y, z] = surface
            .normal
            .to_array()
            .map(|n| ((n * 0.5 + 0.5).clamp(0., 1.) * 1023.).round() as u32);
        let guide = SurfaceGuide {
            node: hit.node.0,
            mirror: mirror.map_or(NONE, |h| h.node.0),
            depth: distance * ray.direction.dot(rays.forward),
            normal: x | (y << 10) | (z << 20),
            base: Rgb(surface.base).to_srgb8(),
        };
        Some(Observation { guide, hit, mirror })
    }

    fn reproject(
        &self,
        obs: &Observation,
        links: &Links<'_>,
        old: &RayScene<'_>,
        past: &CameraRays,
        size: Vec2,
    ) -> Option<Vec3> {
        let target = links.map(&obs.hit, old)?.position;
        let mut virtual_point = target;
        if let Some(mirror) = &obs.mirror {
            let surface = links.map(mirror, old)?;
            let view = if past.ortho {
                -past.forward
            } else {
                (past.origin - surface.position).normalize_or_zero()
            };
            let n = old.evaluate(&surface, view, 0.).normal;
            virtual_point -= 2. * n * (target - surface.position).dot(n);
        }
        let relative = virtual_point - past.origin;
        let depth = relative.dot(past.forward);
        if depth <= 0. {
            return None;
        }
        let scale = if past.ortho { 1. } else { depth };
        let plane =
            Vec2::new(relative.dot(past.right), relative.dot(past.up)) / (scale * past.half_size);
        let uv = (plane + past.shift) * Vec2::new(0.5, -0.5) + Vec2::splat(0.5);
        if !uv.is_finite() || uv.min_element() < 0. || uv.max_element() >= 1. {
            return None;
        }
        // Only the hit decides visibility, so skip the material of the previous view.
        let check = self.follow(old, past.ray(uv, Vec2::ZERO), past, size)?;
        let footprint = 2. * past.half_size.y * scale / size.y;
        let threshold = (footprint * 0.5).max(depth * 1e-5);
        let seen = check.visible.hit;
        if obs.hit.node != seen.node
            || obs.mirror.map(|h| h.node) != check.mirror.map(|h| h.node)
            || seen.position.distance_squared(target) > threshold * threshold
        {
            return None;
        }
        Some((uv * size).extend(depth))
    }
}

struct Observation {
    guide: SurfaceGuide,
    hit: RayHit,
    mirror: Option<RayHit>,
}

/// A hit of a path through a camera pixel, before its guide is encoded.
struct Subject {
    visible: Visible,
    mirror: Option<RayHit>,
    /// Length of the path, including the part before the mirror.
    distance: f32,
}

/// The first surface that covers most of the light behind it.
struct Visible {
    hit: RayHit,
    view: Vec3,
    diameter: f32,
    /// Set if the opacity already needed the material.
    surface: Option<Surface>,
}

impl Visible {
    fn surface(&self, scene: &RayScene<'_>) -> Surface {
        self.surface
            .unwrap_or_else(|| scene.evaluate(&self.hit, self.view, self.diameter))
    }
}

impl RayScene<'_> {
    fn visible(&self, mut ray: Ray, diameter: impl Fn(f32) -> f32, start: f32) -> Option<Visible> {
        let mut remaining = 1.;
        for _ in 0..24 {
            let hit = self.hit(ray)?;
            let m = self.world.draws[self.world.tris[hit.triangle as usize].draw as usize].material;
            if m.blending != Blending::Additive {
                let mut visible = Visible {
                    hit,
                    view: -ray.direction,
                    diameter: diameter(start + hit.distance),
                    surface: None,
                };
                // Every other material has an opacity of one.
                if !m.is_blended() {
                    return Some(visible);
                }
                let surface = visible.surface(self);
                remaining *= 1. - surface.opacity;
                if remaining <= 0.5 {
                    visible.surface = Some(surface);
                    return Some(visible);
                }
            }
            ray.min = hit.distance.next_up();
        }
        None
    }
}

// Match draws by node ID instead of absolute triangle index. A different
// visible subtree earlier in the scene must not shift every later surface.
struct Links<'a> {
    pairs: Vec<Option<(u32, u32)>>,
    current: &'a [WorldTri],
}

impl<'a> Links<'a> {
    fn new(current: &'a RayScene<'_>, previous: &RayScene<'_>) -> Self {
        let spans = |scene: &RayScene<'_>| {
            let mut ranges = vec![0..0; scene.scene.nodes().count()];
            for (index, tri) in scene.world.tris.iter().enumerate() {
                let node = scene.world.draws[tri.draw as usize].node;
                let range: &mut Range<u32> = &mut ranges[node.index()];
                if range.start == range.end {
                    range.start = index as u32;
                }
                range.end = index as u32 + 1;
            }
            ranges
        };
        let here = spans(current);
        let there = spans(previous);
        let mut pairs = vec![None; here.len()];
        for (node, (a, b)) in here.into_iter().zip(there).enumerate() {
            if a.is_empty() || a.len() != b.len() {
                continue;
            }
            let id = NodeId(node as u32);
            if same_topology(current.scene, previous.scene, id) {
                pairs[node] = Some((a.start, b.start));
            }
        }
        Self {
            pairs,
            current: &current.world.tris,
        }
    }

    fn map(&self, hit: &RayHit, scene: &RayScene<'_>) -> Option<RayHit> {
        let (here, there) = self.pairs[hit.node.index()]?;
        let triangle = there + (hit.triangle - here);
        // prepare::push_mesh swaps the last two indices for a negative
        // determinant. Match that change independently for each instance.
        let a = self.current[hit.triangle as usize].v;
        let b = scene.world.tris[triangle as usize].v;
        let mut weights = hit.barycentric;
        if (a[1] < a[2]) != (b[1] < b[2]) {
            std::mem::swap(&mut weights.y, &mut weights.z);
        }
        Some(scene.surface(Intersection {
            triangle,
            distance: 0.,
            weights,
            front_face: hit.front_face,
        }))
    }
}

fn same_topology(a: &Scene, b: &Scene, node: NodeId) -> bool {
    let (Object::Mesh(x), Object::Mesh(y)) = (&a[node].object, &b[node].object) else {
        return false;
    };
    Arc::ptr_eq(&x.geometry, &y.geometry)
        || (x.geometry.positions.len() == y.geometry.positions.len()
            && x.geometry.indices == y.geometry.indices)
}
