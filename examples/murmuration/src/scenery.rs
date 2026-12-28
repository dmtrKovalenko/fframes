//! The evening as a woodblock print: flat shapes, graded washes and the grain of the wood.

use std::{f32::consts::TAU, sync::LazyLock};

use fframes::{Transform, media::ImageData, svgr};
use kurbo::{BezPath, Point};

use crate::{
    camera::{Camera, FOCAL},
    drawing::{Layer, Rgb, color, data, mix, rgb, spline},
    math::{hash, lerp, ramp, spread, track, v3, wave_noise},
    score::TUNE,
    wires,
};

/// The inks of the print at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// From far above down to the horizon.
    pub sky: [Rgb; 5],
    pub sun: Rgb,
    /// Hills in the haze, trees in the distance, the near land.
    pub land: [Rgb; 3],
    pub cloud: Rgb,
    pub cloud_shade: Rgb,
    pub ink: Rgb,
    pub light: Rgb,
}

const fn palette(
    sky: [u32; 5],
    sun: u32,
    land: [u32; 3],
    cloud: [u32; 2],
    ink: u32,
    light: u32,
) -> Palette {
    Palette {
        sky: [
            rgb(sky[0]),
            rgb(sky[1]),
            rgb(sky[2]),
            rgb(sky[3]),
            rgb(sky[4]),
        ],
        sun: rgb(sun),
        land: [rgb(land[0]), rgb(land[1]), rgb(land[2])],
        cloud: rgb(cloud[0]),
        cloud_shade: rgb(cloud[1]),
        ink: rgb(ink),
        light: rgb(light),
    }
}

/// The evening, from the last gold to the first stars.
const EVENING: [(f32, Palette); 6] = [
    (
        0.0,
        palette(
            [0x3f_7389, 0x7f_a9a8, 0xdc_d6ae, 0xf4_c68c, 0xee_9468],
            0xe0_452f,
            [0xb9_8f86, 0x6b_6377, 0x29_3242],
            [0xfb_e6c2, 0xd9_9f88],
            0x1c_2233,
            0xf0_a878,
        ),
    ),
    (
        28.0,
        palette(
            [0x33_6480, 0x7d_9da3, 0xe7_cb9b, 0xf3_a76f, 0xe8_6f4e],
            0xdb_3829,
            [0xb0_7677, 0x5f_546d, 0x24_2b3d],
            [0xfb_d8ae, 0xcf_8175],
            0x19_1e30,
            0xf0_9a6c,
        ),
    ),
    (
        48.0,
        palette(
            [0x26_4169, 0x5f_7397, 0xc9_9d93, 0xe8_8460, 0xd8_4f40],
            0xcf_2f2a,
            [0x94_5a6c, 0x4c_4262, 0x1d_2237],
            [0xf3_b393, 0xa8_6273],
            0x15_182b,
            0xe8_8264,
        ),
    ),
    (
        62.0,
        palette(
            [0x1b_2b55, 0x3f_4d7f, 0x8d_698b, 0xd2_6d67, 0xe2_7451],
            0xbe_2b2d,
            [0x6c_4567, 0x37_3257, 0x15_192e],
            [0xd9_7f7d, 0x6e_4c75],
            0x10_1326,
            0xd8_7468,
        ),
    ),
    (
        74.0,
        palette(
            [0x10_1a3d, 0x1f_2e5c, 0x40_477a, 0x86_5a84, 0xcc_6d62],
            0xa8_2a30,
            [0x3f_3258, 0x23_2447, 0x0e_1124],
            [0x84_5679, 0x3a_355f],
            0x0a_0d1d,
            0xb9_7480,
        ),
    ),
    (
        86.0,
        palette(
            [0x0a_112b, 0x13_1f47, 0x26_3363, 0x4b_4775, 0x8e_5b72],
            0x90_2a34,
            [0x26_264b, 0x17_1b3a, 0x09_0c1b],
            [0x4c_4270, 0x25_2851],
            0x07_0a17,
            0x9c_7a94,
        ),
    ),
];

