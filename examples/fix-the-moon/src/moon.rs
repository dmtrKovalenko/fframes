//! The moon in pieces: a hollow shell, cracked from one point, whose stones fit back
//! together exactly. All positions are those in the whole moon, around its center.

use std::{f32::consts::PI, sync::LazyLock};

use rayon::prelude::*;

use crate::{
    light::{store::stored, volume::SMOKE},
    math::{V3, bell, direction, fbm, hash, lerp, noise3, ramp, spread, v3},
};

const SOURCES: [&str; 3] = [
    include_str!("moon.rs"),
    include_str!("light/volume.rs"),
    include_str!("math.rs"),
];

pub const RADIUS: f32 = 60.0;
/// The shell is hollow below this radius.
pub const HOLLOW: f32 = 40.0;
/// Where the last pebble belongs, in the side that faces the viewer.
pub fn wound() -> V3 {
    v3(0.26, -0.10, 0.955).normalize()
}

/// Seeds in rings around the wound, further apart with every ring: a blow leaves crumbs
/// where it lands and whole continents on the far side.
const RINGS: [(f32, usize); 10] = [
    (0.0, 1),
    (1.45, 7),
    (5.4, 7),
    (14.0, 8),
    (26.0, 9),
    (43.0, 9),
    (66.0, 9),
    (97.0, 8),
    (133.0, 7),
    (171.0, 3),
];

fn seeds() -> Vec<V3> {
    let to = wound();
    let (right, up) = (V3::UP.cross(to).normalize(), to.cross(V3::UP.cross(to)));
    let up = up.normalize();
    let mut seeds = Vec::new();
    for (ring, (reach, count)) in RINGS.into_iter().enumerate() {
        for k in 0..count {
            let id = (ring * 100 + k) as u32;
            let loose = if ring < 2 { 0.10 } else { 0.30 };
            let turn = (k as f32 + ring as f32 * 0.37 + loose * spread(id)) / count as f32
                * std::f32::consts::TAU;
            let step = if ring == 0 { 0.0 } else { reach * 0.16 };
            let far = (reach + step * spread(id ^ 0x99)) / RADIUS;
            let around = right * turn.cos() + up * turn.sin();
            let out = to * far.cos() + around * far.sin();
            let depth = if ring < 2 {
                0.985
            } else {
                0.84 + 0.05 * spread(id ^ 0x1234)
            };
            seeds.push(out * (RADIUS * depth));
        }
    }
    // The bed that the last pebble lies on.
    seeds.push(to * (RADIUS * 0.952));
    seeds
}

/// The ring of [`RINGS`] that stone `i` belongs to.
fn ring(i: usize) -> usize {
    let mut first = 0;
    for (ring, (_, count)) in RINGS.into_iter().enumerate() {
        first += count;
        if i < first {
            return ring;
        }
    }
    2
}

/// Bends the walls between the stones, so that they break like rock.
fn bend(p: V3) -> V3 {
    let wave = |p: V3, scale: f32| {
        let q = p * (1.0 / scale);
        v3(
            SMOKE.at(q),
            SMOKE.at(q + v3(0.37, 0.11, 0.73)),
            SMOKE.at(q + v3(0.71, 0.59, 0.23)),
        )
    };
    // Straighter near the wound, where the stones are small.
    let size = ramp(1.5, 30.0, (p - wound() * RADIUS).length());
    p + wave(p, 95.0) * (6.5 * size)
        + wave(p, 27.0) * lerp(0.25, 1.9, size)
        + wave(p, 7.0) * lerp(0.12, 0.42, size)
}

struct Cracks {
    seeds: Vec<V3>,
}

impl Cracks {
    /// The stone at `p` and the distance to its closest wall.
    fn closest(&self, p: V3) -> (usize, f32) {
        let q = bend(p);
        let far = |s: &V3| (q - *s).dot(q - *s);
        let mut best = (0, f32::MAX);
        for (i, s) in self.seeds.iter().enumerate() {
            let d = far(s);
            if d < best.1 {
                best = (i, d);
            }
        }
        (best.0, self.margin(best.0, q, 1e-3))
    }

    /// How far the bent point `q` is inside the walls of stone `i`, negative outside. The
    /// edges between two walls are `round` meters wide.
    fn margin(&self, i: usize, q: V3, round: f32) -> f32 {
        let own = self.seeds[i];
        let base = (q - own).dot(q - own);
        self.seeds
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, s)| ((q - *s).dot(q - *s) - base) / (2.0 * (*s - own).length()))
            .fold(f32::MAX, |a, b| rounded(a, b, round))
    }
}

