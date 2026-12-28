//! Things made of light: points, streaks and threads that only add to the picture.

use rayon::prelude::*;

use super::{camera::Camera, image::Image, post::defocus};
use crate::math::{V3, lerp};

/// A thread of light in the world, thickest in its middle. A point has `a == b`.
#[derive(Clone, Copy, Debug)]
pub struct Stroke {
    pub a: V3,
    pub b: V3,
    /// Meters.
    pub radius: [f32; 2],
    pub color: [[f32; 3]; 2],
    /// Where a longer thread goes at the ends that this part of it shares with others. They
    /// are flat and fit together exactly. Free ends are round.
    pub ends: [Option<V3>; 2],
}

impl Stroke {
    pub fn point(at: V3, radius: f32, color: [f32; 3]) -> Self {
        Self {
            a: at,
            b: at,
            radius: [radius; 2],
            color: [color; 2],
            ends: [None; 2],
        }
    }

    pub fn line(a: V3, b: V3, radius: f32, color: [f32; 3]) -> Self {
        Self {
            a,
            b,
            radius: [radius; 2],
            color: [color; 2],
            ends: [None; 2],
        }
    }

    /// Line `i` of the `count` lines that make a bent thread together. `point` gives the
    /// place, the radius and the color at every share of its length.
    pub fn link(i: usize, count: usize, point: impl Fn(f32) -> (V3, f32, [f32; 3])) -> Self {
        let share = |i: usize| i as f32 / count as f32;
        let (a, b) = (point(share(i)), point(share(i + 1)));
        Self {
            a: a.0,
            b: b.0,
            radius: [a.1, b.1],
            color: [a.2, b.2],
            ends: [
                (i > 0).then(|| b.0 - point(share(i - 1)).0),
                (i + 1 < count).then(|| point(share(i + 2)).0 - a.0),
            ],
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
    /// The directions on the screen across which a part of a thread ends.
    ends: [Option<[f32; 2]>; 2],
}

impl Flat {
    /// Whether it is a part of a longer thread.
    fn joined(&self) -> bool {
        self.ends.iter().any(Option::is_some)
    }
}

/// Everything further away than this is sky.
const SKY: f32 = 1e4;

/// The stones that hide strokes.
pub struct Cover<'a> {
    /// The distance of the closest one in every pixel.
    depth: &'a [f32],
    /// For stones out of focus: the share of the lens that sees one from this pixel, and
    /// this share divided by its distance. First for the near ones, then for the far ones.
    soft: Option<Image>,
}

impl<'a> Cover<'a> {
    pub fn sharp(depth: &'a [f32]) -> Self {
        Self { depth, soft: None }
    }

    /// `blur` gives the size of the lens in pixels, like for the picture itself.
    pub fn soft(depth: &'a [f32], width: usize, blur: impl Fn(f32, f32) -> f32 + Sync) -> Self {
        let Some(border) = border(depth) else {
            return Self::sharp(depth);
        };
        let mut share = Image::new(width, depth.len() / width);
        share.paint(|x, y| match depth[y as usize * width + x as usize] {
            z if z < border => [1.0, 1.0 / z, 0.0, 0.0],
            z if z < SKY => [0.0, 0.0, 1.0, 1.0 / z],
            _ => [0.0; 4],
        });
        Self {
            depth,
            soft: Some(defocus(&share, blur)),
        }
    }

    /// How much of something at the distance `far` pixel `i` sees.
    #[inline]
    fn seen(&self, i: usize, far: f32) -> f32 {
        if let Some(soft) = &self.soft {
            let [a, near_a, b, near_b] = soft.px[i];
            if a.max(b) < 0.998 {
                let hides = |share: f32, near: f32| if near * far > share { share } else { 0.0 };
                return 1.0 - hides(a, near_a) - hides(b, near_b);
            }
        }
        if self.depth[i] < far { 0.0 } else { 1.0 }
    }
}

/// The distance that divides the stones into near and far ones best: the two groups differ
/// as much as possible. `None` without stones.
fn border(depth: &[f32]) -> Option<f32> {
    const BINS: usize = 64;
    let bin = |z: f32| (z.max(1.0).ln() / SKY.ln() * BINS as f32) as usize;
    let mut count = [0.0f32; BINS];
    for z in depth.iter().step_by(7).filter(|z| **z < SKY) {
        count[bin(*z).min(BINS - 1)] += 1.0;
    }
    let all: f32 = count.iter().sum();
    if all == 0.0 {
        return None;
    }
    let sum: f32 = count.iter().zip(0u8..).map(|(n, k)| n * f32::from(k)).sum();
    let (mut under, mut under_sum) = (0.0, 0.0);
    let mut best = (0.0, BINS);
    for (k, n) in count.iter().enumerate() {
        under += n;
        under_sum += n * k as f32;
        let over = all - under;
        if under > 0.0 && over > 0.0 {
            let apart = under_sum / under - (sum - under_sum) / over;
            let score = under * over * apart * apart;
            if score > best.0 {
                best = (score, k + 1);
            }
        }
    }
    Some((best.1 as f32 / BINS as f32 * SKY.ln()).exp())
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
    let mut turns = s.ends;
    if za < NEAR {
        p = p.lerp(q, (NEAR - za) / (zb - za));
        turns[0] = None;
    } else if zb < NEAR {
        q = q.lerp(p, (NEAR - zb) / (za - zb));
        turns[1] = None;
    }
    let (a, b) = (camera.project(p), camera.project(q));
    let long = (b.x - a.x).hypot(b.y - a.y).max(1e-6);
    let own = [(b.x - a.x) / long, (b.y - a.y) / long];
    let across = |at: V3, from: V3, turn: V3| {
        let turn = if lens.mirror { turn.mirror() } else { turn };
        let next = camera.project(at + turn.normalize() * (1e-3 * from.z));
        let (x, y) = (next.x - from.x, next.y - from.y);
        let long = x.hypot(y);
        // A thread that turns back on the screen has no useful bisector.
        if long > 1e-3 && x * own[0] + y * own[1] > 0.3 * long {
            [x / long, y / long]
        } else {
            own
        }
    };
    let ends = [
        turns[0].map(|turn| across(p, a, turn)),
        turns[1].map(|turn| across(q, b, turn)),
    ];
    let is_point = ends == [None; 2] && (a.x - b.x).abs() + (a.y - b.y).abs() < 0.01;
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
        ends,
    })
}