impl Palette {
    pub fn at(t: f32) -> Self {
        let i = EVENING
            .partition_point(|(at, _)| *at <= t)
            .clamp(1, EVENING.len() - 1);
        let ((t0, a), (t1, b)) = (EVENING[i - 1], EVENING[i]);
        let s = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
        let m = |a: Rgb, b: Rgb| mix(a, b, s);
        Self {
            sky: std::array::from_fn(|i| m(a.sky[i], b.sky[i])),
            sun: m(a.sun, b.sun),
            land: std::array::from_fn(|i| m(a.land[i], b.land[i])),
            cloud: m(a.cloud, b.cloud),
            cloud_shade: m(a.cloud_shade, b.cloud_shade),
            ink: m(a.ink, b.ink),
            light: m(a.light, b.light),
        }
    }

    /// Distant birds sink into the evening air.
    pub fn haze(&self, share: f32) -> Rgb {
        mix(self.ink, mix(self.sky[2], self.sky[3], 0.4), share)
    }
}

pub fn sky(camera: &Camera, colors: &Palette) -> Layer {
    let [zenith, high, middle, low, edge] = colors.sky.map(color);
    svgr!(
        <defs>
            <linearGradient id="sky" gradientUnits="userSpaceOnUse" x1="0" x2="0"
                            y1={camera.horizon - 1700.0} y2={camera.horizon}>
                <stop offset="0" stop-color={zenith} />
                <stop offset=".40" stop-color={high} />
                <stop offset=".70" stop-color={middle} />
                <stop offset=".88" stop-color={low} />
                <stop offset="1" stop-color={edge} />
            </linearGradient>
        </defs>
        <rect width="1920" height="1080" fill="url(#sky)" />
    )
}

pub fn sun(camera: &Camera, colors: &Palette, t: f32) -> Layer {
    let y = camera.horizon
        - track(
            &[
                (0.0, 156.0),
                (28.0, 128.0),
                (46.0, 40.0),
                (57.0, -70.0),
                (66.0, -150.0),
            ],
            t,
        );
    let x = camera.center - 322.0;
    if y > camera.horizon + 125.0 {
        return Layer::empty();
    }
    let sun = color(colors.sun);
    let rim = color(mix(colors.sun, colors.sky[3], 0.55));
    svgr!(
        <defs>
            <linearGradient id="sun" x2="0" y2="1">
                <stop offset="0" stop-color={sun} />
                <stop offset=".55" stop-color={sun} />
                <stop offset="1" stop-color={rim} />
            </linearGradient>
            <radialGradient id="glow">
                <stop offset="0" stop-color={sun} stop-opacity=".42" />
                <stop offset=".35" stop-color={sun} stop-opacity=".20" />
                <stop offset="1" stop-color={sun} stop-opacity="0" />
            </radialGradient>
        </defs>
        <circle cx={x} cy={y} r="520" fill="url(#glow)" />
        <circle cx={x} cy={y} r="118" fill="url(#sun)" />
    )
}

pub fn stars(camera: &Camera, t: f32) -> Layer {
    let shown = ramp(66.0, 84.0, t);
    if shown <= 0.0 {
        return Layer::empty();
    }
    let star = |i: u32| {
        let high = hash(i * 3 + 1).powf(0.8) * 880.0 + 130.0;
        let y = camera.horizon - high;
        let x = hash(i * 3) * 2000.0 + camera.center - 1000.0;
        // The higher and the brighter, the earlier.
        let size = 0.7 + 1.7 * hash(i * 3 + 2).powi(5);
        let start = 67.0 + 13.0 * hash(i * 7) * (1.2 - size / 2.4) + 4.0 * (1.0 - high / 1010.0);
        let twinkle = 0.78 + 0.22 * (t * (1.6 + 2.0 * hash(i)) + hash(i * 5) * TAU).sin();
        let opacity = ramp(start, start + 3.0, t) * twinkle * lerp(0.35, 1.0, high / 1010.0);
        (opacity > 0.01)
            .then(|| svgr!(<circle cx={x} cy={y} r={size} fill="#fbeed2" opacity={opacity} />))
    };
    let planet = ramp(63.5, 67.0, t);
    let x = camera.center + 420.0;
    let y = camera.horizon - 300.0 + 2.2 * (t - 64.0);
    svgr!(
        {(0..230).filter_map(star).collect::<Vec<_>>()}
        <circle cx={x} cy={y} r="9" fill="#fbeed2" opacity={planet * 0.14} />
        <circle cx={x} cy={y} r="3.4" fill="#fff6df" opacity={planet} />
    )
}