/// The smaller one of two distances, with a round edge of the width `k` where both are
/// equal.
fn rounded(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

// ---- the skin ------------------------------------------------------------------------

const WIDTH: usize = 4096;
const HEIGHT: usize = 2048;

/// What the outside of the moon looks like. The poles of the map are at the sides of the
/// moon, where nobody looks at them straight.
pub struct Skin {
    px: Vec<[f32; 4]>,
    /// The distance to the closest crack in meters.
    cracks: Vec<f32>,
}

/// One place on the outside.
#[derive(Clone, Copy, Debug)]
pub struct Place {
    /// Meters above the mean radius.
    pub height: f32,
    pub albedo: f32,
    /// The slope along the two directions of [`axes`].
    pub slope: [f32; 2],
}

/// The directions of a growing longitude and latitude at the unit vector `d`.
fn axes(d: V3) -> (V3, V3) {
    let east = v3(0.0, -d.z, d.y).normalize();
    (east, east.cross(d) * -1.0)
}

fn on_map(d: V3) -> (f32, f32) {
    let lon = d.z.atan2(d.y);
    let lat = d.x.clamp(-1.0, 1.0).asin();
    (
        (lon / std::f32::consts::TAU + 0.5) * WIDTH as f32,
        (lat / PI + 0.5) * HEIGHT as f32,
    )
}

fn from_map(x: f32, y: f32) -> V3 {
    let lon = (x / WIDTH as f32 - 0.5) * std::f32::consts::TAU;
    let lat = (y / HEIGHT as f32 - 0.5) * PI;
    let (s, c) = lon.sin_cos();
    v3(lat.sin(), lat.cos() * c, lat.cos() * s)
}

/// The four cells of the map around the unit vector `d`, and where it is between them.
fn corners(d: V3) -> ([usize; 4], f32, f32) {
    let (x, y) = on_map(d);
    let (x, y) = (x - 0.5, (y - 0.5).clamp(0.0, HEIGHT as f32 - 1.001));
    let (fx, fy) = (x.floor(), y.floor());
    let x0 = (fx as i32).rem_euclid(WIDTH as i32) as usize;
    let x1 = (x0 + 1) % WIDTH;
    let (top, bottom) = (fy as usize * WIDTH, (fy as usize + 1) * WIDTH);
    (
        [top + x0, top + x1, bottom + x0, bottom + x1],
        x - fx,
        y - fy,
    )
}

struct Crater {
    at: V3,
    /// Radius in radians.
    size: f32,
    fresh: f32,
    seed: u32,
}

fn craters() -> Vec<Crater> {
    let mut all: Vec<Crater> = (0..5200u32)
        .map(|i| {
            let u = hash(i ^ 0xc4a7).max(1e-4);
            let size = (0.0062 * u.powf(-0.52)).min(0.17);
            Crater {
                at: direction(i.wrapping_mul(31) ^ 0x3311),
                size,
                fresh: hash(i ^ 0x8181).powi(3),
                seed: i,
            }
        })
        .collect();
    // A few faces that everybody knows.
    for (at, size, fresh, seed) in [
        (v3(-0.35, -0.62, 0.70), 0.105, 1.0, 9001),
        (v3(-0.48, 0.16, 0.86), 0.075, 1.0, 9002),
        (v3(0.30, 0.55, 0.78), 0.12, 0.35, 9003),
        (v3(0.62, 0.05, 0.78), 0.06, 0.9, 9004),
        (v3(-0.05, 0.80, 0.60), 0.09, 0.2, 9005),
        (v3(0.10, -0.80, 0.59), 0.13, 0.25, 9006),
    ] {
        all.push(Crater {
            at: at.normalize(),
            size,
            fresh,
            seed,
        });
    }
    // The large ones are old, the small ones lie in them.
    all.sort_by(|a, b| b.size.total_cmp(&a.size));
    all
}

impl Skin {
    fn paint() -> Vec<f32> {
        let craters = craters();
        let rows = 32;
        let land: Vec<[f32; 2]> = (0..HEIGHT / rows)
            .into_par_iter()
            .flat_map_iter(|band| {
                let top = band * rows;
                let mut cells: Vec<([f32; 2], V3)> = (0..rows * WIDTH)
                    .map(|i| {
                        let d = from_map((i % WIDTH) as f32 + 0.5, (top + i / WIDTH) as f32 + 0.5);
                        let hills = fbm(d * 3.1, 4, 0, 71) * 1.5 + fbm(d * 19.0, 4, 0, 72) * 0.30;
                        // The dark seas are smooth and low.
                        let sea = ramp(0.02, 0.22, fbm(d * 1.35 + v3(0.4, 0.9, 0.2), 4, 0, 73));
                        let tone = lerp(0.40, 0.17, sea)
                            + 0.05 * fbm(d * 7.0, 4, 0, 74)
                            + 0.04 * fbm(d * 40.0, 3, 0, 75);
                        ([hills * lerp(1.0, 0.25, sea) - sea * 0.7, tone], d)
                    })
                    .collect();
                for c in &craters {
                    let reach = c.size
                        * if c.fresh > 0.8 && c.size > 0.03 {
                            9.0
                        } else {
                            2.6
                        };
                    let (_, cy) = on_map(c.at);
                    let half = reach / PI * HEIGHT as f32 + 1.0;
                    let from = (cy - half).max(top as f32) as usize;
                    let to = ((cy + half) as usize + 1).min(top + rows);
                    let near = reach.cos();
                    for y in from..to {
                        for (h, d) in &mut cells[(y - top) * WIDTH..(y - top + 1) * WIDTH] {
                            let cos = d.dot(c.at);
                            if cos > near {
                                dig(h, *d, c, cos.min(1.0).acos());
                            }
                        }
                    }
                }
                cells.into_iter().map(|c| c.0).collect::<Vec<_>>()
            })
            .collect();
        let at = |x: usize, y: usize| land[y.min(HEIGHT - 1) * WIDTH + x % WIDTH][0];
        (0..WIDTH * HEIGHT)
            .into_par_iter()
            .flat_map_iter(|i| {
                let (x, y) = (i % WIDTH, i / WIDTH);
                let lat = ((y as f32 + 0.5) / HEIGHT as f32 - 0.5) * PI;
                let step = PI / HEIGHT as f32 * RADIUS;
                let east =
                    (at(x + 1, y) - at(x + WIDTH - 1, y)) / (2.0 * step * lat.cos().max(0.02));
                let north = (at(x, y + 1) - at(x, y.saturating_sub(1))) / (2.0 * step);
                [
                    land[i][0],
                    land[i][1],
                    east.clamp(-2.0, 2.0),
                    north.clamp(-2.0, 2.0),
                ]
            })
            .collect()
    }

    pub fn at(&self, d: V3) -> Place {
        let ([a, b, c, e], fx, fy) = corners(d);
        let p: [f32; 4] = std::array::from_fn(|i| {
            lerp(
                lerp(self.px[a][i], self.px[b][i], fx),
                lerp(self.px[c][i], self.px[e][i], fx),
                fy,
            )
        });
        Place {
            height: p[0],
            albedo: p[1],
            slope: [p[2], p[3]],
        }
    }

    /// The distance from the place at the unit vector `d` to the closest crack.
    pub fn crack(&self, d: V3) -> f32 {
        let ([a, b, c, e], fx, fy) = corners(d);
        let m = &self.cracks;
        lerp(lerp(m[a], m[b], fx), lerp(m[c], m[e], fx), fy)
    }

    /// The normal of the ground at the unit vector `d`.
    pub fn normal(d: V3, place: &Place) -> V3 {
        let (east, north) = axes(d);
        (d - east * place.slope[0] - north * place.slope[1]).normalize()
    }
}

/// Digs one crater into the ground at the distance `far` (radians) from its center.
fn dig(ground: &mut [f32; 2], d: V3, c: &Crater, far: f32) {
    let x = far / c.size;
    let ragged = 1.0 + 0.10 * noise3(d * (2.2 / c.size), 0, c.seed);
    let x = x * ragged;
    let radius = c.size * RADIUS;
    // Large craters are shallow, with a flat floor and a hill in the middle.
    let big = ramp(2.0, 7.0, radius);
    let depth = radius * lerp(0.30, 0.17, big);
    let floor = lerp(0.0, 0.62, big);
    if x < 2.6 {
        let bowl = if x < 1.0 {
            let s = ((x - floor) / (1.0 - floor)).max(0.0);
            // Old ground is wiped away inside.
            ground[0] *= lerp(0.25, 1.0, s * s);
            s * s - 1.0
        } else {
            0.0
        };
        let rim = 0.30 * (-((x - 1.0) / 0.22).powi(2)).exp();
        let skirt = if x > 1.0 { 0.16 * x.powi(-3) } else { 0.16 };
        let hill = big * 0.34 * (-(x / 0.16).powi(2)).exp();
        ground[0] += depth * (bowl + rim + skirt * (x - 0.2).clamp(0.0, 1.0) + hill);
        ground[1] += 0.07 * c.fresh * (-(x * x) * 0.7).exp() + 0.03 * rim;
    }
    if c.fresh > 0.8 && c.size > 0.03 && x > 0.9 {
        // Bright rays, thrown out by the youngest ones.
        let side = c.at.side();
        let turn = d.dot(c.at.cross(side)).atan2(d.dot(side));
        let ray = (noise3(v3(turn.cos() * 4.5, turn.sin() * 4.5, 0.0), 0, c.seed)
            + 0.6
                * noise3(
                    v3(turn.cos() * 11.0, turn.sin() * 11.0, x * 0.3),
                    0,
                    c.seed ^ 5,
                ))
        .max(0.0);
        ground[1] += 0.42 * ray * (-(x - 1.0) * 0.42).exp() * ramp(9.0, 6.0, x);
    }
}

// ---- the stones ----------------------------------------------------------------------

/// The directions of the corners of a ball of triangles, finer with every level.
pub struct Ball {
    pub corners: Vec<V3>,
    pub faces: Vec<[u32; 3]>,
}

pub const FINEST: usize = 6;
/// The last pebble is seen from closer than anything else.
const PEBBLE: usize = 7;

pub static BALLS: LazyLock<Vec<Ball>> = LazyLock::new(|| {
    let g = f32::midpoint(1.0, 5.0f32.sqrt());
    let corners: Vec<V3> = [
        (-1.0, g, 0.0),
        (1.0, g, 0.0),
        (-1.0, -g, 0.0),
        (1.0, -g, 0.0),
        (0.0, -1.0, g),
        (0.0, 1.0, g),
        (0.0, -1.0, -g),
        (0.0, 1.0, -g),
        (g, 0.0, -1.0),
        (g, 0.0, 1.0),
        (-g, 0.0, -1.0),
        (-g, 0.0, 1.0),
    ]
    .map(|(x, y, z)| v3(x, y, z).normalize())
    .to_vec();
    let faces = vec![
        [0, 11, 5],
        [0, 5, 1],
        [0, 1, 7],
        [0, 7, 10],
        [0, 10, 11],
        [1, 5, 9],
        [5, 11, 4],
        [11, 10, 2],
        [10, 7, 6],
        [7, 1, 8],
        [3, 9, 4],
        [3, 4, 2],
        [3, 2, 6],
        [3, 6, 8],
        [3, 8, 9],
        [4, 9, 5],
        [2, 4, 11],
        [6, 2, 10],
        [8, 6, 7],
        [9, 8, 1],
    ];
    let mut balls = vec![Ball { corners, faces }];
    for level in 0..PEBBLE {
        let from = &balls[level];
        // The corners of the coarse ball stay the first corners of the fine one, so a
        // coarse stone reads the front of the fine list.
        let mut corners = from.corners.clone();
        let mut middle = std::collections::HashMap::new();
        let mut faces = Vec::with_capacity(from.faces.len() * 4);
        for [a, b, c] in &from.faces {
            let mut half = |a: u32, b: u32| {
                *middle.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    corners.push((corners[a as usize] + corners[b as usize]).normalize());
                    corners.len() as u32 - 1
                })
            };
            let (x, y, z) = (half(*a, *b), half(*b, *c), half(*c, *a));
            faces.extend([[*a, x, z], [*b, y, x], [*c, z, y], [x, y, z]]);
        }
        balls.push(Ball { corners, faces });
    }
    balls
});