/// Adds one stroke to the rows `[from, from + rows.len() / width)`.
#[inline]
fn deposit(rows: &mut [[f32; 4]], width: usize, from: usize, cover: Option<&Cover>, s: &Flat) {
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
    let joined = s.joined();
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
            let along = if length2 < 1e-4 {
                0.5
            } else {
                ((px - s.a.x) * dx + (py - s.a.y) * dy) / length2
            };
            let t = along.clamp(0.0, 1.0);
            let (mut own, mut near) = (1.0, t);
            if joined {
                // The parts of a thread add up to one everywhere: what one of them takes
                // away from a pixel at a sharp bend the next one has added.
                let past = |end: Option<[f32; 2]>, at: V3, free: f32| {
                    end.map_or(free, |u| {
                        ((px - at.x) * u[0] + (py - at.y) * u[1] + 0.5).clamp(0.0, 1.0)
                    })
                };
                own = past(s.ends[0], s.a, 1.0) - past(s.ends[1], s.b, 0.0);
                if own == 0.0 {
                    continue;
                }
                near = along;
                if s.ends[0].is_none() {
                    near = near.max(0.0);
                }
                if s.ends[1].is_none() {
                    near = near.min(1.0);
                }
            }
            let (ox, oy) = (px - s.a.x - dx * near, py - s.a.y - dy * near);
            let r = lerp(s.radius[0], s.radius[1], t);
            let d2 = (ox * ox + oy * oy) / (r * r);
            if d2 >= 1.0 {
                continue;
            }
            let seen = cover.map_or(1.0, |c| c.seen(y * width + x, nearest));
            if seen <= 0.0 {
                continue;
            }
            let soft = (1.0 - d2) * (1.0 - d2);
            let shape = if s.disc > 0.0 {
                // A lamp out of focus: even, with a slightly brighter rim. A thread is a row
                // of such lamps.
                let flat = if joined {
                    lerp(soft, 0.68 * (1.0 - d2).sqrt(), 0.6)
                } else {
                    let edge = ((1.0 - d2.sqrt()) * r * 0.6).min(1.0);
                    edge * (0.30 + 0.16 * d2 * d2)
                };
                lerp(soft, flat, s.disc)
            } else {
                soft
            };
            let shape = shape * own * seen;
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
    cover: Option<&Cover>,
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
                    deposit(rows, width, strip * STRIP, cover, flat);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::v3;

    fn picture(count: usize, make: impl Fn(usize, &mut Vec<Stroke>) + Sync) -> Image {
        let lens = Lens {
            camera: Camera::look_at(V3::ZERO, v3(0.0, 0.0, -1.0), 540.0, 0.0, [160, 90]),
            focus: 10.0,
            aperture: 0.0,
            haze: 0.0,
            mirror: false,
        };
        let mut image = Image::new(160, 90);
        draw(&mut image, None, &lens, count, make);
        image
    }

    #[test]
    fn a_thread_in_parts_is_one_thread() {
        let (a, b) = (v3(-9.0, -3.0, -10.0), v3(8.0, 4.0, -10.0));
        let whole = picture(1, |_, out| out.push(Stroke::line(a, b, 0.5, [1.0; 3])));
        let parts = picture(9, |i, out| {
            out.push(Stroke::link(i, 9, |s| (a.lerp(b, s), 0.5, [1.0; 3])));
        });
        let brightest = whole.px.iter().map(|p| p[0]).fold(0.0, f32::max);
        assert!(brightest > 0.5, "nothing was drawn");
        for (one, many) in whole.px.iter().zip(&parts.px) {
            assert!((one[0] - many[0]).abs() < 2e-3, "{one:?} {many:?}");
        }
    }

    #[test]
    fn near_and_far_stones_are_told_apart() {
        let mut depth = vec![1e6; 7000];
        assert_eq!(border(&depth), None);
        depth[..2000].fill(22.0);
        depth[2000..5000].fill(400.0);
        let between = border(&depth).unwrap();
        assert!((22.0..400.0).contains(&between), "{between}");
        depth[2000..5000].fill(22.0);
        assert!(border(&depth).unwrap() > 22.0);
    }
}
