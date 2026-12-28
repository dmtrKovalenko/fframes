//! Things that cover what is behind them, drawn from back to front: feathers, sticks and
//! eyes.

use rayon::prelude::*;

use super::{image::Image, stroke::Lens};
use crate::math::{V3, hash, lerp};

/// What the inside of a line looks like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Form {
    /// A soft hair.
    Hair,
    /// A round stick, lit from above. Beaks, legs and toes.
    Rod,
    /// A dark glossy ball. `lid` closes it from above, 0 open to 1 closed. The first color
    /// is the one of the lid, the second one that of the light mirrored in the eye.
    Eye { lid: f32, up: [f32; 2] },
}

#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub a: V3,
    pub b: V3,
    /// Meters.
    pub radius: [f32; 2],
    /// Light and opacity at both ends.
    pub color: [[f32; 4]; 2],
    pub form: Form,
    /// Its edges are softer by this much, in meters, because it moves.
    pub soft: f32,
}

/// A feather: a bent shaft with a vane on both sides.
#[derive(Clone, Copy, Debug)]
pub struct Vane {
    pub root: V3,
    /// Unit vectors, along the shaft and to the left vane.
    pub along: V3,
    pub across: V3,
    pub length: f32,
    /// Bends the tip towards this vector, as a share of the length.
    pub curl: V3,
    /// The width of the left and of the right vane, meters.
    pub widths: [f32; 2],
    /// Light at the root, in the middle and at the tip.
    pub tones: [[f32; 3]; 3],
    /// Light added to the outline and to the shaft.
    pub rim: [f32; 3],
    pub shaft: [f32; 3],
    pub alpha: f32,
    /// How many barbs a vane has.
    pub barbs: f32,
    /// 0 for the closed vanes of a wing, 1 for down.
    pub loose: f32,
    /// The share of the length that the round tip takes.
    pub round: f32,
    pub seed: u32,
    /// How far in front of its own place it is drawn, in meters.
    pub over: f32,
    /// Its edges are softer by this much, in meters, because it moves.
    pub soft: f32,
}

#[derive(Clone, Copy, Debug)]
pub enum Ink {
    Line(Line),
    Vane(Vane),
}

impl Ink {
    /// In another place, and on the way through `step` as `eye` sees it.
    pub fn moved(self, by: V3, step: V3, eye: V3) -> Self {
        let across = |at: V3| {
            let view = (at - eye).normalize();
            (step - view * view.dot(step)).length()
        };
        match self {
            Self::Line(line) => Self::Line(Line {
                a: line.a + by,
                b: line.b + by,
                soft: line.soft.hypot(across(line.a + by)),
                ..line
            }),
            Self::Vane(vane) => Self::Vane(Vane {
                root: vane.root + by,
                soft: vane.soft.hypot(across(vane.root + by)),
                ..vane
            }),
        }
    }
}

impl Vane {
    pub fn point(&self, s: f32) -> V3 {
        self.root + self.along * (self.length * s) + self.curl * (self.length * s * s)
    }
}

struct FlatLine {
    a: [f32; 2],
    b: [f32; 2],
    radius: [f32; 2],
    /// It fades out over this many pixels, half of them inside.
    soft: f32,
    color: [[f32; 4]; 2],
    form: Form,
}

const JOINTS: usize = 7;

struct FlatVane {
    /// The shaft and both outer edges on the screen.
    shaft: [[f32; 2]; JOINTS],
    left: [[f32; 2]; JOINTS],
    right: [[f32; 2]; JOINTS],
    joints: usize,
    /// Pixels: the widths of the vanes, the length, the blur.
    widths: [f32; 2],
    length: f32,
    blur: f32,
    /// The widths as shares of the length.
    slim: [f32; 2],
    vane: Vane,
}

enum Shape {
    Line(FlatLine),
    Vane(Box<FlatVane>),
}

struct Flat {
    shape: Shape,
    z: f32,
    order: f32,
    top: f32,
    bottom: f32,
}

/// The geometry of a feather is a little wider than the feather, for its loose ends.
const MARGIN: f32 = 1.3;