/// A long evening cloud: flat below, two or three soft steps above. 1000 units wide.
fn cloud_shape(seed: u32) -> BezPath {
    let mut knots = vec![Point::new(0.0, 0.0)];
    for k in 1..12u32 {
        let u = k as f32 / 12.0;
        let rise = (u * std::f32::consts::PI).sin().powf(0.8);
        let bump = 0.45 + 0.55 * hash(seed * 19 + k);
        knots.push(Point::new(
            f64::from(1000.0 * u + 24.0 * spread(seed * 23 + k)),
            f64::from(-100.0 * rise * bump),
        ));
    }
    knots.push(Point::new(1000.0, 0.0));
    for k in (1..7u32).rev() {
        let u = k as f32 / 7.0;
        knots.push(Point::new(
            f64::from(1000.0 * u),
            f64::from(6.0 + 14.0 * hash(seed * 29 + k)),
        ));
    }
    let mut path = BezPath::new();
    spline(&mut path, &knots, true);
    path
}

/// Clouds far away, by their elevation above the horizon.
pub fn clouds(camera: &Camera, colors: &Palette, t: f32) -> Layer {
    static SHAPES: LazyLock<Vec<BezPath>> = LazyLock::new(|| (0..7).map(cloud_shape).collect());
    // x, elevation in pixels, width, height, strength.
    const PLACES: [(f32, f32, f32, f32, f32); 17] = [
        (-1250.0, 92.0, 1500.0, 26.0, 0.75),
        (-160.0, 74.0, 1050.0, 18.0, 0.8),
        (-980.0, 205.0, 1240.0, 40.0, 0.8),
        (150.0, 178.0, 900.0, 24.0, 0.7),
        (-420.0, 262.0, 640.0, 20.0, 0.55),
        (360.0, 330.0, 1150.0, 46.0, 0.6),
        (-1500.0, 400.0, 1300.0, 52.0, 0.5),
        (-200.0, 470.0, 760.0, 26.0, 0.4),
        (-900.0, 640.0, 1100.0, 60.0, 0.38),
        (300.0, 720.0, 1000.0, 48.0, 0.4),
        (-1300.0, 860.0, 1200.0, 60.0, 0.42),
        (-260.0, 930.0, 900.0, 42.0, 0.36),
        (420.0, 1040.0, 1200.0, 70.0, 0.44),
        (-1150.0, 1190.0, 1500.0, 84.0, 0.42),
        (100.0, 1290.0, 1000.0, 50.0, 0.34),
        (-700.0, 1430.0, 1300.0, 70.0, 0.36),
        (300.0, 1560.0, 1200.0, 74.0, 0.30),
    ];
    let one = |(i, &(x, high, width, height, strength)): (usize, &(f32, f32, f32, f32, f32))| {
        let y = camera.horizon - high;
        // The clouds are a few kilometers away: they move against the camera a little.
        let x = x + camera.center - 0.9 * camera.at.x + t * (1.2 + high * 0.0028);
        if !(-140.0..1220.0).contains(&y) || x > 1960.0 || x + width < -40.0 {
            return None;
        }
        let place = Transform {
            scale: (f64::from(width / 1000.0), f64::from(height / 100.0)).into(),
            ..Transform::translate(x, y)
        };
        let strength = strength * (1.0 - 0.45 * ramp(70.0, 84.0, t));
        Some(svgr!(
            <path transform={place} d={data(&SHAPES[i % SHAPES.len()])} fill="url(#cloud)" opacity={strength} />
        ))
    };
    let lit = color(colors.cloud);
    let shade = color(colors.cloud_shade);
    svgr!(
        <defs>
            <linearGradient id="cloud" x2="0" y2="1">
                <stop offset="0" stop-color={shade} stop-opacity="0" />
                <stop offset=".45" stop-color={shade} stop-opacity=".55" />
                <stop offset=".86" stop-color={lit} stop-opacity="1" />
                <stop offset="1" stop-color={lit} stop-opacity=".7" />
            </linearGradient>
        </defs>
        {PLACES.iter().enumerate().filter_map(one).collect::<Vec<_>>()}
    )
}

