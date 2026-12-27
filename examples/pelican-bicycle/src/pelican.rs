//! The pelican and its bicycle. Drawn in bicycle units: the origin is on the road under the
//! bottom bracket, y points down.

use std::{f64::consts::PI, fmt::Write};

use fframes::{Frame, Svgr, animation::Easing, svgr, timeline};

use crate::{Anim, BELL, CATCH, GULP, LEAP, scrolled, travelled};

type P = (f64, f64);

const SIZE: f64 = 0.82;
const STAGE: P = (800., 885.);
const WHEEL: f64 = 150.;
const REAR: P = (-200., -150.);
const FRONT: P = (255., -150.);
const BRACKET: P = (-5., -138.);
const CRANK: f64 = 60.;
const GEAR: f64 = 1.5;
const HIP: P = (-52., -402.);
const THIGH: f64 = 168.;
const SHIN: f64 = 172.;

const FEATHER: &str = "#fffaf2";
const FEATHER_SHADE: &str = "#dccbdc";
const LEG: &str = "#f2913d";
const LEG_FAR: &str = "#b8604a";
const RED: &str = "#dd3b46";
const RED_DARK: &str = "#a3264a";
const TEAL: &str = "#1d9c9c";
const INK: &str = "#33254f";
const STEEL: &str = "#e9e0ea";

fn rotated(p: P, degrees: f64) -> P {
    let (s, c) = degrees.to_radians().sin_cos();
    (p.0 * c - p.1 * s, p.0 * s + p.1 * c)
}

/// The timelines of the performance.
#[derive(Debug)]
pub struct Acting {
    tilt: Anim,
    open: Anim,
    bulge: Anim,
    wide: Anim,
    happy: Anim,
    crouch: Anim,
    wheelie: Anim,
}

/// The performance at one moment.
pub struct Pose {
    t: f64,
    crank: f64,
    bob: f64,
    /// Head tilt in degrees, negative looks up.
    tilt: f64,
    /// How far the beak is open, 0 to 1.
    open: f64,
    /// How full the pouch is.
    bulge: f64,
    /// Eye: wide open in surprise, closed with joy.
    wide: f64,
    happy: f64,
    crouch: f64,
    wheelie: f64,
}

impl Acting {
    pub fn new() -> Self {
        Self {
            tilt: timeline!(
                at 5.9, animate 0. => -9., Easing::Spring { mass: 1.0, stiffness: 160.0, damping: 14.0 },
                at 6.8 => 7.4, animate -9. => -30., Easing::EaseInOut,
                at 7.5, animate -30. => 9., Easing::Spring { mass: 1.0, stiffness: 150.0, damping: 11.0 },
                at 8.35 => 8.6, animate 9. => -24., Easing::EaseOut,
                at 8.95, animate -24. => 0., Easing::Spring { mass: 1.0, stiffness: 120.0, damping: 13.0 },
            ),
            open: timeline!(
                at 6.75 => 7.2, animate 0. => 1., Easing::EaseOut,
                at 7.5 => 7.62, animate 1. => 0., Easing::EaseIn,
            ),
            bulge: timeline!(
                at 7.5, animate 0. => 1., Easing::Spring { mass: 1.0, stiffness: 210.0, damping: 9.0 },
                at 8.5 => 8.8, animate 1. => 0., Easing::EaseInOut,
            ),
            wide: timeline!(
                at 5.85, animate 0. => 1., Easing::Spring { mass: 1.0, stiffness: 300.0, damping: 16.0 },
                at 7.5 => 7.7, animate 1. => 0., Easing::EaseOut,
            ),
            happy: timeline!(
                at 8.8 => 8.95, animate 0. => 1., Easing::EaseOut,
                at 9.35 => 9.45, animate 1. => 0., Easing::EaseIn,
            ),
            crouch: timeline!(
                at 7.5 => 7.58, animate 0. => 0.6, Easing::EaseOut,
                at 7.58, animate 0.6 => 0., Easing::Spring { mass: 1.0, stiffness: 180.0, damping: 10.0 },
                at 9.15 => 9.45, animate 0. => 1., Easing::EaseInOut,
                at 9.5, animate 1. => 0., Easing::Spring { mass: 1.0, stiffness: 200.0, damping: 14.0 },
            ),
            wheelie: timeline!(
                at 9.5, animate 0. => -27., Easing::Spring { mass: 1.0, stiffness: 70.0, damping: 9.0 },
            ),
        }
    }

