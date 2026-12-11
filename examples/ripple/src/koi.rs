//! Model the fish in local coordinates. X runs from nose to tail,
//! Y is the signed distance from the spine.

use std::array::from_fn;
use std::f64::consts::{PI, TAU};

use fframes::svgr;
use kurbo::{BezPath, Point};

use crate::drawing::{
    CENTER,
    Ends::{self, Closed, Open},
    GOLD, LIGHT, Layer, Style, data, dot, glint, handle, layers, noise, smoothstep, spline, stroke,
};

#[derive(Clone, Copy)]
pub enum Coat {
    Red,
    Gold,
}

impl Coat {
    fn offset(self) -> f64 {
        match self {
            Self::Red => 0.,
            Self::Gold => 1.,
        }
    }
}

pub struct Koi {
    coat: Coat,
    orbit: f64,
    beat: f64,
    scale: f64,
    spine: Vec<Point>,
}

// Mirror these control points around the spine, sharing the point at the nose.
const FLANK: &[(f64, f64)] = &[
    (0., 0.),
    (3., 19.),
    (15., 34.),
    (38., 49.),
    (68., 60.),
    (113., 77.),
    (158., 85.),
    (206., 83.),
    (252., 76.),
    (316., 62.),
    (375., 46.),
    (430., 29.),
    (478., 20.),
    (506., 20.),
    (520., 13.),
];
const OUTLINE_LEN: usize = 2 * FLANK.len() - 1;
const NOSE: i32 = 11;

impl Koi {
    pub fn new(coat: Coat, orbit: f64) -> Self {
        let offset = coat.offset();
        let scale = 1. - 0.095 * offset;
        let beat = orbit * 8. + 1.8 * offset + 0.72 * (2. * orbit + 0.3 * offset).sin();
        let mut angle = orbit - 0.95 + offset * PI + 0.24 * (2. * orbit + 0.85 * offset).sin();
        let route = |a: f64| {
            let radius =
                302. + 57. * (2. * a + 1.1 + 1.8 * offset).sin() + 24. * (3. * a - offset).sin();
            CENTER + (radius * a.cos(), (radius + 76.) * a.sin())
        };

        // Walk backwards in equal arc-length steps, adding a lateral wave
        // that grows towards the tail. Continue past the fins for the wake.
        let samples = 1 - NOSE..890;
        let mut spine = Vec::with_capacity(samples.len());
        for x in samples.map(f64::from) {
            let p = route(angle);
            let step = route(angle - 0.002) - p;
            let distance = step.length();
            let amplitude = 3. + 49. * smoothstep((x - 105.) / 590.);
            let wave = amplitude * (beat - x * 0.0105).sin();
            spine.push(p + step.turn_90() * (wave / distance));
            angle -= 0.002 * scale / distance;
        }
        Self {
            coat,
            orbit,
            beat,
            scale,
            spine,
        }
    }

    /// Map a local point onto the swimming fish using the tangent and normal.
    fn at(&self, x: f64, y: f64) -> Point {
        let index = (x + f64::from(NOSE)).clamp(1., (self.spine.len() - 2) as f64);
        let i = index as usize;
        let tangent = (self.spine[i + 1] - self.spine[i - 1]) * 0.5;
        self.spine[i]
            + tangent * index.fract()
            + tangent.turn_90() * (y * self.scale / tangent.length())
    }

    fn shape<const N: usize>(&self, knots: [(f64, f64); N], ends: Ends) -> BezPath {
        spline(&knots.map(|(x, y)| self.at(x, y)), ends)
    }

    fn outline(&self) -> [Point; OUTLINE_LEN] {
        from_fn(|i| {
            let (x, y) = FLANK[i.min(OUTLINE_LEN - i)];
            self.at(x, if i < FLANK.len() { y } else { -y })
        })
    }

    /// Both views of the pond share one outline per fish during a reveal.
    pub fn clip(&self) -> Layer {
        let d = data(&spline(&self.outline(), Closed));
        match self.coat {
            Coat::Red => svgr!(<clipPath id="red"><path id="red-koi" d={d}/></clipPath>),
            Coat::Gold => svgr!(<clipPath id="gold"><path id="gold-koi" d={d}/></clipPath>),
        }
    }

