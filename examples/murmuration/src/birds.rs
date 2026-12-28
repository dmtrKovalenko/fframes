//! How a starling is drawn: a mark of ink from far away, a bird with speckles from near.

use std::f32::consts::TAU;

use fframes::{Transform, svgr};
use kurbo::{BezPath, Point, Vec2};

use crate::{
    camera::Camera,
    drawing::{Layer, Rgb, color, data, mix, spline},
    flock::Pose,
    math::{V3, hash, lerp, ramp, spread, v3, wave_noise},
};

/// The axes of a flying bird: ahead, to its right, and up.
#[derive(Clone, Copy)]
struct Axes {
    ahead: V3,
    right: V3,
    up: V3,
}

impl Axes {
    fn new(pose: &Pose, lean: f32) -> Self {
        let ahead = pose.velocity.normalize();
        // A turning bird leans into its curve.
        let lift = v3(0.0, 9.8, 0.0) + pose.acceleration.limit(30.0) * lean;
        let up = (lift - ahead * lift.dot(ahead)).normalize();
        Self {
            ahead,
            right: up.cross(ahead),
            up,
        }
    }

    fn at(&self, origin: V3, ahead: f32, right: f32, up: f32) -> V3 {
        origin + self.ahead * ahead + self.right * right + self.up * up
    }
}

/// The angle of the wings: some beats, then a glide with the wings half closed.
/// Returns (arm angle, hand angle, how far the wing is folded).
fn wing_beat(t: f32, seed: u32, rate: f32) -> (f32, f32, f32) {
    let clock = t * rate + hash(seed) * 40.0;
    let mood = wave_noise(t * 0.9 + hash(seed + 1) * 90.0, seed);
    let beat = ramp(-0.62, -0.25, mood);
    let phase = clock * TAU;
    let arm = 0.85 * phase.sin() + 0.12;
    let hand = 1.15 * (phase - 0.95).sin();
    let fold = 0.24 * (phase.cos() * 0.5 + 0.5);
    (
        lerp(0.14, arm, beat),
        lerp(-0.05, hand, beat),
        lerp(0.18, fold, beat),
    )
}

/// Adds a small closed shape. All shapes turn the same way, so that shapes that overlap
/// never cut holes into each other.
fn add_shape(path: &mut BezPath, points: &[Point]) {
    let area: f64 = (0..points.len())
        .map(|i| {
            points[i]
                .to_vec2()
                .cross(points[(i + 1) % points.len()].to_vec2())
        })
        .sum();
    let mut add = |i: usize| {
        if path.elements().is_empty()
            || matches!(path.elements().last(), Some(kurbo::PathEl::ClosePath))
        {
            path.move_to(points[i]);
        } else {
            path.line_to(points[i]);
        }
    };
    if area >= 0.0 {
        (0..points.len()).for_each(&mut add);
    } else {
        (0..points.len()).rev().for_each(&mut add);
    }
    path.close_path();
}

/// A distant bird: two wings and a body as flat shapes. `size` 1 is a starling.
pub fn mark(path: &mut BezPath, camera: &Camera, pose: &Pose, t: f32, seed: u32, size: f32) {
    let axes = Axes::new(pose, 1.0 + pose.alarm);
    let rate = 5.2 + 2.0 * hash(seed + 9);
    let (arm, hand, fold) = wing_beat(t, seed, rate);
    // A warned bird opens its wings to turn. Thousands of them are the dark wave.
    let open = 1.0 + 0.55 * pose.alarm;
    let point = |a: f32, r: f32, u: f32| {
        camera
            .project(axes.at(pose.at, a * size, r * size, u * size))
            .map(|p| p.0)
    };
    let shape = |path: &mut BezPath, points: &[(f32, f32, f32)]| {
        let mut out = [Point::ZERO; 6];
        for (o, &(a, r, u)) in out.iter_mut().zip(points) {
            let Some(p) = point(a, r, u) else { return };
            *o = p;
        }
        add_shape(path, &out[..points.len()]);
    };
    for side in [-1.0, 1.0] {
        let wrist = (0.085 * arm.cos() * side, 0.085 * arm.sin());
        let reach = 0.125 * (1.0 - fold) * open;
        let tip = (
            wrist.0 + reach * (arm + hand * 0.6).cos() * side,
            wrist.1 + reach * (arm + hand * 0.6).sin(),
        );
        shape(
            path,
            &[
                (0.05, 0.012 * side, 0.0),
                (0.058, wrist.0, wrist.1),
                (-0.05 - 0.05 * fold, tip.0, tip.1),
                (-0.045 * open, wrist.0, wrist.1),
                (-0.05 * open, 0.012 * side, 0.0),
            ],
        );
    }
    shape(
        path,
        &[
            (0.115, 0.0, 0.0),
            (0.06, 0.0, 0.026),
            (-0.03, 0.0, 0.022),
            (-0.13, 0.0, 0.006),
            (-0.13, 0.0, -0.006),
            (0.01, 0.0, -0.032),
        ],
    );
    shape(
        path,
        &[
            (0.115, 0.0, 0.0),
            (0.05, 0.028, 0.0),
            (-0.05, 0.022, 0.0),
            (-0.135, 0.03, 0.0),
            (-0.135, -0.03, 0.0),
            (0.05, -0.028, 0.0),
        ],
    );
}