fn flatten(lens: &Lens, ink: &Ink) -> Option<Flat> {
    match ink {
        Ink::Line(line) => flatten_line(lens, line),
        Ink::Vane(vane) => flatten_vane(lens, vane),
    }
}

fn flatten_line(lens: &Lens, ink: &Line) -> Option<Flat> {
    let (p, q) = if lens.mirror {
        (ink.a.mirror(), ink.b.mirror())
    } else {
        (ink.a, ink.b)
    };
    let (a, b) = (lens.camera.project(p), lens.camera.project(q));
    if a.z < 0.05 || b.z < 0.05 {
        return None;
    }
    let mut radius = [0.0; 2];
    let mut color = ink.color;
    for (i, z) in [a.z, b.z].into_iter().enumerate() {
        let sharp = ink.radius[i] * lens.camera.focal / z;
        let blur = lens.blur(z);
        let full = sharp.hypot(blur);
        radius[i] = full;
        color[i][3] *= if ink.form == Form::Hair {
            (sharp / full.max(1e-6)).max(0.02)
        } else {
            1.0
        };
    }
    let z = a.z.midpoint(b.z);
    let soft = 2.0 * ink.soft * lens.camera.focal / z;
    let reach = radius[0].max(radius[1]) + 1.0 + 0.5 * soft;
    let [w, h] = lens.camera.size;
    let (top, bottom) = (a.y.min(b.y) - reach, a.y.max(b.y) + reach);
    if a.x.max(b.x) < -reach || a.x.min(b.x) > w as f32 + reach || bottom < 0.0 || top > h as f32 {
        return None;
    }
    Some(Flat {
        shape: Shape::Line(FlatLine {
            a: [a.x, a.y],
            b: [b.x, b.y],
            radius,
            soft,
            color,
            form: ink.form,
        }),
        z,
        order: z,
        top,
        bottom,
    })
}

fn flatten_vane(lens: &Lens, vane: &Vane) -> Option<Flat> {
    let flip = |p: V3| if lens.mirror { p.mirror() } else { p };
    let middle = lens.camera.project(flip(vane.point(0.4)));
    if middle.z < 0.05 {
        return None;
    }
    let scale = lens.camera.focal / middle.z;
    let blur = lens.blur(middle.z).hypot(vane.soft * scale);
    let length = vane.length * scale;
    let widths = vane.widths.map(|w| w * scale);
    let joints = match length {
        l if l > 90.0 => JOINTS,
        l if l > 24.0 => 4,
        l if l > 9.0 => 3,
        _ => 2,
    };
    let mut flat = Box::new(FlatVane {
        shaft: [[0.0; 2]; JOINTS],
        left: [[0.0; 2]; JOINTS],
        right: [[0.0; 2]; JOINTS],
        joints,
        widths,
        length,
        blur,
        slim: widths.map(|w| w / length.max(1e-3)),
        vane: *vane,
    });
    let soft = blur / scale;
    // What moves is soft on the screen, however thin it looks from here.
    let moves = vane.soft > 0.0;
    let margin = if moves { 0.0 } else { soft };
    let [w, h] = lens.camera.size;
    let (mut x0, mut x1, mut top, mut bottom) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for k in 0..joints {
        // A little longer than the feather, so that its tip can be soft.
        let s = k as f32 / (joints - 1) as f32 * (1.04 + soft / vane.length);
        let p = vane.point(s);
        let points = [
            p,
            p + vane.across * (vane.widths[0] * MARGIN + margin),
            p - vane.across * (vane.widths[1] * MARGIN + margin),
        ]
        .map(|p| {
            let p = lens.camera.project(flip(p));
            x0 = x0.min(p.x);
            x1 = x1.max(p.x);
            top = top.min(p.y);
            bottom = bottom.max(p.y);
            [p.x, p.y]
        });
        [flat.shaft[k], flat.left[k], flat.right[k]] = points;
    }
    if x1 < 0.0 || x0 > w as f32 || bottom < 0.0 || top > h as f32 || !(x1 - x0).is_finite() {
        return None;
    }
    let reach = if moves {
        flat.widen();
        1.0 + blur
    } else {
        1.0
    };
    let p = flip(vane.point(0.35));
    Some(Flat {
        shape: Shape::Vane(flat),
        z: middle.z,
        order: (p - lens.camera.eye).dot(lens.camera.forward) - vane.over,
        top: top - reach,
        bottom: bottom + reach,
    })
}