    pub fn draw(&self, style: Style) -> Layer {
        let (body, clip, shade) = match self.coat {
            Coat::Red => ("#red-koi", "url(#red)", "#9a3851"),
            Coat::Gold => ("#gold-koi", "url(#gold)", "#94280e"),
        };
        let (fill, edge, silk) = match (style, self.coat) {
            (Style::Ink, _) => ("#072339", LIGHT, "#143449"),
            (Style::Paint, Coat::Red) => ("#fff7e3", "#814138", "url(#silk)"),
            (Style::Paint, Coat::Gold) => ("#ffbb3c", "#713523", "url(#amber)"),
        };
        let painted = style == Style::Paint;
        svgr!(
            {painted.then(|| shadow(body))}
            {self.fins(-1., silk)}
            {self.fins(1., silk)}
            <use href={body} fill={fill} stroke={edge} stroke-width="3"/>
            <g clip-path={clip}>
                {self.spots(style)}
                {self.scales(style)}
                {painted.then(|| glaze(body, shade))}
                {self.freckles()}
                {self.face(style, edge)}
            </g>
            {self.dorsal(style.pick(silk, fill), edge)}
            {self.barbels()}
            {if painted { self.highlights() } else { self.handles() }}
        )
    }

    fn fins(&self, side: f64, silk: &'static str) -> Layer {
        svgr!(
            {self.wake(side)}
            {self.fin(side, silk, (118., 58.), 176., 106.)}
            {self.fin(side, silk, (301., 47.), 108., 52.)}
            {self.fin(side, silk, (395., 30.), 62., 25.)}
            {self.tail(side, silk)}
        )
    }

    fn wake(&self, side: f64) -> Layer {
        let count = if side > 0. { 4 } else { 2 };
        layers(0..count, |i| {
            let lane = f64::from(i);
            let knots: [_; 22] = from_fn(|j| {
                let x = 50. + lane * 47. + j as f64 * (24. + lane * 3.);
                let spread = 78.
                    + 28. * lane
                    + 75. * smoothstep(x / 285.)
                    + 10. * (x * 0.021 + self.orbit * 3.).sin();
                let radial = self.at(x, 0.) - CENTER;
                CENTER + radial * (1. + side * spread / radial.length().max(285.))
            });
            let color = if i == 1 { GOLD } else { "#affff5" };
            stroke(&spline(&knots, Open), color, 1.35, 0.27)
        })
    }

    fn fin(
        &self,
        side: f64,
        silk: &'static str,
        (x, y): (f64, f64),
        length: f64,
        span: f64,
    ) -> Layer {
        let flap = (self.beat + side + x * 0.01).sin();
        let rim = |t: f64| {
            (
                x + length * (1. - 0.58 * t + 0.045 * (t * 21.).sin() * t) - flap * 13.,
                side * (y + span * (0.84 - 0.65 * t + 0.25 * (t * PI).sin() + 0.20 * flap)),
            )
        };
        let mut knots = vec![
            self.at(x, y * side),
            self.at(x + length * 0.15, (y + span * 0.44) * side),
            self.at(x + length * 0.54, (y + span * (0.88 + 0.12 * flap)) * side),
        ];
        for i in 0..=16 {
            let (x, y) = rim(f64::from(i) / 16.);
            knots.push(self.at(x, y));
        }
        knots.push(self.at(x + 40., y * side));
        let rays = layers(1..=9, |i| {
            let t = f64::from(i) / 11.;
            let end = rim(t);
            let bend = end.1 * 0.55 + side * (0.45 * y + span * 0.15 * (1. - t));
            let knots = [(x + 21. * t, side * y), (x + length * 0.38, bend), end];
            let ray = self.shape(knots, Open);
            stroke(&ray, if i % 3 == 0 { GOLD } else { LIGHT }, 1.3, 0.65)
        });
        svgr!(
            <path d={data(&spline(&knots, Closed))} fill={silk} stroke={LIGHT} stroke-width="1.9" opacity=".91"/>
            {rays}
        )
    }

