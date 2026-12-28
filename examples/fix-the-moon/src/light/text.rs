//! Letters that stand in the world and shine like everything else in it.

use std::{collections::HashMap, sync::LazyLock};

use rayon::prelude::*;
use ttf_parser::{Face, OutlineBuilder};

use super::image::Image;

/// The width of a letter and the height of capitals, as shares of the font size.
pub const ADVANCE: f32 = 0.6;
pub const CAPITAL: f32 = 0.73;

type Outline = Vec<Vec<[f32; 2]>>;

pub static LETTERS: LazyLock<HashMap<char, Outline>> = LazyLock::new(|| {
    let face = Face::parse(include_bytes!("../../media/JetBrainsMono-Regular.ttf"), 0)
        .expect("the font in the media folder");
    let em = f32::from(face.units_per_em());
    (' '..='~')
        .chain(['·', '…', '×', '→', '●'])
        .filter_map(|c| {
            let mut pen = Pen {
                scale: 1.0 / em,
                ..Default::default()
            };
            face.outline_glyph(face.glyph_index(c)?, &mut pen)?;
            Some((c, pen.outline))
        })
        .collect()
});

#[derive(Default)]
struct Pen {
    scale: f32,
    at: [f32; 2],
    outline: Outline,
}

impl Pen {
    fn curve(&mut self, to: [f32; 2], f: impl Fn(f32) -> [f32; 2]) {
        const STEPS: usize = 8;
        for k in 1..=STEPS {
            let p = f(k as f32 / STEPS as f32);
            self.push(p);
        }
        self.at = to;
    }