/// Wisps between the birds and the far clouds. They pass while the camera follows the bird.
pub fn wisps(camera: &Camera, t: f32) -> Layer {
    static SHAPES: LazyLock<Vec<BezPath>> = LazyLock::new(|| (20..24).map(cloud_shape).collect());
    let shown = ramp(6.5, 9.5, t) * ramp(24.5, 21.5, t);
    if shown <= 0.0 {
        return Layer::empty();
    }
    (0..26u32)
        .filter_map(|i| {
            let depth = 150.0 + 120.0 * hash(i * 11);
            let p = v3(
                -60.0 + 190.0 * hash(i * 11 + 1),
                62.0 + 110.0 * hash(i * 11 + 2),
                depth,
            );
            let (at, scale) = camera.project(p)?;
            let width = scale * (26.0 + 42.0 * hash(i * 11 + 3));
            let place = Transform {
                scale: (f64::from(width / 1000.0), f64::from(scale * (1.2 + 2.4 * hash(i * 11 + 4)) / 100.0)).into(),
                ..Transform::translate(at.x, at.y)
            };
            let visible = (-200.0..1200.0).contains(&at.y) && at.x < 1950.0 && at.x > -f64::from(width);
            visible.then(|| svgr!(
                <path transform={place} d={data(&SHAPES[i as usize % 4])} fill="url(#cloud)" opacity={shown * 0.5} />
            ))
        })
        .collect()
}

/// A bare tree, as strokes of decreasing width. Units are meters.
struct Tree {
    /// Start, end and width of every branch.
    branches: Vec<([f32; 2], [f32; 2], f32)>,
}

impl Tree {
    fn grow(seed: u32, height: f32) -> Self {
        let mut tree = Self {
            branches: Vec::new(),
        };
        tree.branch(
            [0.0, 0.0],
            1.57 + 0.05 * spread(seed),
            height * 0.21,
            height * 0.030,
            0,
            seed,
        );
        tree
    }

    /// A branch goes on as a slightly thinner branch, and side branches leave it.
    fn branch(
        &mut self,
        from: [f32; 2],
        angle: f32,
        length: f32,
        width: f32,
        depth: u32,
        seed: u32,
    ) {
        // Two bends make a branch look grown, not drawn with a ruler.
        let mut p = from;
        let mut a = angle;
        for k in 0..2u32 {
            a += 0.20 * spread(seed.wrapping_mul(31) + k);
            let q = [p[0] + a.cos() * length * 0.5, p[1] + a.sin() * length * 0.5];
            self.branches.push((p, q, width * (1.0 - 0.12 * k as f32)));
            p = q;
        }
        if depth == 11 || length < 0.22 {
            return;
        }
        let child = |k: u32| seed.wrapping_mul(5).wrapping_add(k * 1013 + 17);
        // Branches grow back up to the light.
        let lift = 0.13 * (1.57 - a);
        self.branch(
            p,
            a + lift + 0.24 * spread(child(9)),
            length * 0.86,
            width * 0.79,
            depth + 1,
            child(0),
        );
        let first = if hash(child(5)) > 0.5 { 1.0 } else { -1.0 };
        let count = 1 + u32::from(hash(child(6)) > 0.45);
        for k in 0..count {
            let s = child(k + 1);
            let side = if k == 0 { first } else { -first };
            let open = side * (0.55 + 0.45 * hash(s + 3));
            let (thin, short) = (0.50 + 0.14 * hash(s + 4), 0.55 + 0.27 * hash(s + 5));
            self.branch(
                p,
                a + open + lift,
                length * short,
                width * thin,
                depth + 2,
                s,
            );
        }
    }

    /// The branches in three widths, in pixels.
    fn draw(&self, camera: &Camera, at: [f32; 2], ink: Rgb, t: f32) -> Layer {
        let Some((foot, scale)) = camera.project(v3(at[0], 0.0, at[1])) else {
            return Layer::empty();
        };
        let reach = 14.0 * f64::from(scale);
        if foot.x < -reach || foot.x > 1920.0 + reach || foot.y - 1.6 * reach > 1080.0 {
            return Layer::empty();
        }
        let mut path = BezPath::new();
        let place = |p: [f32; 2]| {
            let sway = 0.010 * (p[1] * 0.12).powi(2) * (t * 0.8 + p[0] * 0.3).sin();
            Point::new(
                foot.x + f64::from((p[0] + sway) * scale),
                foot.y - f64::from(p[1] * scale),
            )
        };
        for &(a, b, width) in &self.branches {
            let (p, q) = (place(a), place(b));
            let half = f64::from(width * scale * 0.5).max(0.28);
            let along = (q - p) / (q - p).hypot().max(1e-6);
            let n = kurbo::Vec2::new(-along.y, along.x) * half;
            let reach = along * half * 0.5;
            path.move_to(p + n - reach);
            path.line_to(q + n * 0.8 + reach);
            path.line_to(q - n * 0.8 + reach);
            path.line_to(p - n - reach);
            path.close_path();
        }
        svgr!(<path d={data(&path)} fill={color(ink)} />)
    }
}