    pub fn pose(&self, frame: &Frame) -> Pose {
        let at = |anim: &Anim| f64::from(frame.animate(anim));
        let t = f64::from(frame.seconds());
        let crank = travelled(t) / (WHEEL * SIZE * GEAR);
        let crouch = at(&self.crouch);
        Pose {
            t,
            crank,
            bob: 5. * (2. * crank).sin() + 30. * crouch,
            tilt: at(&self.tilt) + 2.5 * (2. * crank - 0.9).sin(),
            open: at(&self.open),
            bulge: at(&self.bulge),
            wide: at(&self.wide),
            happy: at(&self.happy),
            crouch,
            wheelie: at(&self.wheelie),
        }
    }
}

impl Pose {
    /// The head trails the body, so the neck works like a spring.
    fn head(&self) -> P {
        (
            118. + 3. * (2. * self.crank - 1.3).sin() - 0.5 * self.tilt.min(0.) + 14. * self.crouch,
            -742. + 0.35 * self.bob + 26. * self.crouch,
        )
    }

    fn stage(&self) -> P {
        (STAGE.0 + travelled(self.t) - scrolled(self.t), STAGE.1)
    }
}

/// Knee between two joints, bent forward.
fn knee(hip: P, ankle: P) -> P {
    let (dx, dy) = (ankle.0 - hip.0, ankle.1 - hip.1);
    let d = dx.hypot(dy).min(THIGH + SHIN - 0.5);
    let along = (THIGH * THIGH - SHIN * SHIN + d * d) / (2. * d);
    let out = (THIGH * THIGH - along * along).max(0.).sqrt();
    let (ux, uy) = (dx / d, dy / d);
    (hip.0 + ux * along + uy * out, hip.1 + uy * along - ux * out)
}

pub fn gradients() -> Svgr<'static> {
    svgr!(
        <defs>
            <linearGradient id="body" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color="#fffdf8" />
                <stop offset=".55" stop-color="#fff3ea" />
                <stop offset="1" stop-color="#d9c3dc" />
            </linearGradient>
            <linearGradient id="pouch" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color="#ffb13d" />
                <stop offset="1" stop-color="#ee6a35" />
            </linearGradient>
            <linearGradient id="wing" x1="0" y1="0" x2="1" y2="1">
                <stop offset="0" stop-color="#fffaf2" />
                <stop offset="1" stop-color="#cdb9d6" />
            </linearGradient>
        </defs>
    )
}

fn wheel(hub: P, angle: f64) -> Svgr<'static> {
    let spokes: String = (0..14).fold(String::new(), |mut d, i| {
        let a = f64::from(i) * PI / 7.;
        let skew = if i % 2 == 0 { 0.16 } else { -0.16 };
        let _ = write!(
            d,
            "M{:.1} {:.1}L{:.1} {:.1}",
            12. * a.cos(),
            12. * a.sin(),
            134. * (a + skew).cos(),
            134. * (a + skew).sin()
        );
        d
    });
    svgr!(
        <g transform={format!("translate({} {})", hub.0, hub.1)}>
            <circle r="142" fill="none" stroke="#33254f" stroke-width="15" />
            <circle r="131" fill="none" stroke="#ffe9c9" stroke-width="7" />
            <g transform={format!("rotate({:.2})", angle.to_degrees() % 360.)}>
                <path fill="none" stroke={STEEL} stroke-width="2.6" d={spokes} />
                <rect x="96" y="-7" width="22" height="14" rx="5" fill="#ffb13d" />
            </g>
            <circle r="14" fill="#33254f" />
            <circle r="7" fill="#e9e0ea" />
        </g>
    )
}

