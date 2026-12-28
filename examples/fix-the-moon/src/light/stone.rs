//! Draws the pieces of the moon: which stone covers which pixel, then its light.

use rayon::prelude::*;

use super::{
    camera::Camera,
    image::{Image, Px},
};
use crate::{
    math::{Frame3, V3},
    moon::{BALLS, MOON},
};

/// A stone somewhere in the world.
#[derive(Clone, Copy, Debug)]
pub struct Placed {
    pub stone: usize,
    /// Where its middle is, and how it is turned.
    pub at: V3,
    pub turned: Frame3,
    /// How much of its old light still glows in its veins.
    pub ember: f32,
}

/// What a pixel sees of a stone.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub placed: usize,
    /// Around the middle of the whole moon, where cracks and craters are the same for
    /// all stones.
    pub rest: V3,
    pub rest_normal: V3,
    pub world: V3,
    pub depth: f32,
}

const NONE: u32 = u32::MAX;
/// Every pixel is sampled 2 x 2 times.
const FINE: usize = 2;
const STRIP: usize = 32;

struct Corner {
    x: f32,
    y: f32,
    /// One divided by the depth, 0 behind the camera.
    near: f32,
}

struct Mesh<'a> {
    placed: &'a Placed,
    level: usize,
    corners: Vec<Corner>,
}

/// The stones as the camera (or the mirror of the water) sees them.
pub struct Stones<'a> {
    camera: Camera,
    mirror: bool,
    meshes: Vec<Mesh<'a>>,
    /// Per fine sample: one divided by the depth, and which triangle it shows.
    near: Vec<f32>,
    shown: Vec<u32>,
}

impl<'a> Stones<'a> {
    pub fn new(camera: Camera, mirror: bool, placed: &'a [Placed]) -> Self {
        let moon = &*MOON;
        let (width, height) = (camera.size[0] * FINE, camera.size[1] * FINE);
        let k = FINE as f32;
        let meshes: Vec<Mesh> = placed
            .par_iter()
            .map(|p| {
                let stone = &moon.stones[p.stone];
                let at = if mirror { p.at.mirror() } else { p.at };
                let c = camera.project(at);
                let radius = stone.reach * camera.focal / c.z.max(stone.reach * 0.3);
                let hidden = c.z < -stone.reach
                    || c.x + radius < 0.0
                    || c.x - radius > camera.size[0] as f32
                    || c.y + radius < 0.0
                    || c.y - radius > camera.size[1] as f32
                    || p.at.y + stone.reach < 0.0;
                // Triangles of a few pixels.
                let level = match radius {
                    r if r < 5.0 => 1,
                    r if r < 14.0 => 2,
                    r if r < 36.0 => 3,
                    r if r < 90.0 => 4,
                    r if r < 220.0 => 5,
                    r if r < 440.0 => 6,
                    _ => 7,
                }
                .min(stone.finest);
                let corners = if hidden {
                    Vec::new()
                } else {
                    let count = BALLS[level].corners.len();
                    stone.at[..count]
                        .iter()
                        .map(|corner| {
                            let mut world = p.at + p.turned.out(*corner - stone.center);
                            if mirror {
                                world = world.mirror();
                            }
                            let q = camera.project(world);
                            Corner {
                                x: q.x * k,
                                y: q.y * k,
                                near: if q.z > 0.15 { 1.0 / q.z } else { 0.0 },
                            }
                        })
                        .collect()
                };
                Mesh {
                    placed: p,
                    level,
                    corners,
                }
            })
            .collect();
        let mut stones = Self {
            camera,
            mirror,
            meshes,
            near: vec![0.0; width * height],
            shown: vec![NONE; width * height],
        };
        stones.cover(width, height);
        stones
    }