/// The colors of a bird seen from near.
#[derive(Clone, Copy)]
pub struct Plumage {
    pub ink: Rgb,
    /// The light of the evening on its back.
    pub light: Rgb,
    pub speckle: Rgb,
}

/// The outline of the body: distance along it and radius there.
const BODY: [(f32, f32); 9] = [
    (0.088, 0.0065),
    (0.078, 0.0150),
    (0.060, 0.0195),
    (0.040, 0.0225),
    (0.012, 0.0310),
    (-0.022, 0.0310),
    (-0.058, 0.0200),
    (-0.082, 0.0115),
    (-0.096, 0.0085),
];

/// A bird that flies close to the camera.
pub fn portrait(
    camera: &Camera,
    pose: &Pose,
    t: f32,
    seed: u32,
    colors: Plumage,
    opacity: f32,
) -> Layer {
    let axes = Axes::new(pose, 0.8);
    let Some((_, scale)) = camera.project(pose.at) else {
        return Layer::empty();
    };
    let beat = wing_beat(t, seed, 2.9 + 0.5 * hash(seed + 9));
    // The body rises a little when the wings go down.
    let origin = pose.at - axes.up * (0.010 * beat.0);
    let point = |a: f32, r: f32, u: f32| {
        camera
            .project(axes.at(origin, a, r, u))
            .map_or(Point::ZERO, |p| p.0)
    };
    let scale = f64::from(scale);

    // The body is round: its outline is a set of circles along the axis of the bird.
    let nose = point(0.118, 0.0, -0.004);
    let line = point(0.088, 0.0, 0.0) - point(-0.096, 0.0, 0.0);
    let across = if line.hypot() > 1.0 {
        let n = line / line.hypot();
        Vec2::new(-n.y, n.x)
    } else {
        Vec2::new(0.0, 1.0)
    };
    let mut knots = Vec::with_capacity(BODY.len() * 2);
    for (a, r) in BODY {
        knots.push(point(a, 0.0, 0.0) + across * (f64::from(r) * scale));
    }
    for (a, r) in BODY.into_iter().rev() {
        knots.push(point(a, 0.0, 0.0) - across * (f64::from(r) * scale));
    }
    let mut body = BezPath::new();
    spline(&mut body, &knots, true);
    let mut beak = BezPath::new();
    add_shape(
        &mut beak,
        &[
            nose,
            point(0.082, 0.0, 0.0) + across * (0.0075 * scale),
            point(0.082, 0.0, 0.0) - across * (0.0075 * scale),
        ],
    );
    let tail_open = 0.021 + 0.007 * wave_noise(t * 1.3, seed + 4);
    let mut tail = BezPath::new();
    add_shape(
        &mut tail,
        &[
            point(-0.070, 0.012, 0.0),
            point(-0.150, tail_open + 0.008, 0.002),
            point(-0.146, 0.004, 0.002),
            point(-0.146, -0.004, 0.002),
            point(-0.150, -tail_open - 0.008, 0.002),
            point(-0.070, -0.012, 0.0),
        ],
    );

    let wing = |side: f32| -> Layer {
        let (arm, hand, fold) = beat;
        // `along` the wing, with the bend at the wrist.
        let bone = |along: f32| {
            let elbow = 0.082;
            let (first, second) = (along.min(elbow), (along - elbow).max(0.0));
            let angle = arm + hand * 0.55 * ramp(0.0, 0.13, second) + hand * 0.2;
            let second = second * (1.0 - fold);
            (
                0.014 + first * arm.cos() + second * angle.cos(),
                0.006 + first * arm.sin() + second * angle.sin(),
            )
        };
        let at = |a: f32, along: f32| {
            let (r, u) = bone(along);
            let back = 0.45 * fold * (along - 0.082).max(0.0);
            point(a - back, r * side, u)
        };
        let tip = 0.213;
        let mut path = BezPath::new();
        path.move_to(at(0.048, 0.0));
        path.quad_to(at(0.060, 0.045), at(0.064, 0.082));
        path.quad_to(at(0.050, 0.150), at(-0.040, tip));
        // The feathers of the hand, then those of the arm.
        let feathers = [
            (-0.052, 0.186),
            (-0.060, 0.160),
            (-0.064, 0.136),
            (-0.064, 0.112),
            (-0.061, 0.088),
            (-0.058, 0.064),
            (-0.055, 0.040),
            (-0.052, 0.014),
        ];
        let mut last = (-0.040, tip);
        for f in feathers {
            let notch = (lerp(last.0, f.0, 0.55) + 0.009, lerp(last.1, f.1, 0.72));
            path.quad_to(at(last.0 + 0.001, last.1 - 0.010), at(notch.0, notch.1));
            path.line_to(at(f.0, f.1));
            last = f;
        }
        path.line_to(at(-0.030, 0.0));
        path.close_path();
        let mut quills = BezPath::new();
        for (k, f) in feathers.iter().enumerate() {
            let root = lerp(0.092, 0.020, k as f32 / 7.0);
            quills.move_to(at(0.020, root));
            quills.quad_to(at(-0.010, lerp(root, f.1, 0.4)), at(f.0 + 0.012, f.1));
        }
        // The light comes from low at the horizon: a raised wing shows its bright side.
        let glow = (0.16 + 0.22 * arm.sin() * side).clamp(0.03, 0.4);
        svgr!(
            <path d={data(&path)} fill={color(mix(colors.ink, colors.light, glow))} />
            <path d={data(&quills)} fill="none" stroke={color(colors.light)}
                  stroke-width={0.0011 * scale} stroke-opacity="0.32" stroke-linecap="round" />
        )
    };

    // Which wing is behind the body?
    let far = if axes.right.z > 0.0 { 1.0 } else { -1.0 };
    let speckles = {
        let mut dots = BezPath::new();
        for k in 0..64u32 {
            let a = lerp(-0.070, 0.070, hash(seed.wrapping_mul(3) + k * 5));
            let angle = hash(seed.wrapping_mul(3) + k * 5 + 1) * TAU;
            let radius = BODY.windows(2).find(|w| w[1].0 <= a).map_or(0.01, |w| {
                lerp(w[1].1, w[0].1, (a - w[1].0) / (w[0].0 - w[1].0))
            });
            let normal = axes.right * angle.cos() + axes.up * angle.sin();
            // Only the half that faces the camera.
            if normal.z > -0.5 {
                continue;
            }
            let c = point(a, angle.cos() * radius * 0.93, angle.sin() * radius * 0.93);
            let long = (point(
                a - 0.0045,
                angle.cos() * radius * 0.93,
                angle.sin() * radius * 0.93,
            ) - c)
                * (0.6 + 0.6 * f64::from(hash(k + 77)));
            let wide = Vec2::new(-long.y, long.x) * 0.42;
            dots.move_to(c - long);
            dots.quad_to(c + wide, c + long);
            dots.quad_to(c - wide, c - long);
            dots.close_path();
        }
        dots
    };
    let sheen = {
        // Light from below the clouds along the lower side of the body.
        let lower = if across.y > 0.0 { across } else { -across };
        let mut path = BezPath::new();
        let edge = |share: f64| {
            BODY.map(|(a, r)| point(a, 0.0, 0.0) + lower * (f64::from(r) * scale * share))
        };
        let outer = edge(0.93);
        let inner = edge(0.42);
        let mut ring: Vec<Point> = outer.to_vec();
        ring.extend(inner.iter().rev());
        spline(&mut path, &ring, true);
        path
    };
    let eye = point(0.074, -0.012 * far, 0.006);
    let body_ink = color(colors.ink);
    svgr!(
        <g opacity={opacity}>
            {wing(far)}
            <path d={data(&tail)} fill={color(mix(colors.ink, colors.light, 0.10))} />
            <path d={data(&beak)} fill={color(mix(colors.ink, colors.light, 0.45))} />
            <path d={data(&body)} fill={body_ink} />
            <path d={data(&sheen)} fill={color(colors.light)} opacity="0.20" />
            <path d={data(&speckles)} fill={color(colors.speckle)} opacity="0.85" />
            <circle cx={eye.x} cy={eye.y} r={0.0030 * scale} fill={color(colors.speckle)} />
            <circle cx={eye.x} cy={eye.y} r={0.0019 * scale} fill={body_ink} />
            {wing(-far)}
        </g>
    )
}