fn leg(pose: &Pose, phase: f64, color: &'static str, crank_color: &'static str) -> Svgr<'static> {
    let a = pose.crank + phase;
    let pedal = (BRACKET.0 + CRANK * a.cos(), BRACKET.1 + CRANK * a.sin());
    // the heel lifts on the way up
    let foot = 10. + 20. * (a - 2.6).cos();
    let heel = rotated((-16., -22.), foot);
    let ankle = (pedal.0 + heel.0, pedal.1 + heel.1);
    let hip = (HIP.0, HIP.1 + pose.bob);
    let k = knee(hip, ankle);
    svgr!(
        <path fill="none" stroke={crank_color} stroke-width="13"
            d={format!("M{} {}L{:.2} {:.2}", BRACKET.0, BRACKET.1, pedal.0, pedal.1)} />
        <path fill="none" stroke={color} stroke-width="19"
            d={format!("M{:.2} {:.2}L{:.2} {:.2}L{:.2} {:.2}", hip.0, hip.1, k.0, k.1, ankle.0, ankle.1)} />
        <circle cx={k.0} cy={k.1} r="13" fill={color} />
        <g transform={format!("translate({:.2} {:.2})", pedal.0, pedal.1)}>
            <rect x="-24" y="-2" width="48" height="13" rx="5" fill="#33254f" />
            <g transform={format!("rotate({foot:.2})")}>
                // webbed foot
                <path fill={color} d="M-28 -24 C-18 -34 -4 -30 6 -24 L64 -10 C70 -6 66 0 58 -1 C50 0 46 2 40 0 C32 3 26 3 20 0 L-20 -4 C-32 -6 -34 -16 -28 -24 Z" />
                <path fill="none" stroke="#33254f" stroke-opacity=".25" stroke-width="3" d="M4 -18 L42 -5 M0 -14 L18 -4" />
            </g>
        </g>
    )
}

fn frame_tubes() -> Svgr<'static> {
    svgr!(
        // chain, stays, main triangle, fork
        <path fill="none" stroke="#33254f" stroke-width="5" d="M-200 -166 L-5 -174 M-200 -134 L-5 -102" />
        <path fill="none" stroke="#a3264a" stroke-width="12" d="M-200 -150 L-5 -138 M-200 -150 L-66 -322" />
        <path fill="none" stroke="#dd3b46" stroke-width="19" d="M-5 -138 L-70 -338 M-62 -316 L190 -350 M-5 -138 L204 -296" />
        <path fill="none" stroke="#dd3b46" stroke-width="22" d="M186 -366 L206 -290" />
        <path fill="none" stroke="#dd3b46" stroke-width="13" d="M206 -290 C216 -240 226 -190 255 -150" />
        <path fill="none" stroke="#ff8d84" stroke-width="4" d="M-46 -322 L176 -352 M12 -156 L188 -289" />
        // mudguards
        <path fill="none" stroke="#1d9c9c" stroke-width="9" d="M-358 -178 A160 160 0 0 1 -128 -293" />
        <path fill="none" stroke="#1d9c9c" stroke-width="9" d="M150 -272 A160 160 0 0 1 408 -196" />
        // saddle
        <path fill="none" stroke="#e9e0ea" stroke-width="11" d="M-70 -338 L-77 -362" />
        <path fill="#33254f" d="M-140 -380 C-110 -388 -60 -380 -14 -376 C-6 -366 -20 -360 -40 -360 C-70 -354 -110 -342 -132 -352 C-146 -360 -148 -374 -140 -380 Z" />
        // stem and handlebar
        <path fill="none" stroke="#e9e0ea" stroke-width="12" d="M186 -366 L178 -400" />
        <path fill="none" stroke="#e9e0ea" stroke-width="11" d="M178 -400 C200 -424 236 -420 238 -396 C240 -372 200 -380 160 -392" />
    )
}

