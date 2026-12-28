//! Small helpers for `svgr!`.

use fframes::{Color, Svgr, usvgr::svgtree::svgrtypes::PathSegment};
use kurbo::{BezPath, PathEl, Point};

pub type Layer = Svgr<'static>;

/// Pass curves directly to the renderer, without a trip through text.
pub fn data(path: &BezPath) -> Vec<PathSegment> {
    let abs = true;
    path.iter()
        .map(|el| match el {
            PathEl::MoveTo(Point { x, y }) => PathSegment::MoveTo { abs, x, y },
            PathEl::LineTo(Point { x, y }) => PathSegment::LineTo { abs, x, y },
            PathEl::QuadTo(a, Point { x, y }) => PathSegment::Quadratic {
                abs,
                x1: a.x,
                y1: a.y,
                x,
                y,
            },
            PathEl::CurveTo(a, b, Point { x, y }) => PathSegment::CurveTo {
                abs,
                x1: a.x,
                y1: a.y,
                x2: b.x,
                y2: b.y,
                x,
                y,
            },
            PathEl::ClosePath => PathSegment::ClosePath { abs },
        })
        .collect()
}

/// A smooth line through `knots` (Catmull-Rom), closed when `closed`.
pub fn spline(path: &mut BezPath, knots: &[Point], closed: bool) {
    let n = knots.len() as isize;
    let knot = |i: isize| {
        if closed {
            knots[i.rem_euclid(n) as usize]
        } else {
            knots[i.clamp(0, n - 1) as usize]
        }
    };
    path.move_to(knots[0]);
    for i in 0..if closed { n } else { n - 1 } {
        let (a, b) = (knot(i), knot(i + 1));
        path.curve_to(a + (b - knot(i - 1)) / 6.0, b - (knot(i + 2) - a) / 6.0, b);
    }
    if closed {
        path.close_path();
    }
}

pub type Rgb = [f32; 3];

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

pub const fn rgb(hex: u32) -> Rgb {
    [
        ((hex >> 16) & 255) as f32,
        ((hex >> 8) & 255) as f32,
        (hex & 255) as f32,
    ]
}

pub fn color(c: Rgb) -> Color {
    Color::rgb(c[0].round() as u8, c[1].round() as u8, c[2].round() as u8)
}
