// Layouts match pack.rs. A unit of length is one meter.
const NONE = 0xffffffffu;
const FAR = 1e30;
const PI = 3.141592653589793;
const TAU = 6.283185307179586;
const CAST = 1u;
const RECEIVE = 2u;
const BLEND = 4u;
const ADD = 8u;
const FOG = 16u;
const FLAT = 32u;
const SOLID = 64u;

struct Config {
    size: vec4u,       // width, height, first tile row, rows
    samples: vec4u,    // first sample, count, bounces, seed
    counts: vec4u,     // hierarchy size, lights, studio boxes, panorama index
    options: vec4u,    // colored shadows, emitter count, table offset, sun radius bits
    origin: vec4f,     // position, orthographic
    forward: vec4f,    // direction, aperture radius
    right: vec4f,      // direction, focus distance
    up: vec4f,         // direction, antialias
    frame: vec4f,      // half size, lens shift
    aperture: vec4f,   // blades, angle, aspect, vignetting
    lens: vec4f,       // near, far, cone spread, accumulated samples
    background: vec4f,
    ambient: vec4f,
    sky: vec4f,
    ground: vec4f,
    zenith: vec4f,
    horizon: vec4f,
    floor_color: vec4f,
    environment: vec4f,
    fog_color: vec4f,
    fog: vec4f,
}

struct Vertex { pos_u: vec4f, normal_v: vec4f, color: vec4f }
struct Node { low: vec3f, first: u32, high: vec3f, end: u32 }
struct Material {
    base: vec4f,
    emission: vec4f,
    surface: vec4f, // metalness, roughness, coat, coat roughness
    state: vec4u,   // shading, side, flags, occlusion map
    maps: vec4u,    // base, emission, metal-roughness, normal
    factors: vec4f, // normal strength, dispersion, anisotropy, angle
    sheen: vec4f,   // fiber tint and roughness
    glass: vec4f,   // absorption per meter, index of refraction
    front: vec3f,
    back_map: u32,
    back: vec3f,
    light_map: u32,
    through: vec4f, // transmission, emitter density per square meter
}
struct Light {
    color: vec4f,
    position: vec4f,
    direction: vec4f,
    params: vec4f,
    axis: vec4f,
}
struct Level { info: vec4u, transform: vec4f }

@group(0) @binding(0) var<uniform> cfg: Config;
@group(0) @binding(1) var<storage, read> vertices: array<Vertex>;
@group(0) @binding(2) var<storage, read> triangles: array<vec4u>;
@group(0) @binding(4) var<storage, read> materials: array<Material>;
@group(0) @binding(5) var<storage, read> lights: array<Light>;
@group(0) @binding(6) var<storage, read> levels: array<Level>;
@group(0) @binding(7) var<storage, read> texels: array<u32>;
@group(0) @binding(8) var<storage, read_write> output: array<vec4f>;

struct Ray { origin: vec3f, t_min: f32, dir: vec3f, t_max: f32 }
struct Hit { triangle: u32, t: f32, weights: vec3f, front: bool }

fn normalize_or(v: vec3f, fallback: vec3f) -> vec3f {
    let len = dot(v, v);
    return select(fallback, v * inverseSqrt(max(len, 1e-35)), len > 1e-35);
}

fn vmax(v: vec3f) -> f32 { return max(v.x, max(v.y, v.z)); }
fn vmin(v: vec3f) -> f32 { return min(v.x, min(v.y, v.z)); }
fn sq(x: f32) -> f32 { return x*x; }

fn accepts(m: Material, front: bool, shadow: bool) -> bool {
    // Both sides cast shadows, as in the shadow map of the rasterizer.
    if shadow { return (m.state.z & CAST) != 0u; }
    return m.state.y == 2u || front == (m.state.y == 0u);
}

struct Rng { pixel: u32, index: u32, dimension: u32 }

fn scramble(v: u32) -> u32 {
    var x = (v ^ (v >> 16u)) * 0x7feb352du;
    x = (x ^ (x >> 15u)) * 0x846ca68bu;
    return x ^ (x >> 16u);
}

const STEPS = array<u32,8>(
    0xc13fa9a9u, 0x91e10da5u, 0x6a09e667u, 0xbb67ae85u,
    0x3c6ef373u, 0xa54ff53bu, 0x510e527fu, 0x9b05688du,
);

fn random(rng: ptr<function, Rng>) -> f32 {
    let dim = (*rng).dimension;
    (*rng).dimension += 1u;
    let shift = scramble((*rng).pixel + dim * 0x9e3779b9u + 1u);
    var val: u32;
    if dim < 8u {
        val = shift + (*rng).index * STEPS[dim];
    } else {
        val = scramble(shift ^ (*rng).index);
    }
    return f32(val >> 8u) * (1.0 / 16777216.0);
}

fn choice(rng: ptr<function,Rng>, primary: bool) -> f32 {
    if !primary { return random(rng); }
    (*rng).dimension += 1u;
    let value = reverseBits((*rng).index) ^ scramble((*rng).pixel ^ 0x52dce729u);
    return f32(value >> 8u) * (1.0 / 16777216.0);
}

fn disk(rng: ptr<function, Rng>) -> vec2f {
    let radius = sqrt(random(rng));
    let theta = TAU * random(rng);
    return radius * vec2f(cos(theta), sin(theta));
}

fn tangent(n: vec3f) -> vec3f {
    return normalize(cross(select(vec3f(0,1,0), vec3f(0,0,1), abs(n.z) < 0.999), n));
}