    /// Finds the closest triangle of every fine sample.
    fn cover(&mut self, width: usize, height: usize) {
        let strips = height.div_ceil(STRIP);
        let mirror = self.mirror;
        let sorted: Vec<Vec<Vec<u32>>> = self
            .meshes
            .par_iter()
            .map(|mesh| {
                let mut bins = vec![Vec::new(); strips];
                if mesh.corners.is_empty() {
                    return bins;
                }
                for (f, face) in BALLS[mesh.level].faces.iter().enumerate() {
                    let [a, b, c] = face.map(|i| &mesh.corners[i as usize]);
                    if a.near <= 0.0 || b.near <= 0.0 || c.near <= 0.0 {
                        continue;
                    }
                    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                    // Seen from behind. The mirror turns the triangles around.
                    if (area >= 0.0) != mirror {
                        continue;
                    }
                    let top = a.y.min(b.y).min(c.y);
                    let bottom = a.y.max(b.y).max(c.y);
                    let left = a.x.min(b.x).min(c.x);
                    let right = a.x.max(b.x).max(c.x);
                    if bottom < 0.0
                        || top >= height as f32
                        || right < 0.0
                        || left >= width as f32
                        || (top + 0.5).floor() == (bottom + 0.5).floor()
                    {
                        continue;
                    }
                    let first = top.max(0.0) as usize / STRIP;
                    let last = (bottom as usize).min(height - 1) / STRIP;
                    for bin in &mut bins[first..=last] {
                        bin.push(f as u32);
                    }
                }
                bins
            })
            .collect();
        let meshes = &self.meshes;
        self.near
            .par_chunks_mut(width * STRIP)
            .zip(self.shown.par_chunks_mut(width * STRIP))
            .enumerate()
            .for_each(|(strip, (near, shown))| {
                let from = strip * STRIP;
                let to = (from + STRIP).min(height);
                for (m, bins) in sorted.iter().enumerate() {
                    let mesh = &meshes[m];
                    for f in &bins[strip] {
                        let face = BALLS[mesh.level].faces[*f as usize];
                        let id = (m as u32) << 24 | f;
                        fill(
                            face.map(|i| &mesh.corners[i as usize]),
                            id,
                            width,
                            from..to,
                            near,
                            shown,
                        );
                    }
                }
            });
    }

    /// Where a triangle faces.
    fn faces(&self, id: u32) -> V3 {
        let mesh = &self.meshes[(id >> 24) as usize];
        let face = BALLS[mesh.level].faces[(id & 0xff_ffff) as usize];
        let normal = MOON.stones[mesh.placed.stone].normal[face[0] as usize];
        let normal = mesh.placed.turned.out(normal);
        if self.mirror { normal.mirror() } else { normal }
    }

    /// The stones that pixel `(x, y)` sees, each with its share of the pixel. The two sides
    /// of an edge count as two, and all samples count where one pixel covers a long way
    /// because the stone is seen from the side.
    fn hits(&self, x: usize, y: usize, out: &mut Vec<(Hit, f32)>) {
        out.clear();
        let width = self.camera.size[0] * FINE;
        let mut seen = [(NONE, 0.0f32, 0.0f32, 0.0f32); FINE * FINE];
        let mut kinds = 0;
        for sy in 0..FINE {
            for sx in 0..FINE {
                let i = (y * FINE + sy) * width + x * FINE + sx;
                let id = self.shown[i];
                if id == NONE {
                    continue;
                }
                let (fx, fy) = ((x * FINE + sx) as f32 + 0.5, (y * FINE + sy) as f32 + 0.5);
                // The part under the water belongs to the water.
                let k = 1.0 / FINE as f32;
                let ray = self.camera.ray(fx * k, fy * k);
                let height = self.camera.eye.y + ray.y / self.near[i];
                if (height < 0.0) != self.mirror {
                    continue;
                }
                let faces = self.faces(id);
                let flat = faces.dot(ray).abs() < 0.3 * ray.length();
                let same = seen[..kinds]
                    .iter_mut()
                    .find(|s| !flat && s.0 >> 24 == id >> 24 && self.faces(s.0).dot(faces) > 0.9);
                if let Some(s) = same {
                    s.3 += 1.0;
                } else {
                    seen[kinds] = (id, fx, fy, 1.0);
                    kinds += 1;
                }
            }
        }
        for (id, fx, fy, count) in &seen[..kinds] {
            out.push((self.hit(*id, *fx, *fy), count / (FINE * FINE) as f32));
        }
    }

    fn hit(&self, id: u32, x: f32, y: f32) -> Hit {
        let mesh = &self.meshes[(id >> 24) as usize];
        let stone = &MOON.stones[mesh.placed.stone];
        let face = BALLS[mesh.level].faces[(id & 0xff_ffff) as usize];
        let [a, b, c] = face.map(|i| &mesh.corners[i as usize]);
        let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
        let u = ((b.x - x) * (c.y - y) - (b.y - y) * (c.x - x)) / area;
        let v = ((c.x - x) * (a.y - y) - (c.y - y) * (a.x - x)) / area;
        let w = 1.0 - u - v;
        let near = u * a.near + v * b.near + w * c.near;
        let (u, v, w) = (u * a.near / near, v * b.near / near, w * c.near / near);
        let blend = |list: &[V3]| {
            list[face[0] as usize] * u + list[face[1] as usize] * v + list[face[2] as usize] * w
        };
        let rest = blend(&stone.at);
        let placed = mesh.placed;
        Hit {
            placed: (id >> 24) as usize,
            rest,
            rest_normal: blend(&stone.normal).normalize(),
            world: placed.at + placed.turned.out(rest - stone.center),
            depth: 1.0 / near,
        }
    }