/// What a bird on a wire does.
#[derive(Clone, Copy, Default)]
pub struct Manner {
    /// 1 while it sings.
    pub song: f32,
    /// Turns the head, from -1 (looks back) to 1.
    pub look: f32,
    /// -1 stretched, 1 crouched.
    pub crouch: f32,
    /// Wings still open after the landing.
    pub flutter: f32,
}

/// A bird on a wire. `feet` is the pixel of the wire. It looks to the right.
pub fn perched(
    feet: Point,
    scale: f32,
    t: f32,
    seed: u32,
    manner: Manner,
    colors: Plumage,
) -> Layer {
    // The drawing is 200 units for 0.2 meters.
    let k = scale / 1000.0 * 1.72;
    let breath = 0.012 * (t * 2.1 + hash(seed) * 9.0).sin();
    let crouch = manner.crouch;
    let song = manner.song;
    let head = Transform {
        rotate: f64::from(-16.0 * song + 9.0 * manner.look + 14.0 * crouch).into(),
        ..Transform::translate(
            f64::from(21.0 + 2.0 * crouch),
            f64::from(-84.0 + 9.0 * crouch - 3.0 * song),
        )
    };
    let body = Transform {
        scale: (
            f64::from(1.0 + breath + 0.06 * crouch),
            f64::from(1.0 - breath - 0.10 * crouch + 0.02 * song),
        )
            .into(),
        ..Transform::translate(0.0, -11.0)
    };
    let gape = f64::from(11.0 * song);
    let upper = Transform {
        rotate: (-gape * 0.6).into(),
        ..Transform::translate(15.0, -3.0)
    };
    let lower = Transform {
        rotate: gape.into(),
        ..Transform::translate(15.0, 0.0)
    };
    let ink = color(colors.ink);
    let light = color(colors.light);
    let beak = color(mix(colors.ink, colors.light, 0.55));
    let spots = {
        let mut dots = BezPath::new();
        for i in 0..42u32 {
            let s = seed * 7 + i * 3;
            let (u, v) = (hash(s), spread(s + 1));
            // Along the breast and the belly, denser at the front.
            let c = Point::new(
                f64::from(lerp(-14.0, 27.0, u.sqrt()) + 5.0 * v),
                f64::from(lerp(-4.0, -66.0, hash(s + 2)) - 6.0 * u),
            );
            let inside = Vec2::new((c.x - 10.0) / 25.0, (c.y + 38.0) / 40.0).hypot() < 0.92;
            if !inside {
                continue;
            }
            let r = f64::from(lerp(0.9, 1.7, hash(s + 3)));
            dots.move_to(c + Vec2::new(-r * 0.8, -r * 1.6));
            dots.quad_to(c + Vec2::new(r * 1.5, 0.0), c + Vec2::new(r * 0.5, r * 1.6));
            dots.quad_to(
                c + Vec2::new(-r * 1.2, r * 0.2),
                c + Vec2::new(-r * 0.8, -r * 1.6),
            );
        }
        dots
    };
    let flutter = (manner.flutter > 0.02).then(|| {
        // The wings beat over the back and close.
        let open = f64::from(manner.flutter);
        let lift = f64::from((t * TAU * 6.0).sin() * 24.0);
        let mut wing = BezPath::new();
        wing.move_to((6.0, -66.0));
        wing.quad_to(
            (-18.0 * open - 4.0, -94.0 * open - 46.0 + lift),
            (-52.0 - 26.0 * open, -120.0 * open + lift),
        );
        wing.quad_to((-46.0, -30.0 - 26.0 * open), (-22.0, -22.0));
        wing.close_path();
        let wing = data(&wing);
        svgr!(<path d={wing} fill={color(mix(colors.ink, colors.light, 0.16))} />)
    });
    let place = Transform {
        scale: f64::from(k).into(),
        ..Transform::translate(feet.x, feet.y)
    };
    svgr!(
        <g transform={place}>
            <path d="M1 -14 L3 0 M12 -14 L12 0 M-3 1 L9 1 M7 1 L18 1" fill="none" stroke={ink}
                  stroke-width="2.6" stroke-linecap="round" />
            <g transform={body}>
                {flutter}
                <path fill={ink}
                      d="M10 -92 C0 -86 -9 -73 -16 -55 C-22 -39 -30 -20 -37 0 L-53 32 L-49 36 L-39 34 L-23 5 C-9 9 13 6 26 -11 C38 -28 40 -48 37 -66 C36 -76 34 -84 30 -92 Z" />
                <path d="M36 -60 C40 -42 36 -24 25 -10 C14 5 -6 9 -20 5 C-4 4 10 -4 19 -17 C28 -31 32 -44 30 -62 Z"
                      fill={light} opacity="0.26" />
                <path d={data(&spots)} fill={color(colors.speckle)} opacity="0.8" />
                <path d="M2 -70 C-8 -52 -14 -30 -40 14 M-2 -52 C-8 -38 -16 -18 -33 8 M4 -48 C0 -32 -8 -14 -22 0"
                      fill="none" stroke={light} stroke-opacity="0.38" stroke-width="1.5" stroke-linecap="round" />
                <g transform={head}>
                    <g transform={upper}><path d="M-3 -6 L27 3 L-2 4 Z" fill={beak} /></g>
                    <g transform={lower}><path d="M-3 0 L23 3.4 L-4 7 Z" fill={beak} /></g>
                    <path d="M-16 -8 C-13 -20 2 -24 12 -16 C19 -10 20 -1 17 6 C15 13 16 20 15 26 L-14 22 C-18 12 -19 2 -16 -8 Z" fill={ink} />
                    <path d="M-10 -9 C-7 -16 2 -18 9 -13" fill="none" stroke={light} stroke-opacity="0.4"
                          stroke-width="1.6" stroke-linecap="round" />
                    <circle cx="9.5" cy="-5.5" r="2.7" fill={color(colors.speckle)} />
                    <circle cx="9.9" cy="-5.5" r="1.7" fill={ink} />
                </g>
            </g>
        </g>
    )
}