    fn push(&mut self, p: [f32; 2]) {
        if let Some(contour) = self.outline.last_mut() {
            contour.push([p[0] * self.scale, p[1] * self.scale]);
        }
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.outline.push(Vec::new());
        self.push([x, y]);
        self.at = [x, y];
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.push([x, y]);
        self.at = [x, y];
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let [x0, y0] = self.at;
        self.curve([x, y], |t| {
            let u = 1.0 - t;
            [
                u * u * x0 + 2.0 * u * t * x1 + t * t * x,
                u * u * y0 + 2.0 * u * t * y1 + t * t * y,
            ]
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let [x0, y0] = self.at;
        self.curve([x, y], |t| {
            let u = 1.0 - t;
            let (a, b, c, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
            [
                a * x0 + b * x1 + c * x2 + d * x,
                a * y0 + b * y1 + c * y2 + d * y,
            ]
        });
    }

    fn close(&mut self) {}
}

/// The outlines of a line of text. `place` turns the font's units, one per font size with
/// Y up, into pixels.
pub fn outlines(text: &str, place: impl Fn([f32; 2]) -> [f32; 2]) -> Outline {
    text.chars()
        .enumerate()
        .filter_map(|(i, c)| Some((i, LETTERS.get(&c)?)))
        .flat_map(|(i, outline)| {
            let x = i as f32 * ADVANCE;
            outline
                .iter()
                .map(|contour| contour.iter().map(|p| place([p[0] + x, p[1]])).collect())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A rectangle with round corners around `[x, y]`, turned by `angle`.
pub fn block([x, y]: [f32; 2], [w, h]: [f32; 2], round: f32, angle: f32) -> Vec<[f32; 2]> {
    let round = round.min(w * 0.5).min(h * 0.5);
    let (s, c) = angle.sin_cos();
    (0..32)
        .map(|i| {
            let a = (i as f32 + 0.5) / 32.0 * std::f32::consts::TAU;
            let px = a.cos().signum() * (w * 0.5 - round) + a.cos() * round;
            let py = a.sin().signum() * (h * 0.5 - round) + a.sin() * round;
            [x + px * c - py * s, y + px * s + py * c]
        })
        .collect()
}

/// Fills polygons with exact coverage. `shade` gives the light at a pixel and how opaque
/// it is. `far` is written into the last channel.
pub fn fill(
    image: &mut Image,
    polygons: &Outline,
    far: Option<f32>,
    shade: impl Fn(f32, f32) -> [f32; 4] + Sync,
) {
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for [x, y] in polygons.iter().flatten() {
        (x0, y0) = (x0.min(*x), y0.min(*y));
        (x1, y1) = (x1.max(*x), y1.max(*y));
    }
    let top = y0.floor().max(0.0);
    let bottom = y1.ceil().min(image.height as f32);
    if top >= bottom || x1 < 0.0 || x0 > image.width as f32 {
        return;
    }
    let (left, width) = (x0.floor(), (x1.ceil() - x0.floor()) as usize + 3);
    if width > 60_000 {
        return;
    }
    let (top, rows) = (top as usize, (bottom - top) as usize);
    // The signed area each edge adds to the pixels of its rows, summed along the row.
    let mut area = vec![0.0f32; width * rows];
    for polygon in polygons {
        for (i, a) in polygon.iter().enumerate() {
            let b = polygon[(i + 1) % polygon.len()];
            edge(
                &mut area,
                width,
                rows,
                [a[0] - left, a[1] - top as f32],
                [b[0] - left, b[1] - top as f32],
            );
        }
    }
    let image_width = image.width;
    image.px[top * image_width..(top + rows) * image_width]
        .par_chunks_mut(image_width)
        .zip(area.par_chunks(width))
        .enumerate()
        .for_each(|(row, (line, area))| {
            let mut sum = 0.0;
            for (i, a) in area.iter().enumerate() {
                sum += a;
                let x = left + i as f32;
                let cover = sum.abs().min(1.0);
                if cover < 0.002 || x < 0.0 || x >= image_width as f32 {
                    continue;
                }
                let c = shade(x + 0.5, (top + row) as f32 + 0.5);
                let alpha = c[3] * cover;
                let out = &mut line[x as usize];
                for k in 0..3 {
                    out[k] = c[k] * alpha + out[k] * (1.0 - alpha);
                }
                if let Some(far) = far
                    && alpha > 0.02
                {
                    out[3] = far;
                }
            }
        });
}

fn edge(area: &mut [f32], width: usize, rows: usize, a: [f32; 2], b: [f32; 2]) {
    if a[1] == b[1] {
        return;
    }
    let (sign, a, b) = if a[1] < b[1] {
        (1.0, a, b)
    } else {
        (-1.0, b, a)
    };
    let slope = (b[0] - a[0]) / (b[1] - a[1]);
    let first = a[1].max(0.0);
    let last = b[1].min(rows as f32);
    let mut y = first;
    while y < last {
        let row = y as usize;
        let next = ((row + 1) as f32).min(last);
        let height = next - y;
        let xa = a[0] + (y - a[1]) * slope;
        let xb = a[0] + (next - a[1]) * slope;
        let (xa, xb) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let (xa, xb) = (xa.max(0.0), xb.max(0.0));
        let line = &mut area[row * width..(row + 1) * width];
        let (from, to) = (xa.floor(), xb.ceil().max(xa.floor() + 1.0));
        if to - from <= 1.0 {
            // Inside one pixel.
            let i = (from as usize).min(width - 2);
            let right = 1.0 - (f32::midpoint(xa, xb) - from);
            line[i] += sign * height * right;
            line[i + 1] += sign * height * (1.0 - right);
        } else {
            let per = height / (xb - xa);
            let mut done = 0.0;
            for i in from as usize..to as usize {
                let l = (i as f32).max(xa);
                let r = ((i + 1) as f32).min(xb);
                // The part of the edge in this pixel, and the area to its right.
                let part = (r - l) * per;
                let right = (i + 1) as f32 - f32::midpoint(l, r);
                let covered = part * right;
                let i = i.min(width - 2);
                line[i] += sign * (covered + done);
                done = part - covered;
            }
            line[(to as usize).min(width - 1)] += sign * done;
        }
        y = next;
    }
}