fn chainring(angle: f64) -> Svgr<'static> {
    svgr!(
        <g transform={format!("translate({} {}) rotate({:.2})", BRACKET.0, BRACKET.1, angle.to_degrees() % 360.)}>
            <circle r="37" fill="#ffb13d" />
            <circle r="37" fill="none" stroke="#33254f" stroke-width="5" stroke-dasharray="5 6.62" stroke-linecap="butt" />
            <path fill="#a3264a" d="M8 0 L27 -8 L27 8 Z M-4 7 L-6.5 27 L-20.5 19 Z M-4 -7 L-20.5 -19 L-6.5 -27 Z" />
            <circle r="9" fill="#e9e0ea" />
        </g>
    )
}

/// The bell on the handlebar shakes while it rings.
fn bell(t: f64) -> Svgr<'static> {
    let age = t - BELL;
    let ringing = (0. ..0.7).contains(&age);
    let shake = if ringing {
        14. * (age * 55.).sin() * (1. - age / 0.7)
    } else {
        0.
    };
    let waves: Vec<_> = (0..3)
        .filter_map(|i| {
            let a = (age - f64::from(i) * 0.125) / 0.45;
            (0. ..1.).contains(&a).then(|| {
                let r = 34. + 46. * a;
                svgr!(<path fill="none" stroke="#fff0c2" stroke-width="6" opacity={1. - a}
                    d={format!("M{:.1} {:.1}A{r:.1} {r:.1} 0 0 1 {:.1} {:.1}",
                        -0.5 * r, -0.87 * r, 0.87 * r, -0.5 * r)} />)
            })
        })
        .collect();
    svgr!(
        <g transform={format!("translate(222 -424) rotate({shake:.2})")}>
            <rect x="-4" y="0" width="8" height="14" fill="#33254f" />
            <path fill="#ffc94a" d="M-23 2 A23 23 0 0 1 23 2 Z" />
            <path fill="none" stroke="#fff0c2" stroke-width="4" d="M-13 -6 A15 15 0 0 1 -2 -15" />
            <circle cy="-23" r="5" fill="#33254f" />
            {waves}
        </g>
    )
}

/// A scarf in the wind: a ribbon around a travelling wave.
fn scarf(pose: &Pose) -> Svgr<'static> {
    let ribbon = |length: f64, delay: f64, drop: f64| {
        let mut top = String::from("M");
        let mut bottom = String::new();
        for i in 0..=14 {
            let k = f64::from(i) / 14.;
            let x = 40. - length * k;
            let y = -606.
                + drop * k
                + (6. + 24. * k) * (pose.t * 11. - k * 5.5 - delay).sin() * k.sqrt();
            let half = 13. + 9. * k;
            let _ = write!(top, "{x:.1} {:.1} ", y - half);
            bottom.insert_str(0, &format!("{x:.1} {:.1} ", y + half));
        }
        format!("{top}L{bottom}Z")
    };
    svgr!(
        <path fill="#14757f" d={ribbon(190., 1.1, 34.)} />
        <path fill={TEAL} d={ribbon(235., 0., -8.)} />
    )
}

fn fish_shape(color: &'static str, belly: &'static str) -> Svgr<'static> {
    svgr!(
        <path fill={color} d="M58 0 C40 -26 0 -30 -34 -6 L-66 -26 C-58 -8 -58 8 -66 26 L-34 6 C0 30 40 26 58 0 Z" />
        <path fill={belly} d="M58 0 C36 8 0 12 -34 6 C0 30 40 26 58 0 Z" />
        <path fill={color} d="M8 -22 C-2 -42 -16 -42 -24 -36 C-18 -28 -16 -22 -14 -16 Z" />
    )
}

