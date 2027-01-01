//! GPU records. Keep fields in the order of the structs in `types.wgsl`.
//! Four-word rows keep the same offsets in Rust, Metal and SPIR-V.

use std::collections::HashMap;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::Vec3;

use crate::render::prepare::{Draw, LightInfo, LightKind};
use crate::{Background, Blending, Camera, Environment, Fog, Shading, Side, Texture};

use super::atlas::{Source, Texels};
use super::{PathTracer, RayScene};

const NONE: u32 = u32::MAX;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Config {
    pub size: [u32; 4],
    pub pass: [u32; 4],
    pub counts: [u32; 4],
    options: [u32; 4],
    origin: [f32; 4],
    forward: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    frame: [f32; 4],
    aperture: [f32; 4],
    pub lens: [f32; 4],
    background: [f32; 4],
    ambient: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    zenith: [f32; 4],
    horizon: [f32; 4],
    floor: [f32; 4],
    environment: [f32; 4],
    fog_color: [f32; 4],
    fog: [f32; 4],
}

impl Config {
    pub fn for_view(mut self, tracer: &PathTracer, camera: &Camera) -> Self {
        let w = tracer.renderer.width.max(1);
        let h = tracer.renderer.height.max(1);
        let rays = camera.rays(w as f32 / h as f32);
        self.size = [w, h, 0, 0];
        self.options[3] = tracer.sun_radius.to_bits();
        self.pass = [tracer.first, tracer.samples, tracer.bounces, tracer.seed];
        self.origin = rays.origin.extend(f32::from(rays.ortho)).to_array();
        self.forward = rays.forward.extend(rays.radius).to_array();
        self.right = rays.right.extend(rays.focus).to_array();
        self.up = rays
            .up
            .extend(f32::from(tracer.renderer.antialias))
            .to_array();
        self.frame = [
            rays.half_size.x,
            rays.half_size.y,
            rays.shift.x,
            rays.shift.y,
        ];
        let iris = tracer.aperture;
        self.aperture = [
            f32::from(iris.blades),
            iris.angle,
            iris.aspect,
            iris.vignetting,
        ];
        self.lens = [
            rays.clip.x,
            rays.clip.y,
            2. * rays.half_size.y / h as f32,
            0.,
        ];
        self
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    pub pos_u: [f32; 4],
    normal_v: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Node {
    low: [f32; 3],
    first: u32,
    high: [f32; 3],
    end: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Material {
    base: [f32; 4],
    emission: [f32; 4],
    surface: [f32; 4],
    state: [u32; 4],
    maps: [u32; 4],
    factors: [f32; 4],
    sheen: [f32; 4],
    glass: [f32; 4],
    front: [f32; 3],
    back_map: u32,
    back: [f32; 3],
    light_map: u32,
    through: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Light {
    color: [f32; 4],
    position: [f32; 4],
    direction: [f32; 4],
    params: [f32; 4],
    axis: [f32; 4],
}

impl Light {
    fn new(light: &LightInfo, shadows: &[(Vec3, crate::Shadow)]) -> Self {
        let mut result = Self::zeroed();
        let kind = match light.kind {
            LightKind::Directional { direction, shadow } => {
                result.direction = direction
                    .extend(shadow.map_or(0., |i| shadows[i].1.strength.clamp(0., 1.)))
                    .to_array();
                0.
            }
            LightKind::Point {
                position,
                distance,
                decay,
            } => {
                result.position = position.extend(distance).to_array();
                result.params[0] = decay;
                1.
            }
            LightKind::Spot {
                position,
                direction,
                distance,
                decay,
                cos_outer,
                cos_inner,
            } => {
                result.position = position.extend(distance).to_array();
                result.direction = direction.extend(1.).to_array();
                result.params = [decay, cos_outer, cos_inner, 0.];
                2.
            }
        };
        result.color = light.color.extend(kind).to_array();
        result
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Level {
    info: [u32; 4],
    transform: [f32; 4],
}

/// Each distinct mip chain is stored once. Clones with independent UV transforms
/// share the texel range and get their own set of level descriptors.
struct Atlas {
    levels: Vec<Level>,
    texels: Texels,
    chains: HashMap<usize, u32>,
    textures: HashMap<usize, u32>,
}

impl Atlas {
    fn new() -> Self {
        Self {
            levels: Vec::new(),
            texels: Texels::new(),
            chains: HashMap::new(),
            textures: HashMap::new(),
        }
    }

    fn texture(&mut self, texture: Option<&Arc<Texture>>) -> u32 {
        let Some(t) = texture else { return NONE };
        let id = Arc::as_ptr(t) as usize;
        if let Some(&index) = self.textures.get(&id) {
            return index;
        }
        let index = self.levels.len() as u32;
        self.textures.insert(id, index);
        let key = Arc::as_ptr(t.shared_levels()) as usize;
        let previous = self.chains.get(&key);
        let mut offset = previous.copied().unwrap_or(self.texels.len as u32);
        if previous.is_none() {
            self.texels.sources.push(Source::Rgba(t.clone()));
        }
        let transform = [t.repeat.x, t.repeat.y, t.offset.x, t.offset.y];
        let count = t.levels().count() as u32;
        for (w, h, rgba) in t.levels() {
            self.levels.push(Level {
                info: [offset, w, h, count | (u32::from(t.srgb) << 31)],
                transform,
            });
            if previous.is_none() {
                self.texels.len += rgba.len();
            }
            offset += w * h;
        }
        self.chains
            .entry(key)
            .or_insert(self.levels[index as usize].info[0]);
        index
    }

    fn material(
        &mut self,
        draw: &Draw<'_>,
        optics: Option<&crate::Optics>,
        volume: Option<crate::Dielectric>,
        solid: bool,
        emitter_density: f32,
    ) -> Material {
        let m = draw.material;
        let (front, back, through) = match optics.map(|o| o.transmission) {
            Some(crate::Transmission::Sheet(s)) => (s.front.0, s.back.0, s.through.0),
            _ => (Vec3::ONE, Vec3::ONE, Vec3::ZERO),
        };
        let mut map =
            |texture: &Option<Arc<Texture>>| self.texture(texture.as_ref().filter(|_| draw.has_uv));
        let shading = match m.shading {
            Shading::Standard => 0,
            Shading::Unlit => 1,
            Shading::Normals => 2,
            Shading::ShadowCatcher => 3,
        };
        let side = match m.side {
            Side::Front => 0,
            Side::Back => 1,
            Side::Double => 2,
        };
        let flags = u32::from(draw.cast_shadow)
            | (u32::from(draw.receive_shadow) << 1)
            | (u32::from(m.is_blended()) << 2)
            | (u32::from(m.blending == Blending::Additive) << 3)
            | (u32::from(m.fog) << 4)
            | (u32::from(m.flat_shading) << 5)
            | (u32::from(solid) << 6);
        Material {
            base: m.color.0.extend(m.opacity).to_array(),
            emission: (m.emissive.0 * m.emissive_intensity)
                .extend(m.env_intensity)
                .to_array(),
            surface: [m.metalness, m.roughness, m.clearcoat, m.clearcoat_roughness],
            state: [shading, side, flags, map(&m.ao_map)],
            maps: [
                map(&m.map),
                map(&m.emissive_map),
                map(&m.metal_rough_map),
                map(&m.normal_map),
            ],
            front: front.to_array(),
            back_map: optics.map_or(NONE, |o| map(&o.back_map)),
            back: back.to_array(),
            light_map: optics
                .and_then(|o| o.light_map.as_ref())
                .filter(|_| draw.has_uv)
                .map_or(NONE, |m| self.light_map(m)),
            through: through.extend(emitter_density).to_array(),
            factors: [
                m.normal_scale,
                volume.map_or(0., |v| v.dispersion),
                optics.map_or(0., |o| o.anisotropy.clamp(0., 1.)),
                optics.map_or(0., |o| o.rotation),
            ],
            sheen: optics.map_or([0., 0., 0., 1.], |o| {
                o.sheen
                    .0
                    .extend(o.sheen_roughness.clamp(0.07, 1.))
                    .to_array()
            }),
            glass: volume.map_or([0.; 4], |v| {
                v.absorption
                    .max(Vec3::ZERO)
                    .extend(v.ior.clamp(1., 4.))
                    .to_array()
            }),
        }
    }

    fn light_map(&mut self, map: &crate::LightMap) -> u32 {
        let index = self.levels.len() as u32;
        self.texels.sources.push(Source::Bake(map.clone()));
        for level in map.levels.iter() {
            self.levels.push(Level {
                info: [
                    self.texels.len as u32,
                    level.width as u32,
                    level.height as u32,
                    map.levels.len() as u32,
                ],
                transform: [map.scale.x, map.scale.y, map.offset.x, map.offset.y],
            });
            self.texels.len += 3 * level.data.len();
        }
        index
    }

    fn panorama(&mut self, panorama: &Arc<crate::EnvironmentMap>) -> u32 {
        let index = self.levels.len() as u32;
        self.texels.sources.push(Source::Sky(panorama.clone()));
        let count = panorama.levels().count() as u32;
        for (w, h, rgb) in panorama.levels() {
            self.levels.push(Level {
                info: [self.texels.len as u32, w as u32, h as u32, count],
                transform: [0.; 4],
            });
            self.texels.len += 3 * rgb.len();
        }
        index
    }
}

pub(super) struct Data {
    pub config: Config,
    pub vertices: Vec<Vertex>,
    pub triangles: Vec<[u32; 4]>,
    pub nodes: Vec<Node>,
    pub materials: Vec<Material>,
    pub lights: Vec<Light>,
    pub levels: Vec<Level>,
    pub texels: Texels,
}

impl Data {
    pub fn new(scene: &RayScene<'_>, native: bool) -> Self {
        let world = &scene.world;
        let streams = &world.streams;
        let mut vertices: Vec<_> = streams
            .pos
            .iter()
            .enumerate()
            .map(|(i, pos)| Vertex {
                pos_u: pos.extend(streams.uv[i].x).to_array(),
                normal_v: streams.nrm[i].extend(streams.uv[i].y).to_array(),
                color: streams.col[i].to_array(),
            })
            .collect();
        let pack = |t: &crate::render::prepare::WorldTri| [t.v[0], t.v[1], t.v[2], t.draw];
        let (triangles, nodes): (Vec<_>, Vec<_>) = if native {
            // Skip the CPU sort entirely. The GPU builds its hierarchy directly
            // from the current world-space positions and valid triangle indices.
            let triangles = world
                .tris
                .iter()
                .filter(|t| t.v.iter().all(|&i| streams.pos[i as usize].is_finite()))
                .map(pack)
                .collect::<Vec<_>>();
            if triangles.is_empty() {
                // Some drivers require a nonempty build. The shader skips it
                // when the real triangle count is zero.
                vertices = vec![Vertex::zeroed(); 3];
            }
            (triangles, Vec::new())
        } else {
            let bvh = scene.hierarchy();
            let triangles = bvh
                .order
                .iter()
                .map(|&i| pack(&world.tris[i as usize]))
                .collect();
            let nodes = bvh
                .nodes
                .iter()
                .map(|node| Node {
                    low: node.bounds.min.to_array(),
                    high: node.bounds.max.to_array(),
                    first: node.first,
                    end: node.end,
                })
                .collect();
            (triangles, nodes)
        };
        let mut atlas = Atlas::new();
        let materials = world
            .draws
            .iter()
            .enumerate()
            .map(|(i, d)| {
                atlas.material(
                    d,
                    scene.scene[d.node].optics.as_deref(),
                    scene.volume(i as u32),
                    scene.solid[i],
                    scene.emitters.density[i],
                )
            })
            .collect();
        let mut lights: Vec<_> = scene
            .lights
            .direct
            .iter()
            .map(|l| Light::new(l, &scene.lights.shadow_casters))
            .collect();
        let mut config = Config::zeroed();
        let count = if native { triangles.len() } else { nodes.len() };
        config.counts = [count as u32, lights.len() as u32, 0, NONE];
        config.options[0] = u32::from(scene.filtered_shadows);
        config.ambient = scene.lights.ambient.extend(0.).to_array();
        let (sky, ground) = scene.lights.hemisphere.unwrap_or_default();
        config.sky = sky.extend(0.).to_array();
        config.ground = ground.extend(0.).to_array();
        config.background = match scene.scene.background {
            Background::Transparent => [0.; 4],
            Background::Color(c) => c.0.extend(1.).to_array(),
            Background::Environment { blur } => [blur, 0., 0., -1.],
        };
        if let Some(fog) = scene.scene.fog {
            config.fog_color = fog.color().0.extend(1.).to_array();
            config.fog = match fog {
                Fog::Linear { near, far, .. } => [1., near, far, 0.],
                Fog::Exp2 { density, .. } => [2., density, 0., 0.],
            };
        }
        match &scene.scene.environment {
            Environment::None => {}
            Environment::Studio(studio) => {
                config.environment = rotation(studio.rotation, studio.intensity);
                config.zenith = studio.sky.0.extend(0.).to_array();
                config.horizon = studio.horizon.0.extend(0.).to_array();
                config.floor = studio.ground.0.extend(0.).to_array();
                config.counts[2] = studio.softboxes.len() as u32;
                for b in &studio.softboxes {
                    let (u, v) = b.axes();
                    lights.push(Light {
                        color: b.color.0.extend(0.).to_array(),
                        direction: b.direction.extend(0.).to_array(),
                        position: u.extend(b.half_size.x).to_array(),
                        axis: v.extend(b.half_size.y).to_array(),
                        params: [0.; 4],
                    });
                }
            }
            Environment::Map {
                map,
                intensity,
                rotation: angle,
            } => {
                config.environment = rotation(*angle, *intensity);
                config.counts[3] = atlas.panorama(map);
            }
        }
        // The per-pose emitter distribution follows the level descriptors.
        // Changing light geometry must not invalidate the image data.
        config.options[1] = scene.emitters.entries.len() as u32;
        config.options[2] = atlas.levels.len() as u32;
        for (cdf, tri) in &scene.emitters.entries {
            atlas.levels.push(Level {
                info: [tri.v[0], tri.v[1], tri.v[2], tri.draw],
                transform: [*cdf, 0., 0., 0.],
            });
        }
        Self {
            config,
            vertices,
            triangles,
            nodes,
            materials,
            lights,
            levels: atlas.levels,
            texels: atlas.texels,
        }
    }
}

fn rotation(angle: f32, intensity: f32) -> [f32; 4] {
    let (sin, cos) = (-angle).sin_cos();
    Vec3::new(sin, cos, intensity).extend(0.).to_array()
}