/// The marsh: hills, a row of trees, a mill, water, reeds and two bare trees.
pub fn land(camera: &Camera, colors: &Palette, t: f32) -> Layer {
    static TREES: LazyLock<[Tree; 3]> = LazyLock::new(|| {
        [
            Tree::grow(11, 15.0),
            Tree::grow(42, 12.5),
            Tree::grow(5, 10.0),
        ]
    });

    let horizon = f64::from(camera.horizon);
    if horizon > 1080.0 + 130.0 {
        return Layer::empty();
    }
    let [far, trees, near] = colors.land;

    // Hills are kilometers away and only slide a little.
    let ridge = |seed: u32, depth: f32, height: f32, step: f32| {
        let scale = FOCAL / depth;
        let mut path = BezPath::new();
        path.move_to((-20.0, horizon + 4.0));
        let mut x = -20.0f32;
        while x <= 1960.0 {
            let world = (x - camera.center) / scale + camera.at.x;
            let u = world / step;
            let h = 0.55 + 0.3 * wave_noise(u, seed) + 0.15 * wave_noise(u * 2.7, seed + 1);
            path.line_to((f64::from(x), horizon - f64::from(h * height * scale)));
            x += 12.0;
        }
        path.line_to((1960.0, horizon + 4.0));
        path.close_path();
        path
    };
    let hills = ridge(3, 9000.0, 320.0, 1900.0);
    let woods = ridge(8, 2600.0, 40.0, 130.0);

    // Poplars, a church and a mill at the horizon.
    let mut far_things = BezPath::new();
    let depth = 900.0;
    let scale = f64::from(FOCAL / depth);
    let foot = |x: f32| {
        (
            f64::from(camera.center) + f64::from(x - camera.at.x) * scale,
            horizon + 2.0,
        )
    };
    for i in 0..15u32 {
        let (x, y) = foot(235.0 + 13.0 * i as f32 + 5.0 * spread(i));
        let h = f64::from(25.0 + 9.0 * hash(i + 60)) * scale;
        let w = h * 0.13;
        far_things.move_to((x, y));
        far_things.curve_to(
            (x - w * 1.4, y - h * 0.3),
            (x - w * 0.7, y - h * 0.8),
            (x, y - h),
        );
        far_things.curve_to(
            (x + w * 0.7, y - h * 0.8),
            (x + w * 1.4, y - h * 0.3),
            (x, y),
        );
        far_things.close_path();
    }
    {
        let (x, y) = foot(-560.0);
        let s = scale;
        for (dx, w, h) in [(0.0, 9.0, 30.0), (20.0, 32.0, 15.0)] {
            let (l, r) = (x + (dx - w * 0.5) * s, x + (dx + w * 0.5) * s);
            far_things.move_to((l, y));
            far_things.line_to((l, y - h * s));
            far_things.line_to((x + dx * s, y - (h + if w < 10.0 { 24.0 } else { 9.0 }) * s));
            far_things.line_to((r, y - h * s));
            far_things.line_to((r, y));
            far_things.close_path();
        }
    }
    let mill = {
        let (x, y) = foot(-250.0);
        let s = scale * 1.25;
        far_things.move_to((x - 8.0 * s, y));
        far_things.line_to((x - 4.6 * s, y - 25.0 * s));
        far_things.quad_to((x, y - 31.0 * s), (x + 4.6 * s, y - 25.0 * s));
        far_things.line_to((x + 8.0 * s, y));
        far_things.close_path();
        let hub = Point::new(x, y - 26.0 * s);
        let mut sails = BezPath::new();
        for k in 0..4 {
            let a = f64::from(t * 0.32 + k as f32 * TAU / 4.0);
            let along = kurbo::Vec2::from_angle(a);
            let side = kurbo::Vec2::new(-along.y, along.x);
            sails.move_to(hub);
            sails.line_to(hub + along * 21.0 * s);
            sails.line_to(hub + along * 21.0 * s + side * 3.6 * s);
            sails.line_to(hub + along * 5.0 * s + side * 3.6 * s);
            sails.line_to(hub + along * 5.0 * s);
            sails.close_path();
        }
        sails
    };

    // The ground, and water that mirrors the sky.
    let ground = |x: f32, z: f32| camera.project(v3(x, 0.0, z)).map(|p| p.0);
    let mut water = BezPath::new();
    for (seed, x, z, w, d) in [
        (1u32, 10.0f32, 250.0f32, 90.0f32, 60.0f32),
        (2, 120.0, 420.0, 150.0, 90.0),
        (3, -90.0, 330.0, 90.0, 60.0),
        (4, -16.0, 120.0, 22.0, 16.0),
        (5, 72.0, 135.0, 24.0, 14.0),
        (6, 5.0, 78.0, 11.0, 7.0),
        (7, 62.0, 82.0, 14.0, 6.0),
        (8, -40.0, 700.0, 260.0, 170.0),
        (9, 300.0, 900.0, 300.0, 200.0),
        (10, -8.0, 47.0, 7.0, 4.5),
        (11, 34.0, 52.0, 9.0, 4.0),
    ] {
        let knots: Vec<Point> = (0..16u32)
            .filter_map(|k| {
                let a = k as f32 / 16.0 * TAU;
                let r = 0.78 + 0.3 * hash(seed * 100 + k);
                ground(x + a.cos() * w * r, z + a.sin() * d * r)
            })
            .collect();
        if knots.len() == 16 {
            spline(&mut water, &knots, true);
        }
    }
    let sun_x = f64::from(camera.center) - 322.0;
    let shine = ramp(66.0, 48.0, t);
    let glints = {
        let mut path = BezPath::new();
        for i in 0..70u32 {
            let deep = hash(i * 9).powf(1.7);
            let y = horizon + 4.0 + f64::from(deep) * 190.0;
            let wide = f64::from((10.0 + 60.0 * deep) * (0.5 + hash(i * 9 + 1)));
            let flicker = f64::from(
                (t * (1.4 + hash(i * 9 + 2)) + hash(i * 9 + 3) * TAU)
                    .sin()
                    .max(0.0),
            );
            let x = sun_x + f64::from(spread(i * 9 + 4) * (46.0 + 70.0 * deep));
            let thick = 0.6 + 2.2 * f64::from(deep);
            path.move_to((x - wide * flicker, y));
            path.quad_to((x, y - thick), (x + wide * flicker, y));
            path.quad_to((x, y + thick), (x - wide * flicker, y));
            path.close_path();
        }
        path
    };

    // Reeds stand in rows. Each blade bends in the same slow wind.
    let mut beds = [BezPath::new(), BezPath::new()];
    for (row, (z, x0, x1, height, count)) in [
        (210.0f32, -190.0f32, 260.0f32, 2.6f32, 420u32),
        (150.0, -20.0, 110.0, 2.6, 300),
        (103.0, 6.0, 62.0, 2.9, 240),
        (92.0, 2.0, 64.0, 2.8, 260),
        (66.0, -40.0, 90.0, 2.4, 330),
        (42.0, -30.0, 70.0, 2.4, 330),
    ]
    .into_iter()
    .enumerate()
    {
        let path = &mut beds[usize::from(row >= 2)];
        for i in 0..count {
            let seed = i * 5 + row as u32 * 9001;
            let x = lerp(x0, x1, (i as f32 + hash(seed)) / count as f32);
            // Gaps where the water is.
            if wave_noise(x * 0.09 + row as f32 * 3.0, 77) < -0.22 {
                continue;
            }
            let z = z + 4.0 * spread(seed + 1);
            let Some((foot, s)) = camera.project(v3(x, 0.0, z)) else {
                continue;
            };
            let s = f64::from(s);
            if !(-30.0..1950.0).contains(&foot.x) || foot.y - 3.5 * s > 1090.0 {
                continue;
            }
            let h = f64::from(height * (0.6 + 0.6 * hash(seed + 2))) * s;
            let wind = 0.10 * (t * 1.1 - x * 0.21 + z * 0.05).sin() + 0.05 * spread(seed + 3);
            let bend = f64::from(wind) * h;
            let w = 0.07 * s + 0.35;
            path.move_to((foot.x - w, foot.y));
            path.quad_to(
                (foot.x - w * 0.6, foot.y - h * 0.6),
                (foot.x + bend, foot.y - h),
            );
            path.quad_to((foot.x + w, foot.y - h * 0.5), (foot.x + w * 1.8, foot.y));
            path.close_path();
        }
        // The dense foot of the reeds.
        let mut base = Vec::new();
        for k in 0..=150u32 {
            let x = lerp(x0, x1, k as f32 / 150.0);
            let thick = ramp(-0.40, 0.15, wave_noise(x * 0.09 + row as f32 * 3.0, 77));
            let ends = ramp(0.0, 0.06, k as f32 / 150.0) * ramp(1.0, 0.94, k as f32 / 150.0);
            let h = height * thick * ends * (0.46 + 0.16 * hash(k + row as u32 * 500));
            if let Some((p, _)) = camera.project(v3(x, h, z)) {
                base.push(p);
            }
        }
        if let (Some(a), Some(b)) = (ground(x1, z - 0.4), ground(x0, z - 0.4)) {
            base.push(a);
            base.push(b);
            path.move_to(base[0]);
            base[1..].iter().for_each(|p| path.line_to(*p));
            path.close_path();
        }
    }

    let water_top = color(mix(colors.sky[4], colors.sky[3], 0.5));
    let water_low = color(mix(colors.sky[2], colors.sky[1], 0.4));
    let mist = color(mix(colors.sky[4], colors.cloud, 0.5));
    let grass = color(mix(near, trees, 0.62));
    let earth = color(near);
    svgr!(
        <defs>
            <linearGradient id="water" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={horizon} y2={horizon + 210.0}>
                <stop offset="0" stop-color={water_top} />
                <stop offset="1" stop-color={water_low} />
            </linearGradient>
            <linearGradient id="ground" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={horizon} y2={horizon + 200.0}>
                <stop offset="0" stop-color={color(trees)} />
                <stop offset=".3" stop-color={grass} />
                <stop offset="1" stop-color={earth} />
            </linearGradient>
            <linearGradient id="mist" gradientUnits="userSpaceOnUse" x1="0" x2="0" y1={horizon - 46.0} y2={horizon + 34.0}>
                <stop offset="0" stop-color={mist} stop-opacity="0" />
                <stop offset=".6" stop-color={mist} stop-opacity=".62" />
                <stop offset="1" stop-color={mist} stop-opacity="0" />
            </linearGradient>
        </defs>
        <path d={data(&hills)} fill={color(far)} opacity=".62" />
        <path d={data(&woods)} fill={color(mix(far, trees, 0.6))} />
        <path d={data(&far_things)} fill={color(trees)} />
        <path d={data(&mill)} fill={color(trees)} />
        <rect x="0" y={horizon} width="1920" height="400" fill="url(#ground)" />
        <path d={data(&water)} fill="url(#water)" />
        <path d={data(&glints)} fill={color(mix(colors.sun, colors.cloud, 0.45))} opacity={0.85 * shine} />
        <rect x="0" y={horizon - 46.0} width="1920" height="80" fill="url(#mist)" />
        <path d={data(&beds[0])} fill={color(mix(trees, near, 0.35))} />
        {TREES[2].draw(camera, [98.0, 150.0], mix(trees, near, 0.5), t)}
        <path d={data(&beds[1])} fill={earth} />
        {TREES[0].draw(camera, [-9.5, 58.0], colors.ink, t)}
        {TREES[1].draw(camera, [-27.0, 66.0], colors.ink, t)}
    )
}