    fn tail(&self, side: f64, silk: &'static str) -> Layer {
        // Across the lobe, then along a ray from the root to the fluted edge.
        let point = |across: f64, along: f64| {
            let tip =
                805. - 174. * across + 6. * (across * 28.).sin() + 18. * (self.beat + side).cos();
            let x = 495. + along * (tip - 495.);
            let width =
                17. + 81. * smoothstep((x - 494.) / 190.) - 25. * smoothstep((x - 675.) / 127.);
            let flutter = 9. * (self.beat - x * 0.02 + side).sin() * along;
            self.at(x, side * (1. - across) * (width + flutter))
        };
        let ray = |t| -> [Point; 9] { from_fn(|i| point(t, i as f64 / 8.)) };
        let mut knots = ray(0.).to_vec();
        knots.extend((1..24).map(|i| point(f64::from(i) / 24., 1.)));
        knots.extend(ray(1.).into_iter().rev());
        let rays = layers(0..14, |i| {
            let (color, width) = if i % 4 == 0 {
                (GOLD, 2.1)
            } else {
                (LIGHT, 1.1)
            };
            stroke(&spline(&ray(f64::from(i) / 15.), Open), color, width, 0.7)
        });
        svgr!(
            <path d={data(&spline(&knots, Closed))} fill={silk} stroke={LIGHT} stroke-width="1.6" opacity=".93"/>
            {rays}
        )
    }

    fn spots(&self, style: Style) -> Layer {
        // Center and radii of each patch, in body coordinates.
        const RED: &[(f64, f64, f64, f64)] = &[
            (60., -5., 52., 46.),
            (169., 50., 65., 68.),
            (214., -43., 58., 45.),
            (314., -8., 47., 72.),
            (400., 32., 34., 28.),
            (450., -15., 19., 22.),
        ];
        const GOLDEN: &[(f64, f64, f64, f64)] = &[
            (85., 47., 57., 36.),
            (128., -54., 32., 36.),
            (189., 3., 49., 102.),
            (279., 62., 39., 40.),
            (320., -47., 48., 46.),
            (406., -8., 37., 49.),
            (484., 11., 16., 22.),
        ];
        let (spots, pigment) = match self.coat {
            Coat::Red => (RED, "url(#scarlet)"),
            Coat::Gold => (GOLDEN, "url(#sumi)"),
        };
        layers(spots.iter().enumerate(), |(i, &(x, y, rx, ry))| {
            let knots: [_; 44] = from_fn(|j| {
                let angle = j as f64 * TAU / 44.;
                let radius = 1.
                    + 0.15 * (3. * angle + i as f64).sin()
                    + 0.097 * (5. * angle - self.coat.offset()).cos()
                    + 0.058 * (13. * angle).sin()
                    + 0.03 * (19. * angle).cos();
                self.at(x + rx * radius * angle.cos(), y + ry * radius * angle.sin())
            });
            svgr!(<path d={data(&spline(&knots, Closed))} fill={style.pick(pigment, "#1b4655")}
                        stroke={style.pick("none", GOLD)} stroke-width="1.2"/>)
        })
    }

    /// Batch the scallops by color so each row doesn't need dozens of SVG elements.
    fn scales(&self, style: Style) -> Layer {
        let mut paths: [BezPath; 3] = Default::default();
        for row in 0..24 {
            let x = 145. + f64::from(row) * 15.;
            let width = 94. - (x - 220.).max(0.) * 0.22;
            for col in -5..=5 {
                let y = f64::from(2 * col + row % 2) * 11.5;
                if y.abs() <= width {
                    let index = (noise(row * 11 + col) * 3.) as usize;
                    paths[index].move_to(self.at(x, y - 11.5));
                    paths[index].quad_to(self.at(x + 31., y), self.at(x, y + 11.5));
                }
            }
        }
        let colors = [(LIGHT, 0.53), ("#813329", 0.19), ("#ef9f39", 0.45)];
        layers(paths.iter().zip(colors), |(path, paint)| {
            let (color, alpha) = style.pick(paint, (GOLD, 0.55));
            stroke(path, color, 1.65, alpha)
        })
    }

    fn freckles(&self) -> Layer {
        layers(0..105, |i| {
            let p = self.at(32. + noise(i + 340) * 459., (noise(i + 635) - 0.5) * 145.);
            let size = 0.5 + 3.4 * noise(i + 75).powi(4);
            dot(p, size, if i % 2 == 0 { LIGHT } else { GOLD }, 0.6)
        })
    }