pub struct Stone {
    /// The ring of [`RINGS`] that its seed belongs to.
    pub ring: usize,
    /// Its middle, a point inside of it.
    pub center: V3,
    /// The distance from the middle to its furthest corner.
    pub reach: f32,
    /// The corners and normals of the finest ball of this stone.
    pub at: Vec<V3>,
    pub normal: Vec<V3>,
    pub finest: usize,
}

pub struct Moon {
    /// The pebble that belongs into the wound is the first one.
    pub stones: Vec<Stone>,
    pub skin: Skin,
}

/// Room between two stones that touch.
const JOINT: f32 = 0.05;

impl Moon {
    fn new() -> Self {
        let cracks = Cracks { seeds: seeds() };
        let data = stored("skin", &SOURCES, WIDTH * HEIGHT * 4, Skin::paint);
        let skin = Skin {
            px: data.as_chunks::<4>().0.to_vec(),
            cracks: stored("cracks", &SOURCES, WIDTH * HEIGHT, || {
                (0..WIDTH * HEIGHT)
                    .into_par_iter()
                    .map(|i| {
                        let d = from_map((i % WIDTH) as f32 + 0.5, (i / WIDTH) as f32 + 0.5);
                        cracks.closest(d * RADIUS).1
                    })
                    .collect()
            }),
        };
        let count = cracks.seeds.len();
        let stones = (0..count)
            .map(|i| {
                let seed = cracks.seeds[i];
                let small = (seed - wound() * RADIUS).length() < 12.0;
                let finest = match i {
                    0 => PEBBLE,
                    _ if small => FINEST - 1,
                    _ => FINEST,
                };
                let corners = &BALLS[finest].corners;
                let data = stored(
                    &format!("stone{i}"),
                    &SOURCES,
                    corners.len() * 3 + 3,
                    || {
                        let center = middle(&cracks, i);
                        let mut data = vec![center.x, center.y, center.z];
                        data.par_extend(corners.par_iter().flat_map_iter(|d| {
                            let p = surface(&cracks, &skin, i, center, *d);
                            [p.x, p.y, p.z]
                        }));
                        data
                    },
                );
                let point = |k: usize| v3(data[k * 3], data[k * 3 + 1], data[k * 3 + 2]);
                let center = point(0);
                let at: Vec<V3> = (1..=corners.len()).map(point).collect();
                let mut normal = vec![V3::ZERO; at.len()];
                for [a, b, c] in &BALLS[finest].faces {
                    let (a, b, c) = (*a as usize, *b as usize, *c as usize);
                    let n = (at[b] - at[a]).cross(at[c] - at[a]);
                    normal[a] += n;
                    normal[b] += n;
                    normal[c] += n;
                }
                for n in &mut normal {
                    *n = n.normalize();
                }
                Stone {
                    ring: ring(i),
                    center,
                    reach: at
                        .iter()
                        .map(|p| (*p - center).length())
                        .fold(0.0, f32::max),
                    at,
                    normal,
                    finest,
                }
            })
            .collect();
        Self { stones, skin }
    }
}