    /// The light of all stones with their coverage, and the depth per pixel.
    pub fn shade(&self, light: impl Fn(&Hit) -> [f32; 3] + Sync) -> (Image, Vec<f32>) {
        let [width, height] = self.camera.size;
        let mut image = Image::new(width, height);
        let mut depth = vec![f32::INFINITY; width * height];
        image
            .px
            .par_chunks_mut(width * 8)
            .zip(depth.par_chunks_mut(width * 8))
            .enumerate()
            .for_each(|(band, (rows, depths))| {
                let mut hits = Vec::with_capacity(4);
                for (i, (px, deep)) in rows.iter_mut().zip(depths).enumerate() {
                    let (x, y) = (i % width, band * 8 + i / width);
                    self.hits(x, y, &mut hits);
                    let mut sum: Px = [0.0; 4];
                    for (hit, share) in &hits {
                        let l = light(hit);
                        for c in 0..3 {
                            sum[c] += l[c] * share;
                        }
                        sum[3] += share;
                        *deep = deep.min(hit.depth);
                    }
                    *px = sum;
                }
            });
        (image, depth)
    }
}

/// Fills one triangle into the rows of a strip.
#[inline]
fn fill(
    [a, b, c]: [&Corner; 3],
    id: u32,
    width: usize,
    rows: std::ops::Range<usize>,
    near: &mut [f32],
    shown: &mut [u32],
) {
    let area = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
    if area.abs() < 1e-9 {
        return;
    }
    let inverse = 1.0 / area;
    let top = a.y.min(b.y).min(c.y);
    let bottom = a.y.max(b.y).max(c.y);
    let left = a.x.min(b.x).min(c.x);
    let right = a.x.max(b.x).max(c.x);
    let y0 = ((top - 0.5).ceil().max(rows.start as f32)) as usize;
    let y1 = ((bottom + 0.5).floor().min(rows.end as f32)).max(0.0) as usize;
    let x0 = (left - 0.5).ceil().max(0.0) as usize;
    let x1 = (right + 0.5).floor().clamp(0.0, width as f32) as usize;
    // Each weight changes by a constant from pixel to pixel.
    let (du, dv) = ((b.y - c.y) * inverse, (c.y - a.y) * inverse);
    for y in y0..y1 {
        let py = y as f32 + 0.5;
        let px = x0 as f32 + 0.5;
        let mut u = ((b.x - px) * (c.y - py) - (b.y - py) * (c.x - px)) * inverse;
        let mut v = ((c.x - px) * (a.y - py) - (c.y - py) * (a.x - px)) * inverse;
        let row = (y - rows.start) * width;
        for x in x0..x1 {
            let w = 1.0 - u - v;
            if u >= 0.0 && v >= 0.0 && w >= 0.0 {
                let depth = u * a.near + v * b.near + w * c.near;
                let i = row + x;
                if depth > near[i] {
                    near[i] = depth;
                    shown[i] = id;
                }
            }
            u += du;
            v += dv;
        }
    }
}

/// The middle of all corners in the world, to hang lights and threads on.
pub fn corner(placed: &Placed, d: V3) -> (V3, V3) {
    let stone = &MOON.stones[placed.stone];
    let local = placed.turned.into_local(d);
    let ball = &BALLS[3].corners;
    let k = (0..ball.len())
        .max_by(|a, b| ball[*a].dot(local).total_cmp(&ball[*b].dot(local)))
        .unwrap_or(0);
    (
        placed.at + placed.turned.out(stone.at[k] - stone.center),
        placed.turned.out(stone.normal[k]),
    )
}

pub fn unmoved(stone: usize, moon_at: V3) -> Placed {
    Placed {
        stone,
        at: moon_at + MOON.stones[stone].center,
        turned: Frame3::IDENTITY,
        ember: 0.0,
    }
}

/// The barycentric weights change along x as the edges say.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;

    #[test]
    fn a_triangle_covers_its_middle() {
        let corner = |x, y| Corner { x, y, near: 0.5 };
        let (mut near, mut shown) = (vec![0.0; 100], vec![NONE; 100]);
        fill(
            [&corner(1.0, 1.0), &corner(1.0, 9.0), &corner(9.0, 1.0)],
            7,
            10,
            0..10,
            &mut near,
            &mut shown,
        );
        assert_eq!(shown[3 * 10 + 3], 7);
        assert_eq!(shown[8 * 10 + 8], NONE);
        assert!((near[3 * 10 + 3] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn points_keep_their_place() {
        let p = v3(1.0, 2.0, 3.0);
        let f = Frame3::facing(v3(0.3, 0.2, 0.9), V3::UP);
        assert!((f.into_local(f.out(p)) - p).length() < 1e-5);
    }
}