/// The pole and its five wires.
pub fn wires_and_pole(camera: &Camera, colors: &Palette, t: f32) -> Layer {
    let Some((_, scale)) = camera.project(v3(0.0, 8.0, 0.0)) else {
        return Layer::empty();
    };
    if scale < 24.0 {
        return Layer::empty();
    }
    let ink = color(colors.ink);
    let mut lines = BezPath::new();
    for wire in 0..5 {
        let points: Vec<Point> = (0..=64)
            .filter_map(|k| {
                let x = lerp(wires::POLE - 6.0, 9.0, k as f32 / 64.0);
                // On the other side of the pole the wires sag the other way.
                let y = if x < wires::POLE {
                    wires::height(wire, 2.0 * wires::POLE - x, t)
                } else {
                    wires::height(wire, x, t)
                };
                camera.project(v3(x, y, 0.0)).map(|p| p.0)
            })
            .collect();
        if points.len() > 2 {
            spline(&mut lines, &points, false);
        }
    }
    let at = |x: f32, y: f32| camera.project(v3(x, y, 0.0)).map_or(Point::ZERO, |p| p.0);
    let mut pole = BezPath::new();
    let mut glass = BezPath::new();
    let (l, r) = (wires::POLE - 0.21, wires::POLE - 0.06);
    pole.move_to(at(l, 9.62));
    pole.line_to(at(l + 0.075, 9.68));
    pole.line_to(at(r, 9.62));
    pole.line_to(at(r + 0.03, 3.0));
    pole.line_to(at(l - 0.03, 3.0));
    pole.close_path();
    for wire in 0..TUNE.len().min(5) {
        let y = wires::LOWEST + wires::GAP * wire as f32;
        // An iron pin and an insulator of glass.
        for (a, b, h) in [
            (r - 0.01, wires::POLE - 0.022, 0.012),
            (wires::POLE - 0.03, wires::POLE - 0.022, 0.05),
        ] {
            pole.move_to(at(a, y + h * 0.5 - 0.02));
            pole.line_to(at(b, y + h * 0.5 - 0.02));
            pole.line_to(at(b, y - h * 0.5 - 0.02));
            pole.line_to(at(a, y - h * 0.5 - 0.02));
            pole.close_path();
        }
        let knots = [
            at(wires::POLE - 0.030, y - 0.035),
            at(wires::POLE - 0.034, y + 0.020),
            at(wires::POLE - 0.016, y + 0.045),
            at(wires::POLE + 0.004, y + 0.045),
            at(wires::POLE + 0.022, y + 0.020),
            at(wires::POLE + 0.018, y - 0.035),
        ];
        spline(&mut glass, &knots, true);
    }
    let grain = {
        let mut path = BezPath::new();
        for k in 0..7u32 {
            let x = lerp(l + 0.015, r - 0.012, hash(k * 3 + 2));
            let y = 9.5 - 0.23 * k as f32;
            path.move_to(at(x, y));
            path.line_to(at(x + 0.003, y - 0.35 - 0.3 * hash(k)));
        }
        path
    };
    svgr!(
        <path d={data(&lines)} fill="none" stroke={ink} stroke-width={(0.0062 * scale).max(0.7)} />
        <path d={data(&pole)} fill={ink} />
        <path d={data(&grain)} fill="none" stroke={color(colors.light)} stroke-opacity=".28" stroke-width={0.004 * scale} stroke-linecap="round" />
        <path d={data(&glass)} fill={color(mix(colors.ink, colors.sky[1], 0.45))} stroke={ink} stroke-width={0.005 * scale} />
    )
}