fn head(pose: &Pose) -> Svgr<'static> {
    let Pose {
        t,
        open,
        bulge,
        wide,
        ..
    } = *pose;
    let sag = 34. + 92. * bulge.max(0.) + 26. * open + 3. * (2. * pose.crank - 2.).sin();
    let blink = [1.4, 3.6, 5.3].iter().any(|&b| (b..b + 0.12).contains(&t));
    let eye = if pose.happy > 0.5 || blink {
        svgr!(<path fill="none" stroke={INK} stroke-width="5" d="M2 -11 Q13 -23 24 -11" />)
    } else {
        svgr!(
            <circle cx="13" cy="-13" r={12.5 + 4.5 * wide} fill="#ffffff" />
            <circle cx={16. + 2. * wide} cy={-13. - 2. * wide} r={8. - 1.2 * wide} fill={INK} />
            <circle cx={19. + 2. * wide} cy={-17. - 2. * wide} r="2.6" fill="#ffffff" />
        )
    };
    let since = t - CATCH;
    // the tail sticks out until the fish slides down
    let tail = if (0. ..0.75).contains(&since) {
        let slurp = ((since - 0.4) / 0.35).clamp(0., 1.);
        let wag = 16. * (since * 38.).sin();
        svgr!(<g transform={format!("translate(168 {:.2}) rotate({:.2}) scale(.95)", -8. + 60. * slurp, 105. + wag)}>
            {fish_shape("#4f86c6", "#cfe6f5")}
        </g>)
    } else {
        Svgr::empty()
    };
    let inside = if since > 0. && bulge > 0.3 {
        let wag = 14. * (t * 31.).sin();
        svgr!(<g opacity={0.3 * bulge.min(1.)}
            transform={format!("translate({:.2} {:.2}) rotate({wag:.2}) scale(.85 .8)", 112. + 5. * (t * 23.).sin(), 24. + 0.36 * sag)}>
            {fish_shape("#8c2f2f", "#8c2f2f")}
        </g>)
    } else {
        Svgr::empty()
    };
    let flutter = 5. * (t * 13.).sin();
    let at = pose.head();

    svgr!(
        <g transform={format!("translate({:.2} {:.2}) rotate({:.2})", at.0, at.1, pose.tilt)}>
            <g transform={format!("translate(-34 -8) rotate({flutter:.2})")}>
                <path fill="#dccbdc" d="M6 -14 C-30 -26 -56 -22 -80 -6 C-50 -8 -30 -2 -6 6 C-34 2 -56 10 -70 28 C-44 18 -20 18 4 24 Z" />
            </g>
            // mouth, then what is in it, then the pouch in front
            <g transform={format!("rotate({:.2} 24 6)", 22. * open)}>
                <path fill="#7d2440" d={format!("M22 2 C90 {:.1} 200 {:.1} 278 28 L274 36 L22 14 Z", 8. - 26. * open, 14. - 22. * open)} />
            </g>
            {tail}
            <g transform={format!("rotate({:.2} 24 6)", 22. * open)}>
                <path fill="url(#pouch)" d={format!("M14 4 C24 {:.1} 120 {:.1} 280 32 C190 22 90 14 14 4 Z", 22. + sag, 44. + 1.15 * sag)} />
                {inside}
                <path fill="none" stroke="#c9502f" stroke-width="3" stroke-opacity=".55"
                    d={format!("M44 24 C60 {:.1} 110 {:.1} 176 32 M70 24 C84 {:.1} 120 {:.1} 160 30",
                        20. + 0.62 * sag, 34. + 0.72 * sag, 20. + 0.34 * sag, 30. + 0.4 * sag)} />
                <path fill="none" stroke="#f7c65a" stroke-width="8" d="M24 10 C100 18 200 24 280 32" />
            </g>
            <g transform={format!("rotate({:.2} 24 -2)", -17. * open)}>
                <path fill="#ffd277" d="M18 -24 C90 -22 200 2 288 20 C302 26 300 44 286 42 C280 38 278 34 270 33 C190 22 100 14 18 12 Z" />
                <path fill="#f59a3c" d="M22 4 C110 8 200 20 270 33 C190 24 100 16 18 12 Z" />
                <path fill="#dd5a35" d="M278 18 C304 22 304 46 286 43 C280 38 280 30 278 18 Z" />
            </g>
            <circle r="47" fill={FEATHER} />
            <path fill="#ffd9a8" d="M-6 -12 C0 -36 30 -38 40 -20 C46 -8 40 10 26 12 C10 14 -8 6 -6 -12 Z" />
            {eye}
            // helmet
            <path fill={TEAL} d="M-51 -16 C-52 -62 -16 -80 16 -70 C42 -62 54 -44 52 -30 C20 -44 -16 -38 -51 -16 Z" />
            <path fill="none" stroke="#ffe9c9" stroke-width="6" d="M-34 -36 C-22 -58 6 -64 28 -56" />
            <path fill="none" stroke="#33254f" stroke-width="4" d="M-30 -26 C-26 0 -18 24 2 44" />
        </g>
    )
}