/// The falcon: long pointed wings that beat slowly, and close when it falls on the flock.
pub fn falcon(camera: &Camera, at: V3, velocity: V3, t: f32, dive: f32, ink: Rgb) -> Layer {
    let pose = Pose {
        at,
        velocity,
        acceleration: V3::ZERO,
        alarm: 0.0,
    };
    let axes = Axes::new(&pose, 0.0);
    // It turns its back to the viewer a little, so that the cross of its shape is visible.
    let tilt = 0.75;
    let axes = Axes {
        ahead: axes.ahead,
        right: axes.right * f32::cos(tilt) + axes.up * f32::sin(tilt),
        up: axes.up * f32::cos(tilt) - axes.right * f32::sin(tilt),
    };
    let size = 4.6;
    let beat = (t * TAU * 2.6).sin() * (1.0 - dive) * 0.55 + 0.1;
    let mut path = BezPath::new();
    let point = |a: f32, r: f32, u: f32| {
        camera
            .project(axes.at(at, a * size, r * size, u * size))
            .map_or(Point::ZERO, |p| p.0)
    };
    for side in [-1.0f32, 1.0] {
        let open = 1.0 - 0.62 * dive;
        let q = |a: f32, r: f32| {
            let r = r * open;
            point(a, r * side * beat.cos(), r * beat.sin() * (1.0 + r))
        };
        let back = 0.34 * dive;
        add_shape(
            &mut path,
            &[
                q(0.15, 0.03),
                q(0.19 - back * 0.2, 0.18),
                q(0.14 - back * 0.5, 0.32),
                q(-0.14 - back, 0.58),
                q(-0.02 - back * 0.5, 0.30),
                q(-0.07, 0.14),
                q(-0.09, 0.03),
            ],
        );
    }
    add_shape(
        &mut path,
        &[
            point(0.29, 0.0, 0.0),
            point(0.25, 0.04, 0.0),
            point(0.10, 0.065, 0.0),
            point(-0.12, 0.045, 0.0),
            point(-0.36, 0.05, 0.0),
            point(-0.36, -0.05, 0.0),
            point(-0.12, -0.045, 0.0),
            point(0.10, -0.065, 0.0),
            point(0.25, -0.04, 0.0),
        ],
    );
    svgr!(<path d={data(&path)} fill={color(ink)} stroke={color(ink)} stroke-width="1.4" stroke-linejoin="round" />)
}

/// Where a resting bird looks, from -1 to 1.
pub fn glance(t: f32, seed: u32) -> f32 {
    // Birds look around in jerks: a new direction, held for a while.
    let clock = t * 0.9 + hash(seed) * 10.0;
    let now = spread(seed ^ (clock.floor() as u32).wrapping_mul(613));
    let before = spread(seed ^ (clock.floor() as u32).wrapping_sub(1).wrapping_mul(613));
    lerp(before, now, ramp(0.0, 0.12, clock.fract()))
}