impl FlatVane {
    /// Makes room for the blur on both sides of the shaft.
    fn widen(&mut self) {
        let across: [[f32; 2]; JOINTS] = std::array::from_fn(|k| {
            let k = k.min(self.joints - 1);
            let from = self.shaft[k.saturating_sub(1)];
            let to = self.shaft[(k + 1).min(self.joints - 1)];
            let (x, y) = (to[0] - from[0], to[1] - from[1]);
            let long = x.hypot(y).max(1e-3);
            [-y / long, x / long]
        });
        let middle = self.joints / 2;
        let away = |edge: [f32; 2]| {
            (edge[0] - self.shaft[middle][0]) * across[middle][0]
                + (edge[1] - self.shaft[middle][1]) * across[middle][1]
        };
        let [left, right] = [away(self.left[middle]), away(self.right[middle])];
        let sign = if left >= right { 1.0 } else { -1.0 };
        self.widths = [left, right].map(|w| w.abs() / MARGIN);
        for (k, across) in across.iter().enumerate().take(self.joints) {
            for i in 0..2 {
                self.left[k][i] += across[i] * sign * self.blur;
                self.right[k][i] -= across[i] * sign * self.blur;
            }
        }
        // The light of a thin line on more pixels.
        let (wide, soft) = (self.widths[0].midpoint(self.widths[1]), 0.5 + self.blur);
        if soft > wide {
            self.vane.alpha *= 4.0 * wide * soft / (wide + soft).powi(2);
        }
    }
}

const STRIP: usize = 24;

/// One strip of the picture.
struct Canvas<'a> {
    rows: &'a mut [[f32; 4]],
    width: usize,
    from: usize,
    depth: Option<&'a [f32]>,
    last: Last,
}

/// What the last channel of the picture holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Last {
    Nothing,
    /// The distance of what the pixel shows, for the reflection.
    Distance,
    /// How much of the pixel is covered, for a layer that goes over another picture. The
    /// layer has to be empty: it is painted from the front, so what is hidden costs nothing.
    Cover,
}

/// Draws the inks over the picture, the furthest first.
pub fn draw(image: &mut Image, depth: Option<&[f32]>, lens: &Lens, inks: &[Ink], last: Last) {
    let mut flats: Vec<Flat> = inks
        .par_iter()
        .with_min_len(256)
        .filter_map(|ink| flatten(lens, ink))
        .collect();
    if flats.is_empty() {
        return;
    }
    flats.par_sort_by(|a, b| b.order.total_cmp(&a.order));
    let (width, height) = (image.width, image.height);
    let strips = height.div_ceil(STRIP);
    let mut bins = vec![Vec::new(); strips];
    for (i, f) in flats.iter().enumerate() {
        let top = f.top.max(0.0) as usize / STRIP;
        let bottom = f.bottom.clamp(0.0, height as f32 - 1.0) as usize / STRIP;
        for bin in &mut bins[top.min(strips - 1)..=bottom] {
            bin.push(i as u32);
        }
    }
    image
        .px
        .par_chunks_mut(width * STRIP)
        .zip(&bins)
        .enumerate()
        .for_each(|(strip, (rows, bin))| {
            let mut canvas = Canvas {
                rows,
                width,
                from: strip * STRIP,
                depth,
                last,
            };
            let mut draw = |i: &u32| {
                let flat = &flats[*i as usize];
                match &flat.shape {
                    Shape::Line(line) => canvas.line(line, flat.z),
                    Shape::Vane(vane) => canvas.vane(vane, flat.z),
                }
            };
            if last == Last::Cover {
                bin.iter().rev().for_each(draw);
            } else {
                bin.iter().for_each(&mut draw);
            }
        });
}

