//! Things made of light: points, streaks and threads that only add to the picture.

use rayon::prelude::*;

use super::{camera::Camera, image::Image};
use crate::math::{V3, lerp};

/// A thread of light in the world, thickest in its middle. A point has `a == b`.
#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    pub a: V3,
    pub b: V3,
    /// Meters.
    pub radius: [f32; 2],
    pub color: [[f32; 3]; 2],
    /// One link of a longer thread. Its round ends do not add up with the next ones.
    pub link: bool,
}

impl Stroke {
    pub fn point(at: V3, radius: f32, color: [f32; 3]) -> Self {
        Self {
            a: at,
            b: at,
            radius: [radius; 2],
            color: [color; 2],
            link: false,
        }
    }

    pub fn line(a: V3, b: V3, radius: f32, color: [f32; 3]) -> Self {
        Self {
            a,
            b,
            radius: [radius; 2],
            color: [color; 2],
            link: false,
        }
    }

    /// One of the lines that make a bent thread together.
    pub fn link(a: V3, b: V3, radius: f32, color: [[f32; 3]; 2]) -> Self {
        Self {
            a,
            b,
            radius: [radius; 2],
            color,
            link: true,
        }
    }
}

/// How the camera sees strokes.
#[derive(Clone, Copy, Debug)]
pub struct Lens {
    pub camera: Camera,
    /// The sharp distance and the blur of things infinitely far away in pixels of a
    /// picture 1080 pixels high.
    pub focus: f32,
    pub aperture: f32,
    /// The share of the light that the haze takes per meter.
    pub haze: f32,
    /// Draws the reflection in the water.
    pub mirror: bool,
}

impl Lens {
    pub fn blur(&self, depth: f32) -> f32 {
        self.aperture * self.camera.size[1] as f32 / super::camera::REFERENCE
            * ((depth - self.focus) / depth.max(0.05)).abs()
    }
}

#[derive(Clone, Copy)]
struct Flat {
    a: V3,
    b: V3,
    radius: [f32; 2],
    color: [[f32; 3]; 2],
    /// 0 for a soft point, 1 for the flat disc of a lamp out of focus.
    disc: f32,
}

/// The smallest radius in pixels that does not flicker while it moves.
const THIN: f32 = 0.85;
const NEAR: f32 = 0.08;

fn flatten(lens: &Lens, s: &Stroke) -> Option<Flat> {
    let (mut p, mut q) = if lens.mirror {
        (s.a.mirror(), s.b.mirror())
    } else {
        (s.a, s.b)
    };
    let camera = &lens.camera;
    let (za, zb) = (
        (p - camera.eye).dot(camera.forward),
        (q - camera.eye).dot(camera.forward),
    );
    if za < NEAR && zb < NEAR {
        return None;
    }
    // A thread that starts behind the camera is cut where it passes it.
    if za < NEAR {
        p = p.lerp(q, (NEAR - za) / (zb - za));
    } else if zb < NEAR {
        q = q.lerp(p, (NEAR - zb) / (za - zb));
    }
    let (mut a, mut b) = (camera.project(p), camera.project(q));
    let is_point = !s.link && (a.x - b.x).abs() + (a.y - b.y).abs() < 0.01;
    let mut radius = [0.0; 2];
    let mut color = s.color;
    let mut disc = 0.0f32;
    for i in 0..2 {
        let z = if i == 0 { a.z } else { b.z };
        let sharp = s.radius[i] * camera.focal / z;
        let blur = lens.blur(z);
        let full = (sharp * sharp + blur * blur).sqrt().max(THIN);
        // The same light on more pixels.
        let thin = sharp / full;
        let share = if is_point { thin * thin } else { thin };
        let haze = (-lens.haze * z).exp();
        radius[i] = full;
        color[i] = color[i].map(|c| c * share * haze);
        disc = disc.max((blur / full).powi(4) * crate::math::ramp(2.0, 5.0, blur));
    }
    if s.link {
        // A round end is as bright as a piece of thread that is 8/15 of the radius long.
        let long = (a.x - b.x).hypot(a.y - b.y).max(1e-6);
        let end = radius[0].midpoint(radius[1]) * (8.0 / 15.0);
        let cut = end.min(0.5 * long);
        (a, b) = (a.lerp(b, cut / long), b.lerp(a, cut / long));
        color = color.map(|c| c.map(|c| c * cut / end));
        // Only soft ends fade into each other.
        disc = 0.0;
    }
    let reach = radius[0].max(radius[1]);
    let (w, h) = (camera.size[0] as f32, camera.size[1] as f32);
    if a.x.max(b.x) < -reach
        || a.x.min(b.x) > w + reach
        || a.y.max(b.y) < -reach
        || a.y.min(b.y) > h + reach
        || color.iter().flatten().all(|c| *c < 1e-5)
    {
        return None;
    }
    Some(Flat {
        a,
        b,
        radius,
        color,
        disc,
    })
}

