use fframes::{Svgr, svgr};
use std::fmt::Write;

pub type Ink = &'static str;
pub const BLUE: Ink = "#64dbef";
pub const GOLD: Ink = "#ffdc75";
pub const RED: Ink = "#fc8a79";
pub const GREEN: Ink = "#9ae3ab";
pub const WHITE: Ink = "#f6f5f0";
pub const GREY: Ink = "#a4bacd";
pub const GRID: Ink = "#243440";
pub const BG: Ink = "#090e16";
pub const M: Ink = "STIX Two Math";
pub const S: Ink = "STIX Two Text";
pub const D: Ink = "DM Sans";
pub fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}
pub fn unit(t: f64, a: f64, b: f64) -> f64 {
    ((t - a) / (b - a)).clamp(0., 1.)
}
pub fn ease(t: f64, a: f64, b: f64) -> f64 {
    let z = unit(t, a, b);
    z * z * (3. - 2. * z)
}
#[derive(Default)]
pub struct Canvas(pub Vec<Svgr<'static>>);
impl Canvas {
    pub fn group(&mut self, o: f64, func: impl FnOnce(&mut Canvas)) {
        if o <= 0.001 {
            return;
        }
        if o >= 0.999 {
            func(self);
            return;
        }
        let mut g = Canvas::default();
        func(&mut g);
        self.0.push(svgr!(<g opacity={o}>{g.0}</g>));
    }
    pub fn text(
        &mut self,
        x: f64,
        y: f64,
        h: f64,
        font: Ink,
        color: Ink,
        anchor: Ink,
        s: impl ToString,
    ) {
        let value = s.to_string();
        self.0.push(svgr!(<text x={x} y={y} font-family={font} font-size={h} fill={color} text-anchor={anchor}>{value}</text>));
    }
    pub fn txt(&mut self, x: f64, y: f64, h: f64, font: Ink, color: Ink, s: impl ToString) {
        self.text(x, y, h, font, color, "middle", s)
    }
    pub fn line(&mut self, x: f64, y: f64, a: f64, b: f64, w: f64, color: Ink) {
        self.0.push(svgr!(<line x1={x} y1={y} x2={a} y2={b} stroke={color} stroke-width={w} stroke-linecap="round"/>));
    }
    pub fn dash(&mut self, x: f64, y: f64, a: f64, b: f64, color: Ink) {
        if (x - a).hypot(y - b) < 0.1 {
            return;
        }
        self.0.push(svgr!(<line x1={x} y1={y} x2={a} y2={b} stroke={color} stroke-width="2" stroke-dasharray="8 10"/>));
    }
    pub fn path(&mut self, d: String, w: f64, color: Ink) {
        self.0.push(svgr!(<path d={d} fill="none" stroke={color} stroke-width={w} stroke-linejoin="round" stroke-linecap="round"/>));
    }
    pub fn disk(&mut self, x: f64, y: f64, r: f64, color: Ink, o: f64) {
        self.0
            .push(svgr!(<circle cx={x} cy={y} r={r} fill={color} fill-opacity={o}/>));
    }
    pub fn ring(&mut self, x: f64, y: f64, r: f64, color: Ink, o: f64) {
        self.0.push(svgr!(<circle cx={x} cy={y} r={r} fill="none" stroke={color} stroke-opacity={o} stroke-width="2.4"/>));
    }
    pub fn band(&mut self, x: f64, y: f64, w: f64, h: f64, color: Ink, o: f64) {
        self.0
            .push(svgr!(<rect x={x} y={y} width={w} height={h} fill={color} fill-opacity={o}/>));
    }
    pub fn dot(&mut self, x: f64, y: f64, r: f64, color: Ink) {
        self.disk(x, y, r * 2.15, color, 0.06);
        self.disk(x, y, r * 1.47, color, 0.12);
        self.disk(x, y, r + 2., BG, 1.);
        self.disk(x, y, r, color, 1.);
        self.disk(x - r * 0.29, y - r * 0.32, r * 0.23, WHITE, 0.75);
    }
    pub fn flash(&mut self, x: f64, y: f64, t: f64) {
        if (0.0..1.).contains(&t) {
            self.ring(x, y, 20. + 64. * t, GOLD, 1. - t);
        }
    }
    pub fn arrow(&mut self, x: f64, y: f64, a: f64, b: f64, w: f64, col: Ink) {
        let len = (a - x).hypot(b - y);
        if len < 3. {
            return;
        }
        let h = (w * 4.3).min(len * 0.65);
        let dx = (a - x) * h / len;
        let dy = (b - y) * h / len;
        self.line(x, y, a - dx * 0.56, b - dy * 0.56, w, col);
        let d = format!(
            "M{a} {b} L{} {} L{} {}Z",
            a - dx + dy * 0.5,
            b - dy - dx * 0.5,
            a - dx - dy * 0.5,
            b - dy + dx * 0.5
        );
        self.0.push(svgr!(<path d={d} fill={col}/>));
    }
    pub fn brace(&mut self, x: f64, z: f64, y: f64, col: Ink) {
        let m = (x + z) / 2.;
        self.path(
            format!(
                "M{x} {y} q0 10 12 10 H{} q12 0 13 10 q1 -10 13 -10 H{} q12 0 12 -10",
                m - 13.,
                z - 12.
            ),
            2.6,
            col,
        );
    }
    pub fn spring(&mut self, x: f64, y: f64, base: f64, r: f64) {
        let width = r * 1.63;
        let pitch = (base - y - r - 22.) / 9.;
        // Draw the back and front halves separately so crossed turns read as a helix.
        let mut front = String::new();
        let mut back = String::new();
        for i in 0..18 {
            let dst = if i % 2 == 0 { &mut back } else { &mut front };
            for j in 0..=16 {
                let q = (i as f64 + j as f64 / 16.) / 2.;
                let angle = q * std::f64::consts::TAU;
                let xx = x + width * angle.cos();
                let yy = y + r + 11. + pitch * q - width * 0.20 * angle.sin();
                let _ = write!(dst, "{}{xx:.2} {yy:.2}", if j == 0 { "M" } else { "L" });
            }
        }
        self.line(x, y + r * 0.65, x + width, y + r + 11., 3.6, GREY);
        self.line(x + width, base - 11., x, base, 3.6, GREY);
        self.path(back, 3.7, "#516578");
        self.path(front, 4.0, "#d1e0eb");
        for j in -5..=5 {
            let a = x + j as f64 * 11.;
            self.line(a, base + 3., a - 9., base + 14., 2., GREY);
        }
        self.line(x - 72., base, x + 72., base, 4., WHITE);
        self.dot(x, y, r, BLUE);
    }
    // Clip each sampled line segment to the graph's vertical range during magnification.
    pub fn plot(
        &mut self,
        x1: f64,
        x2: f64,
        lo: f64,
        hi: f64,
        col: Ink,
        w: f64,
        point: impl Fn(f64) -> f64,
    ) {
        if x2 <= x1 {
            return;
        }
        let mut d = String::new();
        let mut py = point(x1);
        let mut px = x1;
        let n = ((x2 - x1) / 2.).ceil().max(1.) as usize;
        let mut joined = false;
        for i in 1..=n {
            let x = lerp(x1, x2, i as f64 / n as f64);
            let y = point(x);
            if py.max(y) >= lo && py.min(y) <= hi {
                let clip = |xx: f64, yy: f64| {
                    let v = yy.clamp(lo, hi);
                    if yy == v {
                        (xx, yy)
                    } else {
                        (px + (x - px) * (v - py) / (y - py), v)
                    }
                };
                if !joined {
                    let (a, b) = clip(px, py);
                    let _ = write!(d, "M{a:.2} {b:.2}");
                }
                let (a, b) = clip(x, y);
                let _ = write!(d, "L{a:.2} {b:.2}");
            }
            joined = y >= lo && y <= hi;
            px = x;
            py = y;
        }
        if !d.is_empty() {
            self.path(d, w, col);
        }
    }
    pub fn exponent(&mut self, x: f64, y: f64, h: f64, col: Ink) {
        self.text(x, y, h, M, col, "start", "𝑒");
        self.text(
            x + h * 0.49,
            y - h * 0.48,
            h * 0.60,
            M,
            col,
            "start",
            "−0.6𝑡",
        );
    }
}