/// Even noise along a feather, one value per barb.
#[inline]
fn barb(seed: u32, at: f32) -> f32 {
    let i = at.floor();
    let f = at - i;
    let id = seed.wrapping_add((i as i32 as u32).wrapping_mul(0x9e37_79b1));
    let f = f * f * (3.0 - 2.0 * f);
    lerp(hash(id), hash(id.wrapping_add(0x9e37_79b1)), f)
}

impl Canvas<'_> {
    #[inline]
    fn put(&mut self, x: usize, y: usize, z: f32, c: [f32; 3], alpha: f32) {
        if let Some(depth) = self.depth
            && depth[y * self.width + x] < z
        {
            return;
        }
        let out = &mut self.rows[(y - self.from) * self.width + x];
        if self.last == Last::Cover {
            // Behind everything that is there.
            let left = (1.0 - out[3]) * alpha;
            for i in 0..3 {
                out[i] += c[i] * left;
            }
            out[3] += left;
            return;
        }
        for i in 0..3 {
            out[i] = c[i] * alpha + out[i] * (1.0 - alpha);
        }
        if self.last == Last::Distance && alpha > 0.02 {
            out[3] = z;
        }
    }

    /// Whether nothing behind this pixel can be seen any more.
    #[inline]
    fn full(&self, x: usize, y: usize) -> bool {
        self.last == Last::Cover && self.rows[(y - self.from) * self.width + x][3] > 0.997
    }

    fn vane(&mut self, f: &FlatVane, z: f32) {
        if self.last == Last::Cover {
            self.edge(f, z);
            self.sheet(f, z);
        } else {
            self.sheet(f, z);
            self.edge(f, z);
        }
    }

    /// Both vanes of a feather.
    fn sheet(&mut self, f: &FlatVane, z: f32) {
        let end = 1.04 + f.blur / f.length.max(1e-3);
        let step = end / (f.joints - 1) as f32;
        for k in 0..f.joints - 1 {
            let (s0, s1) = (k as f32 * step, (k + 1) as f32 * step);
            for (side, edge) in [(1.0, &f.left), (-1.0, &f.right)] {
                let p = |q: [f32; 2], s: f32, u: f32| [q[0], q[1], s, u];
                let (a, b) = (p(f.shaft[k], s0, 0.0), p(f.shaft[k + 1], s1, 0.0));
                let (c, d) = (p(edge[k], s0, side), p(edge[k + 1], s1, side));
                self.triangle([a, b, d], f, z);
                self.triangle([a, d, c], f, z);
            }
        }
    }

    /// Seen from its edge a feather is only a line.
    fn edge(&mut self, f: &FlatVane, z: f32) {
        let mid = f.joints / 2;
        let (l, r) = (f.left[mid], f.right[mid]);
        let (sx, sy) = (
            f.shaft[f.joints - 1][0] - f.shaft[0][0],
            f.shaft[f.joints - 1][1] - f.shaft[0][1],
        );
        let long = sx.hypot(sy).max(1e-3);
        let wide = ((r[0] - l[0]) * sy - (r[1] - l[1]) * sx).abs() / long;
        if wide >= 2.4 {
            return;
        }
        let v = &f.vane;
        let shine: [f32; 4] = std::array::from_fn(|i| {
            if i == 3 {
                v.alpha * (1.0 - wide / 2.4) * 0.7 / (0.7 + f.blur)
            } else {
                v.tones[1][i] + v.shaft[i] * 0.5
            }
        });
        for k in 0..f.joints - 1 {
            let line = FlatLine {
                a: f.shaft[k],
                b: f.shaft[k + 1],
                radius: [0.7 + f.blur; 2],
                soft: if v.soft > 0.0 { 2.0 * f.blur } else { 0.0 },
                color: [shine; 2],
                form: Form::Hair,
            };
            self.line(&line, z);
        }
    }

    /// Light and opacity of a spot of a feather: `s` along the shaft, `u` across it, 1 at
    /// the outer edge of the geometry.
    #[inline]
    fn feather(f: &FlatVane, s: f32, u: f32) -> ([f32; 3], f32) {
        let v = &f.vane;
        let side = usize::from(u < 0.0);
        let width = f.widths[side].max(1e-3);
        let u = u.abs() * (MARGIN + f.blur / width);
        // Along a barb this stays the same: they leave the shaft towards the tip.
        let slant = lerp(0.9, 1.5, s) * f.slim[side];
        let b = (s - u.min(MARGIN) * slant) * v.barbs;
        let seed = v.seed ^ (side as u32 * 0x5bd1);
        let hair = barb(seed, b);
        let tuft = barb(seed ^ 0x77, b * 0.23);
        // The outline: a narrow foot, an even middle and a round end.
        let end = ((s - 1.0 + v.round) / v.round).clamp(0.0, 1.0);
        let foot = ((s + 0.05) / 0.22).clamp(0.0, 1.0);
        let outline = (foot * (2.0 - foot)) * (1.0 - end * end).max(0.0).sqrt();
        let edge = outline * (1.0 + v.loose * (0.42 * (hair - 0.5) + 0.30 * (tuft - 0.5)));
        let soft = 0.5 + f.blur;
        // How far the closer one of both edges is away.
        let middle = 0.5 * edge * (width - f.widths[1 - side]);
        let inside = 0.5 * edge * (width + f.widths[1 - side]) - (u * width - middle).abs();
        // Loose barbs stand apart at their ends.
        let gaps = 1.0 - v.loose * 0.55 * (u / outline.max(0.05)).min(1.0).powi(2) * (1.0 - hair);
        let mut alpha = ((inside + soft) / (2.0 * soft)).clamp(0.0, 1.0) * v.alpha;
        alpha *= if f.blur > 1.5 { 1.0 } else { gaps };
        if s > 1.0 {
            alpha *= (1.0 - (s - 1.0) * f.length / (1.0 + f.blur)).clamp(0.0, 1.0);
        }
        let (from, to, k) = if s < 0.5 {
            (&v.tones[0], &v.tones[1], s * 2.0)
        } else {
            (&v.tones[1], &v.tones[2], (s * 2.0 - 1.0).min(1.0))
        };
        // Fine streaks along the barbs, a thin bright shaft and a light outline.
        let streak = 1.0 + (0.34 * (hair - 0.5) + 0.22 * (tuft - 0.5)) / (1.0 + 0.5 * f.blur);
        let stem = 0.5 + f.length * 0.0055 * (1.1 - s) + f.blur;
        let shaft = (-(u * width / stem).powi(2)).exp() * 0.5 / (0.5 + 0.4 * f.blur);
        let border = (-(inside / (1.0 + width * 0.10 + f.blur)).powi(2)).exp() * s;
        let c = std::array::from_fn(|i| {
            lerp(from[i], to[i], k) * streak + v.shaft[i] * shaft + v.rim[i] * border
        });
        (c, alpha)
    }

    fn triangle(&mut self, mut p: [[f32; 4]; 3], f: &FlatVane, z: f32) {
        let area = |a: [f32; 4], b: [f32; 4], c: [f32; 4]| {
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let mut whole = area(p[0], p[1], p[2]);
        if whole < 0.0 {
            p.swap(1, 2);
            whole = -whole;
        }
        if whole < 1e-4 {
            return;
        }
        let low = |i: usize| p[0][i].min(p[1][i]).min(p[2][i]);
        let high = |i: usize| p[0][i].max(p[1][i]).max(p[2][i]);
        let height = self.rows.len() / self.width;
        let y0 = (low(1) - 0.5).ceil().max(self.from as f32) as usize;
        let y1 = (high(1) + 0.5).ceil().min((self.from + height) as f32);
        let x0 = (low(0) - 0.5).ceil().max(0.0) as usize;
        let x1 = (high(0) + 0.5).ceil().min(self.width as f32);
        if y1 <= y0 as f32 || x1 <= x0 as f32 {
            return;
        }
        // A pixel on a shared side belongs to one triangle only.
        let owns = |a: [f32; 4], b: [f32; 4]| a[1] > b[1] || (a[1] == b[1] && a[0] < b[0]);
        let own = [owns(p[1], p[2]), owns(p[2], p[0]), owns(p[0], p[1])];
        for y in y0..y1 as usize {
            // Where the sides cross this row, a little wider for the sake of rounding.
            let (mut from, mut to) = (x0 as f32, x1);
            for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
                let high = b[1] - a[1];
                if high.abs() < 1e-3 {
                    continue;
                }
                let x = a[0] + (b[0] - a[0]) * (y as f32 + 0.5 - a[1]) / high;
                if high > 0.0 {
                    to = to.min(x + 1.0);
                } else {
                    from = from.max(x - 1.5);
                }
            }
            for x in from as usize..to.max(0.0) as usize {
                let q = [x as f32 + 0.5, y as f32 + 0.5, 0.0, 0.0];
                let w = [
                    area(p[1], p[2], q),
                    area(p[2], p[0], q),
                    area(p[0], p[1], q),
                ];
                if (0..3).any(|i| w[i] < 0.0 || (w[i] == 0.0 && !own[i])) || self.full(x, y) {
                    continue;
                }
                let at = |i: usize| (p[0][i] * w[0] + p[1][i] * w[1] + p[2][i] * w[2]) / whole;
                let (c, alpha) = Self::feather(f, at(2), at(3));
                if alpha > 0.004 {
                    self.put(x, y, z, c, alpha);
                }
            }
        }
    }

    fn line(&mut self, f: &FlatLine, z: f32) {
        let height = self.rows.len() / self.width;
        let reach = f.radius[0].max(f.radius[1]) + 1.0 + 0.5 * f.soft;
        let (dx, dy) = (f.b[0] - f.a[0], f.b[1] - f.a[1]);
        let length2 = (dx * dx + dy * dy).max(1e-6);
        let y0 = (f.a[1].min(f.b[1]) - reach).floor().max(self.from as f32) as usize;
        let y1 = (f.a[1].max(f.b[1]) + reach)
            .ceil()
            .min((self.from + height) as f32);
        if y1 <= y0 as f32 {
            return;
        }
        for y in y0..y1 as usize {
            let py = y as f32 + 0.5;
            let (left, right) = if dy.abs() < 0.5 {
                (f.a[0].min(f.b[0]), f.a[0].max(f.b[0]))
            } else {
                let t0 = ((py - reach - f.a[1]) / dy).clamp(0.0, 1.0);
                let t1 = ((py + reach - f.a[1]) / dy).clamp(0.0, 1.0);
                let (xa, xb) = (f.a[0] + dx * t0, f.a[0] + dx * t1);
                (xa.min(xb), xa.max(xb))
            };
            let x0 = (left - reach).floor().max(0.0) as usize;
            let x1 = (right + reach).ceil().min(self.width as f32);
            if x1 <= x0 as f32 {
                continue;
            }
            for x in x0..x1 as usize {
                let px = x as f32 + 0.5;
                let along = ((px - f.a[0]) * dx + (py - f.a[1]) * dy) / length2;
                let t = along.clamp(0.0, 1.0);
                let (ox, oy) = (px - f.a[0] - dx * t, py - f.a[1] - dy * t);
                let d = ox.hypot(oy);
                let r = lerp(f.radius[0], f.radius[1], t);
                // The share of the pixel under the line.
                let edge = 1.0 + f.soft;
                let share = ((r - d) / edge + 0.5).clamp(0.0, (2.0 * r).min(1.0));
                if share <= 0.0 || self.full(x, y) {
                    continue;
                }
                let c = f.inside([ox, oy], d, r, t, dx.abs() > dy.abs() * 0.2);
                self.put(x, y, z, [c[0], c[1], c[2]], (share * c[3]).min(1.0));
            }
        }
    }
}