/// The grain of the wood and the paper, printed over everything.
pub fn grain_image() -> ImageData<'static> {
    let (width, height) = (1920usize, 1080usize);
    let mut pixels = vec![0u8; width * height * 4];
    for y in 0..height {
        for x in 0..width {
            let (fx, fy) = (x as f32, y as f32);
            // Rings of the plank: long horizontal lines that bend around two knots.
            let mut bend = 26.0 * wave_noise(fx * 0.0016, 5) + 9.0 * wave_noise(fx * 0.0051, 6);
            for (kx, ky, size) in [(430.0f32, 250.0f32, 60.0f32), (1500.0, 760.0, 80.0)] {
                let (dx, dy) = ((fx - kx) / (size * 3.4), (fy - ky) / size);
                bend += (fy - ky).signum() * size * 0.55 * (-(dx * dx + dy * dy)).exp();
            }
            let v = (fy + bend) * 0.115;
            let ring = 0.6 * wave_noise(v, 9) + 0.4 * wave_noise(v * 2.9, 10);
            let fibre = wave_noise(fx * 0.045 + 40.0 * hash(y as u32), 1000 + y as u32);
            let speck = spread((y * width + x) as u32);
            let tone = 0.020 * ring + 0.016 * fibre + 0.022 * speck;
            // The edges of a print carry a little more ink.
            let (ex, ey) = (fx / 960.0 - 1.0, fy / 540.0 - 1.0);
            let edge = f32::midpoint(ex * ex, ey * ey).powi(3) * 0.15;
            let tone = tone - edge;
            let i = (y * width + x) * 4;
            let alpha =
                (tone.abs() * 255.0 + hash((y * width + x) as u32 ^ 0xabcd)).min(255.0) as u8;
            if tone > 0.0 {
                // Premultiplied warm white.
                pixels[i] = alpha;
                pixels[i + 1] = (f32::from(alpha) * 0.95) as u8;
                pixels[i + 2] = (f32::from(alpha) * 0.84) as u8;
            }
            pixels[i + 3] = alpha;
        }
    }
    fframes::media::rendered_image(width as u32, height as u32, pixels)
}
