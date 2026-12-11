#[cfg(all(feature = "renderer", not(target_arch = "wasm32")))]
use fframes::usvgr::svgtree::svgrtypes::PathSegment;
use fframes::{Svgr, Transform, svgr};
use kurbo::{BezPath, Point, Vec2};

pub type Layer = Svgr<'static>;

pub const CENTER: Point = Point::new(540., 675.);
pub const GOLD: &str = "#ffc873";
pub const LIGHT: &str = "#fff6ce";

/// Collect sibling elements in drawing order, without an extra group.
pub fn layers<T>(items: impl IntoIterator<Item = T>, draw: impl FnMut(T) -> Layer) -> Layer {
    items.into_iter().map(draw).collect()
}

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    Paint,
    Ink,
}

impl Style {
    pub fn pick<T>(self, paint: T, ink: T) -> T {
        match self {
            Self::Paint => paint,
            Self::Ink => ink,
        }
    }
}

/// Stable variation per scale, petal or glint, independent of frame order.
pub fn noise(seed: i32) -> f64 {
    ((f64::from(seed) * 73.198 + 3.).sin() * 78_915.423).rem_euclid(1.)
}

pub fn smoothstep(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub fn place(p: Point, degrees: f64, scale: f64) -> Transform {
    Transform {
        rotate: degrees.into(),
        scale: scale.into(),
        ..Transform::translate(p.x, p.y)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Ends {
    Open,
    Closed,
}

/// Offset from a Catmull–Rom knot to its outgoing Bézier handle.
pub fn handle(prev: Point, next: Point) -> Vec2 {
    (next - prev) / 6.
}

pub fn spline(knots: &[Point], ends: Ends) -> BezPath {
    let n = knots.len() as isize;
    let knot = |i: isize| match ends {
        Ends::Closed => knots[i.rem_euclid(n) as usize],
        Ends::Open => knots[i.clamp(0, n - 1) as usize],
    };
    let segments = if ends == Ends::Closed { n } else { n - 1 };
    let mut path = BezPath::with_capacity(knots.len() + 2);
    path.move_to(knots[0]);
    for i in 0..segments {
        let (a, b) = (knot(i), knot(i + 1));
        path.curve_to(a + handle(knot(i - 1), b), b - handle(a, knot(i + 2)), b);
    }
    if ends == Ends::Closed {
        path.close_path();
    }
    path
}

/// Pass moving curves directly to the native renderer as the path's `d` attribute.
#[cfg(all(feature = "renderer", not(target_arch = "wasm32")))]
pub fn data(path: &BezPath) -> Vec<PathSegment> {
    use kurbo::PathEl::*;

    let abs = true;
    path.iter()
        .map(|el| match el {
            MoveTo(Point { x, y }) => PathSegment::MoveTo { abs, x, y },
            LineTo(Point { x, y }) => PathSegment::LineTo { abs, x, y },
            QuadTo(a, Point { x, y }) => PathSegment::Quadratic {
                abs,
                x1: a.x,
                y1: a.y,
                x,
                y,
            },
            CurveTo(a, b, Point { x, y }) => PathSegment::CurveTo {
                abs,
                x1: a.x,
                y1: a.y,
                x2: b.x,
                y2: b.y,
                x,
                y,
            },
            ClosePath => PathSegment::ClosePath { abs },
        })
        .collect()
}

// The editor sends SVG to the DOM, which needs the serialized attribute.
#[cfg(any(not(feature = "renderer"), target_arch = "wasm32"))]
pub fn data(path: &BezPath) -> String {
    path.to_svg()
}

pub fn stroke(path: &BezPath, color: &'static str, width: f64, opacity: f64) -> Layer {
    svgr!(<path d={data(path)} fill="none" stroke={color} stroke-width={width} opacity={opacity}/>)
}

pub fn dot(p: Point, radius: f64, color: &'static str, opacity: f64) -> Layer {
    svgr!(<circle cx={p.x} cy={p.y} r={radius} fill={color} opacity={opacity}/>)
}

pub fn ring(p: Point, radius: f64, color: &'static str, width: f64, opacity: f64) -> Layer {
    if radius <= 0. {
        return Layer::empty();
    }
    svgr!(<circle cx={p.x} cy={p.y} r={radius} fill="none"
                  stroke={color} stroke-width={width} opacity={opacity}/>)
}

pub fn glint(p: Point, size: f64) -> Layer {
    if size < 0.9 {
        return Layer::empty();
    }
    svgr!(
        <g transform={place(p, 0., size)}>
            <circle r="2.3" fill="url(#spark)" opacity=".75"/>
            <path fill="#fffadc" d="M0 -1.35Q.05 -.07 .91 0Q.07 .07 0 1.35Q-.06 .07 -.91 0Q-.06 -.08 0 -1.35"/>
        </g>
    )
}

pub fn gradients() -> Layer {
    svgr!(
        <linearGradient id="scarlet" x2=".3" y2="1">
            <stop stop-color="#ff862e"/><stop offset=".55" stop-color="#fa3822"/><stop offset="1" stop-color="#bf132a"/>
        </linearGradient>
        <linearGradient id="sumi" x2=".3" y2="1">
            <stop stop-color="#324c5a"/><stop offset=".55" stop-color="#192332"/><stop offset="1" stop-color="#090c1b"/>
        </linearGradient>
        <linearGradient id="bloom" x2=".3" y2="1">
            <stop stop-color="#fff4c6"/><stop offset=".55" stop-color="#ffadb4"/><stop offset="1" stop-color="#f54c72"/>
        </linearGradient>
        <linearGradient id="pad" x2=".3" y2="1">
            <stop stop-color="#75be88"/><stop offset=".55" stop-color="#1c8574"/><stop offset="1" stop-color="#003943"/>
        </linearGradient>
        <linearGradient id="silk" x2=".3" y2="1">
            <stop stop-color="#fffadb"/><stop offset=".55" stop-color="#d7ffed" stop-opacity=".36"/>
            <stop offset="1" stop-color="#ffae83" stop-opacity=".77"/>
        </linearGradient>
        <linearGradient id="amber" x2=".3" y2="1">
            <stop stop-color="#fff5b9"/><stop offset=".55" stop-color="#ffb44c" stop-opacity=".36"/>
            <stop offset="1" stop-color="#ff6d43" stop-opacity=".77"/>
        </linearGradient>
        <radialGradient id="jade" cx=".36" cy=".32" r=".74">
            <stop stop-color="#1ccbad" stop-opacity=".71"/><stop offset=".58" stop-color="#005269" stop-opacity=".65"/>
            <stop offset="1" stop-color="#03192c" stop-opacity=".94"/>
        </radialGradient>
        <radialGradient id="night" r=".72">
            <stop stop-color="#123c51"/><stop offset="1" stop-color="#040c24"/>
        </radialGradient>
        <radialGradient id="spark">
            <stop stop-color="#ffd583" stop-opacity=".65"/><stop offset="1" stop-color="#ffcc74" stop-opacity="0"/>
        </radialGradient>
    )
}