fn neck(pose: &Pose) -> Svgr<'static> {
    let (hx, hy) = pose.head();
    let base = (38., -560. + pose.bob);
    let (c1, c2) = ((128., -604. + pose.bob), (12., hy + 66.));
    let end = (hx - 8., hy + 12.);
    let d = format!(
        "M{:.2} {:.2}C{:.2} {:.2} {:.2} {:.2} {:.2} {:.2}",
        base.0, base.1, c1.0, c1.1, c2.0, c2.1, end.0, end.1
    );
    // the fish on its way down
    let k = (pose.t - GULP - 0.2) / 0.55;
    let lump = if (0. ..1.).contains(&k) {
        let u = 1. - k;
        let v = 1. - u;
        let point = |a: f64, b: f64, c: f64, e: f64| {
            v * v * v * a + 3. * v * v * u * b + 3. * v * u * u * c + u * u * u * e
        };
        svgr!(<circle cx={point(base.0, c1.0, c2.0, end.0)} cy={point(base.1, c1.1, c2.1, end.1)}
            r={30. + 24. * (PI * k).sin()} fill={FEATHER} />)
    } else {
        Svgr::empty()
    };
    svgr!(
        <path fill="none" stroke={FEATHER_SHADE} stroke-width="66" d={d.clone()} />
        <path fill="none" stroke={FEATHER} stroke-width="54" transform="translate(5 -2)" d={d} />
        {lump}
    )
}

fn body(pose: &Pose) -> Svgr<'static> {
    let wag = 4. * (pose.t * 9.).sin();
    svgr!(
        <g transform={format!("translate(0 {:.2})", pose.bob)}>
            <g transform={format!("rotate({wag:.2} -190 -450)")}>
                <path fill={INK} d="M-180 -486 L-318 -474 C-306 -462 -300 -456 -290 -454 L-322 -436 C-300 -430 -290 -428 -280 -428 L-300 -404 C-250 -396 -210 -400 -170 -412 Z" />
                <path fill={FEATHER_SHADE} d="M-160 -498 L-272 -478 L-250 -456 L-276 -436 L-240 -424 L-160 -404 Z" />
            </g>
            <path fill="url(#body)" d="M96 -556 C140 -500 118 -412 28 -378 C-50 -352 -170 -366 -222 -434 C-214 -500 -120 -588 -20 -604 C30 -612 74 -592 96 -556 Z" />
        </g>
    )
}