impl FlatLine {
    /// Light and opacity at a distance from the middle of the line.
    fn inside(&self, [ox, oy]: [f32; 2], d: f32, r: f32, t: f32, lying: bool) -> [f32; 4] {
        let mut c: [f32; 4] = std::array::from_fn(|i| lerp(self.color[0][i], self.color[1][i], t));
        match self.form {
            Form::Hair => c,
            Form::Rod => {
                // The side of the stick that looks up is lit, its middle shines.
                let side = if lying { -oy } else { -ox } / r.max(0.3);
                let light = 0.55 + 0.75 * side.clamp(-1.0, 1.0);
                let shine = (-((side - 0.45) / 0.22).powi(2)).exp();
                for v in &mut c[..3] {
                    *v *= light.max(0.12) + 0.55 * shine;
                }
                c
            }
            Form::Eye { lid, up } => {
                let (nx, ny) = (ox / r.max(1e-3), oy / r.max(1e-3));
                // `up` is where the top of the head is on the screen.
                let v = nx * up[0] + ny * up[1];
                let h = nx * -up[1] + ny * up[0];
                let rim = d / r.max(1e-3);
                let [skin, light] = self.color;
                // The lid comes down in a curve and ends in a dark line.
                let edge = 1.0 - 2.05 * lid + 0.34 * (1.0 - h * h) * (1.0 - 1.6 * lid);
                if lid > 0.0 && v > edge {
                    let soft = 1.0 / r.max(1.0);
                    let line =
                        (1.0 - ((v - edge) / (0.16 + soft)).min(1.0)) * (1.0 - h.abs().powi(3));
                    let round = 0.86 + 0.24 * v - 0.25 * rim.powi(4);
                    let c = skin.map(|c| c * round * lerp(1.0, 0.10, line));
                    return [c[0], c[1], c[2], 1.0];
                }
                // A window of light above, a small second one below. The way of the eye spreads
                // their light.
                let way = self.soft / r.max(1.0);
                let spot = |x: f32, y: f32, size: f32| {
                    let wide = size + 0.5 * way;
                    (1.25 - (h - x).hypot(v - y) / wide).clamp(0.0, 1.0) * (size / wide).powi(2)
                };
                let window = spot(-0.30, 0.38, 0.16);
                let second = spot(0.26, -0.30, 0.07);
                // The lit water shows as a thin crescent at the lower edge.
                let ground = (-((rim - 0.80) / 0.13).powi(2)).exp()
                    * ((-v - 0.15) / 0.6).clamp(0.0, 1.0)
                    / (1.0 + 2.0 * way);
                std::array::from_fn(|i| {
                    if i == 3 {
                        1.0
                    } else {
                        light[i] * (window * 3.0 + second * 0.5) + skin[i] * (0.02 + 0.50 * ground)
                    }
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bird::{Around, Brush, Part},
        cast::Fly,
        light::camera::Camera,
        math::v3,
        stage::night,
    };

    /// A flying bird that is painted in `part` of the time.
    fn picture(part: Part, last: Last) -> Image {
        let lens = Lens {
            camera: Camera::look_at(v3(0.4, 0.5, 3.0), V3::ZERO, 1080.0, 0.0, [240, 180]),
            focus: 3.0,
            aperture: 0.0,
            haze: 0.0,
            mirror: false,
        };
        let brush = Brush {
            around: &Around::new(&night(), &[]),
            eye: lens.camera.eye,
            focal: lens.camera.focal,
        };
        let pose = Fly {
            rate: 6.0,
            beat: 0.2,
            ..Default::default()
        }
        .pose();
        let mut inks = Vec::new();
        brush.body(&pose, &mut inks);
        brush.wings(&pose, part, &mut inks);
        let mut image = Image::new(240, 180);
        draw(&mut image, None, &lens, &inks, last);
        image
    }

    #[test]
    fn from_the_front_and_from_the_back_it_is_one_picture() {
        for part in [Part::STILL, Part::of(1, 3)] {
            let back = picture(part, Last::Nothing);
            let front = picture(part, Last::Cover);
            let brightest = back
                .px
                .iter()
                .flat_map(|p| &p[..3])
                .copied()
                .fold(0.0, f32::max);
            assert!(brightest > 0.2, "nothing was drawn");
            for (a, b) in back.px.iter().zip(&front.px) {
                for (a, b) in a[..3].iter().zip(&b[..3]) {
                    assert!((a - b).abs() < 0.01 * brightest, "{a} {b}");
                }
            }
        }
    }

    #[test]
    fn a_layer_knows_how_much_it_covers() {
        let image = picture(Part::STILL, Last::Cover);
        let covered = |x: usize, y: usize| image.px[y * 240 + x][3];
        assert!(covered(120, 90) > 0.99);
        assert_eq!(covered(3, 3), 0.0);
    }
}