/// A point well inside of stone `i`.
fn middle(cracks: &Cracks, i: usize) -> V3 {
    let seed = cracks.seeds[i];
    let mut center = seed;
    // Walks to the average of the points around it that belong to the stone.
    let size = cracks
        .seeds
        .iter()
        .enumerate()
        .filter(|(j, _)| *j != i)
        .map(|(_, s)| (*s - seed).length())
        .fold(f32::MAX, f32::min);
    for round in 0..6u32 {
        let (mut sum, mut count) = (V3::ZERO, 0.0);
        for k in 0..900u32 {
            let id = k ^ (round << 12);
            let p = center + v3(bell(id), bell(id ^ 0x5a5a), bell(id ^ 0xa5a5)) * (size * 0.55);
            let r = p.length();
            if r < RADIUS && r > HOLLOW && cracks.margin(i, bend(p), 1e-3) > 0.0 {
                sum += p;
                count += 1.0;
            }
        }
        if count > 20.0 {
            center = sum * (1.0 / count);
        }
    }
    center
}

/// Where the line from the middle of stone `i` along `d` leaves the stone.
fn surface(cracks: &Cracks, skin: &Skin, i: usize, center: V3, d: V3) -> V3 {
    let room = |p: V3| {
        let r = p.length();
        let out = p * (1.0 / r.max(1e-3));
        let ground = RADIUS + skin.at(out).height;
        let hollow = HOLLOW + 2.2 * SMOKE.at(p * (1.0 / 31.0)) + 0.8 * SMOKE.at(p * (1.0 / 9.0));
        // Slightly round edges, as if the corners crumbled.
        let walls = cracks.margin(i, bend(p), if i == 0 { 0.12 } else { 0.25 }) - JOINT;
        rounded(rounded(walls, ground - r, 0.5), r - hollow, 1.2)
    };
    let mut t = 0.0;
    for _ in 0..40 {
        let step = room(center + d * t);
        t = (t + step * 0.7).max(0.02);
        if step.abs() < 0.004 {
            break;
        }
    }
    center + d * t
}

pub static MOON: LazyLock<Moon> = LazyLock::new(Moon::new);