/// Adds one stroke to the rows `[from, from + rows.len() / width)`.
#[inline]
fn deposit(rows: &mut [[f32; 4]], width: usize, from: usize, depth: Option<&[f32]>, s: &Flat) {
    let height = rows.len() / width;
    let reach = s.radius[0].max(s.radius[1]);
    let (dx, dy) = (s.b.x - s.a.x, s.b.y - s.a.y);
    let length2 = dx * dx + dy * dy;
    let y0 = ((s.a.y.min(s.b.y) - reach).floor().max(from as f32)) as usize;
    let y1 = (s.a.y.max(s.b.y) + reach)
        .ceil()
        .min((from + height) as f32);
    if y1 <= y0 as f32 {
        return;
    }
    let nearest = s.a.z.min(s.b.z);
    for y in y0..y1 as usize {
        let py = y as f32 + 0.5;
        // The part of the row that the thread crosses.
        let (left, right) = if dy.abs() < 0.5 || length2 < 1.0 {
            (s.a.x.min(s.b.x), s.a.x.max(s.b.x))
        } else {
            let t0 = ((py - reach - s.a.y) / dy).clamp(0.0, 1.0);
            let t1 = ((py + reach - s.a.y) / dy).clamp(0.0, 1.0);
            let (xa, xb) = (s.a.x + dx * t0, s.a.x + dx * t1);
            (xa.min(xb), xa.max(xb))
        };
        let x0 = (left - reach).floor().max(0.0) as usize;
        let x1 = (right + reach).ceil().min(width as f32);
        if x1 <= x0 as f32 {
            continue;
        }
        let start = (y - from) * width;
        for x in x0..x1 as usize {
            let px = x as f32 + 0.5;
            let t = if length2 < 1e-4 {
                0.5
            } else {
                (((px - s.a.x) * dx + (py - s.a.y) * dy) / length2).clamp(0.0, 1.0)
            };
            let (ox, oy) = (px - s.a.x - dx * t, py - s.a.y - dy * t);
            let r = lerp(s.radius[0], s.radius[1], t);
            let d2 = (ox * ox + oy * oy) / (r * r);
            if d2 >= 1.0 {
                continue;
            }
            if let Some(depth) = depth
                && depth[y * width + x] < nearest
            {
                continue;
            }
            let soft = (1.0 - d2) * (1.0 - d2);
            let shape = if s.disc > 0.0 {
                // A lamp out of focus: even, with a slightly brighter rim.
                let edge = ((1.0 - d2.sqrt()) * r * 0.6).min(1.0);
                lerp(soft, edge * (0.30 + 0.16 * d2 * d2), s.disc)
            } else {
                soft
            };
            let out = &mut rows[start + x];
            for c in 0..3 {
                out[c] += lerp(s.color[0][c], s.color[1][c], t) * shape;
            }
        }
    }
}

/// Rows drawn by one thread.
const STRIP: usize = 40;

/// Adds the strokes that `make` pushes for every index below `count`.
pub fn draw(
    image: &mut Image,
    depth: Option<&[f32]>,
    lens: &Lens,
    count: usize,
    make: impl Fn(usize, &mut Vec<Stroke>) + Sync,
) {
    let (width, height) = (image.width, image.height);
    debug_assert_eq!(lens.camera.size, [width, height]);
    let strips = height.div_ceil(STRIP);
    let chunk = (count / 64).clamp(64, 4096);
    let sorted: Vec<Vec<Vec<Flat>>> = (0..count.div_ceil(chunk))
        .into_par_iter()
        .map(|c| {
            let mut strokes = Vec::new();
            let mut bins = vec![Vec::new(); strips];
            for i in c * chunk..((c + 1) * chunk).min(count) {
                strokes.clear();
                make(i, &mut strokes);
                for flat in strokes.iter().filter_map(|s| flatten(lens, s)) {
                    let reach = flat.radius[0].max(flat.radius[1]);
                    let top = (flat.a.y.min(flat.b.y) - reach).max(0.0) as usize / STRIP;
                    let bottom = (flat.a.y.max(flat.b.y) + reach).clamp(0.0, height as f32 - 1.0)
                        as usize
                        / STRIP;
                    for bin in &mut bins[top.min(strips - 1)..=bottom] {
                        bin.push(flat);
                    }
                }
            }
            bins
        })
        .collect();
    image
        .px
        .par_chunks_mut(width * STRIP)
        .enumerate()
        .for_each(|(strip, rows)| {
            for bins in &sorted {
                for flat in &bins[strip] {
                    deposit(rows, width, strip * STRIP, depth, flat);
                }
            }
        });
}