    fn face(&self, style: Style, edge: &'static str) -> Layer {
        let cheek = self.shape(
            [
                (30., -13.),
                (62., -29.),
                (123., -38.),
                (170., -33.),
                (128., -26.),
                (88., -24.),
            ],
            Closed,
        );
        let mouth = self.shape(
            [(13., -33.), (6., -17.), (5., 0.), (6., 17.), (13., 33.)],
            Open,
        );
        let eyes = layers([-1., 1.], |side| {
            let gill = |dx| {
                let knots = [(89., 73.), (122., 61.), (136., 43.), (138., 23.)];
                self.shape(knots.map(|(x, y)| (x + dx, y * side)), Open)
            };
            let eye = self.at(58., 48. * side);
            svgr!(
                {stroke(&gill(0.), edge, 2., 0.85)}
                {stroke(&gill(-4.), LIGHT, 2., 0.85)}
                {dot(eye, 10.6, edge, 1.)}
                {dot(eye, 8.6, GOLD, 1.)}
                {dot(eye, 6.4, "#071629", 1.)}
                {dot(eye - (2., 2.5), 2.2, "white", 1.)}
                {dot(self.at(26., 19. * side), 2.8, edge, 0.94)}
            )
        });
        svgr!(
            <path d={data(&cheek)} fill={LIGHT} opacity={style.pick(0.42, 0.15)}/>
            {eyes}
            {stroke(&mouth, edge, 2., 0.68)}
        )
    }

    fn dorsal(&self, fill: &'static str, edge: &'static str) -> Layer {
        let fin = self.shape(
            [
                (171., 0.),
                (227., 17.),
                (302., 19.),
                (381., 11.),
                (410., 2.),
                (314., -3.),
                (225., -4.),
            ],
            Closed,
        );
        let rays = layers(0..10, |i| {
            let x = 181. + f64::from(i) * 18.;
            let tip = (x + 41., 16. * ((x - 132.) * PI / 270.).sin());
            let ray = self.shape([(x, 0.), (x + 27., 8.), tip], Open);
            stroke(&ray, LIGHT, 1.4, 0.81)
        });
        svgr!(<path d={data(&fin)} fill={fill} stroke={edge} stroke-width="1.3" opacity=".91"/>{rays})
    }

    fn barbels(&self) -> Layer {
        layers([-1., 1.], |side| {
            let tip = (75., side * (71. + 5. * self.beat.cos()));
            let path = self.shape(
                [(11., 27. * side), (16., 47. * side), (45., 66. * side), tip],
                Open,
            );
            stroke(&path, LIGHT, 2.3, 1.)
        })
    }

    fn handles(&self) -> Layer {
        let outline = self.outline();
        layers([2, 6, 9, 12, 18, 21, 25], |i| {
            let p = outline[i];
            let tangent = handle(outline[i - 1], outline[i + 1]);
            let (a, b) = (p - tangent, p + tangent);
            svgr!(
                <line x1={a.x} y1={a.y} x2={b.x} y2={b.y} stroke="#73eddd" stroke-width="1.8"/>
                {dot(a, 4.5, "#73eddd", 1.)}
                {dot(b, 4.5, "#73eddd", 1.)}
                <rect x={p.x - 6.} y={p.y - 6.} width="12" height="12"
                      fill="#16374c" stroke="#ffcc70" stroke-width="2"/>
            )
        })
    }

    fn highlights(&self) -> Layer {
        layers(0..7, |i| {
            let phase = 4. * self.orbit - 0.43 * f64::from(i) + self.coat.offset() * PI;
            let p = self.at(75. + 53. * f64::from(i), -27.);
            glint(p, 16. * phase.cos().max(0.).powi(27))
        })
    }
}

fn shadow(body: &'static str) -> Layer {
    layers((1..=5).rev(), |i| {
        svgr!(<use href={body} transform="translate(25 43)" fill="#001929" stroke="#041e30"
                   stroke-width={13 * i} opacity=".115"/>)
    })
}

fn glaze(body: &'static str, shade: &'static str) -> Layer {
    let coats = [(86, 0.06), (46, 0.08), (23, 0.13), (9, 0.2)];
    layers(
        coats,
        |(width, opacity)| svgr!(<use href={body} fill="none" stroke={shade} stroke-width={width} opacity={opacity}/>),
    )
}