/// The near wing holds the handlebar, so its tip stays there while the body bobs.
fn wing(pose: &Pose) -> Svgr<'static> {
    let b = pose.bob;
    svgr!(
        <path fill={INK} d={format!("M-96 {:.1} C-150 {:.1} -178 {:.1} -196 {:.1} C-150 {:.1} -130 {:.1} -108 {:.1} C-116 {:.1} -120 {:.1} -128 {:.1} C-70 {:.1} -20 {:.1} 60 {:.1} Z",
            -520. + b, -484. + b, -450. + b, -420. + b, -424. + b, -424. + b, -428. + b,
            -414. + b, -406. + b, -394. + b, -396. + b, -404. + b, -420. + b)} />
        <path fill="url(#wing)" stroke="#bfa9cb" stroke-width="3"
            d={format!("M-92 {:.1} C-70 {:.1} 30 {:.1} 72 {:.1} C104 {:.1} 126 -452 176 -416 C188 -404 178 -386 160 -386 C122 -388 96 -398 70 -418 C20 {:.1} -60 {:.1} -118 {:.1} C-122 {:.1} -112 {:.1} -92 {:.1} Z",
                -524. + b, -592. + b, -588. + b, -544. + b, -510. + b, -400. + b, -404. + b,
                -424. + b, -458. + b, -496. + b, -524. + b)} />
        <path fill="none" stroke="#bfa9cb" stroke-width="5"
            d={format!("M-84 {:.1} C-50 {:.1} -10 {:.1} 30 {:.1} M-70 {:.1} C-30 {:.1} 0 {:.1} 48 {:.1}",
                -448. + b, -434. + b, -432. + b, -440. + b, -482. + b, -464. + b, -462. + b, -472. + b)} />
    )
}

/// The fish between the sea and the beak, in stage units.
fn flying_fish(pose: &Pose) -> Svgr<'static> {
    let u = (pose.t - LEAP) / (CATCH - LEAP);
    if !(0. ..1.).contains(&u) {
        return Svgr::empty();
    }
    let (hx, hy) = pose.head();
    let (mx, my) = rotated((150., 8.), pose.tilt);
    let stage = pose.stage();
    let from = (1560., 700.);
    let to = (stage.0 + SIZE * (hx + mx), stage.1 + SIZE * (hy + my));
    let height = 250.;
    let x = from.0 + (to.0 - from.0) * u;
    let y = from.1 + (to.1 - from.1) * u - 4. * height * u * (1. - u);
    let slope = (to.1 - from.1) - 4. * height * (1. - 2. * u);
    let angle = slope.atan2(to.0 - from.0).to_degrees() + 7. * (pose.t * 40.).sin();
    svgr!(
        <g transform={format!("translate({x:.2} {y:.2}) rotate({angle:.2}) scale({:.3} {:.3})",
            0.6 + 0.25 * u, -0.6 - 0.25 * u)}>
            {fish_shape("#4f86c6", "#cfe6f5")}
            <circle cx="34" cy="-7" r="6" fill="#ffffff" />
            <circle cx="36" cy="-7" r="3.2" fill="#33254f" />
        </g>
    )
}

pub fn draw(pose: &Pose) -> Svgr<'static> {
    let roll = travelled(pose.t) / (WHEEL * SIZE);
    let stage = pose.stage();
    let lift = -pose.wheelie / 27.;
    svgr!(
        <g transform={format!("translate({:.2} {})", stage.0, stage.1)}>
            <ellipse cx={20. - 90. * lift} cy="4" rx={(330. - 110. * lift).max(1.)} ry="15" fill="#33254f" opacity=".45" />
            <g transform={format!("scale({SIZE}) rotate({:.2} {} 0)", pose.wheelie, REAR.0)}>
                {leg(pose, PI, LEG_FAR, RED_DARK)}
                {wheel(REAR, roll)}
                {wheel(FRONT, roll)}
                {frame_tubes()}
                {chainring(pose.crank)}
                {bell(pose.t)}
                {leg(pose, 0., LEG, STEEL)}
                {body(pose)}
                {neck(pose)}
                <g transform={format!("translate(0 {:.2})", pose.bob)}>
                    {scarf(pose)}
                    <path fill="none" stroke={TEAL} stroke-width="30" d="M30 -606 C50 -588 82 -590 100 -612" />
                </g>
                {head(pose)}
                {wing(pose)}
                <path fill="none" stroke={RED} stroke-width="16" d="M164 -392 L138 -399" />
            </g>
        </g>
        {flying_fish(pose)}
    )
}
