use std::{array::from_fn, f64::consts::TAU, sync::LazyLock};

use fframes::{Transform, svgr};
use kurbo::{BezPath, Point, Vec2};

use crate::{
    drawing::{
        CENTER, Ends::Open, GOLD, LIGHT, Layer, Style, data, dot, glint, layers, noise, place,
        ring, smoothstep, spline, stroke,
    },
    koi::Koi,
};

pub fn draw(time: f64, angle: f64, koi: &[Koi; 2], style: Style) -> Layer {
    static GRID: LazyLock<Layer> = LazyLock::new(grid);
    let zoom = 1.05
        + 0.065 * (angle - 0.25).sin()
        + 0.23 * smoothstep((time - 3.58) / 2.7) * smoothstep((9.7 - time) / 2.1);
    let camera = place(CENTER - CENTER.to_vec2() * zoom, 0., zoom);
    let (background, light) = match style {
        Style::Paint => (water(angle), reflections(angle)),
        Style::Ink => (GRID.clone(), Layer::empty()),
    };
    svgr!(
        <g transform={camera}>
            {background}
            {sparkles(angle)}
            {koi[0].draw(style)}
            {koi[1].draw(style)}
            {light}
            {lilies(angle, style)}
            {small_ripples(time)}
            {drifting_petals(angle, style)}
        </g>
    )
}

fn water(angle: f64) -> Layer {
    let transform = Transform {
        scale: (3.40 + 0.11 * angle.cos(), 2.44 + 0.09 * (2. * angle).sin()).into(),
        ..place(CENTER, -10. + 4. * angle.sin(), 1.)
    };
    let wave = |x: f64, y: f64| {
        Point::new(
            x + 5. * (y * 0.025 + 2. * angle).cos(),
            y + 7. * (2. * angle + x * 0.019 + y * 0.012).sin()
                + 4. * (x * 0.035 - 3. * angle + y * 0.018).cos(),
        )
    };
    // Broad, broken streaks of light and two closely spaced wave trains.
    let bands = [112., 184., 206., 291., 331., 520.];
    let streaks = layers(0..90, |i| {
        let x = 620. * noise(i + 30) - 200. + 10. * (2. * angle + f64::from(i)).sin();
        let band = bands[i as usize % bands.len()];
        let y = band + 43. * (noise(i + 59) - 0.5);
        let length = 50. + 230. * noise(i + 9);
        let width = 3. + 24. * noise(i + 100);
        let mut path = BezPath::new();
        path.move_to(wave(x, y));
        path.curve_to(
            wave(x + length * 0.3, y - width),
            wave(x + length * 0.7, y - width * 0.8),
            wave(x + length, y),
        );
        path.line_to(wave(x + length * 0.9, y + width * 0.4));
        path.quad_to(wave(x + length * 0.4, y + width * 0.2), wave(x, y));
        let color = if noise(i + 44) > 0.73 {
            "#052747"
        } else {
            "#defbff"
        };
        let opacity = (0.20 + 0.62 * noise(i)) * (1. - y / 820.);
        svgr!(<path d={data(&path)} fill={color} opacity={opacity}/>)
    });
    let mut ripples = BezPath::new();
    for (y, count, spacing) in [(345., 7, 4.3), (435., 9, 6.7)] {
        for i in 0..count {
            let knots: [_; 18] = from_fn(|j| {
                let x = j as f64 * 32.;
                wave(x, y + f64::from(i) * spacing + 5. * (x * 0.035).cos())
            });
            ripples.extend(spline(&knots, Open));
        }
    }
    svgr!(
        <g transform={transform}>
            <g transform="translate(-256 -384)">
                <linearGradient id="depth" x2="0" y2="1">
                    <stop stop-color="#93b5c5"/><stop offset=".28" stop-color="#303f59"/>
                    <stop offset=".50" stop-color="#153539"/><stop offset="1" stop-color="#021828"/>
                </linearGradient>
                <rect width="512" height="768" fill="url(#depth)"/>
                {streaks}
                {stroke(&ripples, "#8ae9f7", 2.5, 0.42)}
            </g>
        </g>
        <rect x="-70" y="-75" width="1220" height="1500" fill="url(#jade)"/>
    )
}

fn grid() -> Layer {
    let mut lines = BezPath::new();
    for i in -15..=15 {
        let step = f64::from(i) * 58.;
        lines.move_to((CENTER.x + step, -50.));
        lines.line_to((CENTER.x + step, 1450.));
        lines.move_to((-50., CENTER.y + step));
        lines.line_to((1150., CENTER.y + step));
    }
    let mut ticks = BezPath::new();
    for i in 0..96 {
        let radial = Vec2::from_angle(f64::from(i) * TAU / 96.);
        ticks.move_to(CENTER + radial * 438.);
        ticks.line_to(CENTER + radial * if i % 8 == 0 { 420. } else { 433. });
    }
    let circles = layers([149., 305., 437., 443.], |r| {
        ring(CENTER, r, GOLD, 1.4, 0.35)
    });
    svgr!(
        <rect x="-70" y="-75" width="1220" height="1500" fill="url(#night)"/>
        {stroke(&lines, "#92dee2", 1., 0.12)}
        {circles}
        {stroke(&ticks, LIGHT, 1.5, 0.65)}
    )
}

fn sparkles(angle: f64) -> Layer {
    layers(0..188, |i| {
        let p = Point::new(
            noise(i) * 1110. + 8. * (angle + noise(i + 19) * 6.).sin(),
            noise(i + 428) * 1420. + 6. * (2. * angle + f64::from(i)).cos(),
        );
        let pulse = 0.5 + 0.5 * (3. * angle + f64::from(i)).cos();
        let radius = 0.95 + 3.2 * noise(i + 830).powi(3);
        let color = if i % 2 == 0 { LIGHT } else { "#9afffa" };
        svgr!(
            {dot(p, radius, color, 0.34 + pulse * 0.46)}
            {(i % 6 == 0).then(|| glint(p, 12. * pulse.powi(15)))}
        )
    })
}

/// Short flashes on the surface pass over the fish.
fn reflections(angle: f64) -> Layer {
    layers(0..125, |i| {
        let y = noise(i + 82) * 1090.;
        let x = 960. - y * 0.53 + (noise(i + 94) - 0.5) * 530. + 23. * (angle + f64::from(i)).sin();
        let pulse = (0.5 + 0.5 * (4. * angle + f64::from(i)).cos()).powi(4);
        let length = 6. + noise(i + 347) * 65. * pulse;
        let transform = Transform {
            scale: (length, 1.).into(),
            ..Transform::translate(x, y)
        };
        svgr!(
            <path transform={transform} d="M0 0Q.5 -2 1 -9Q.55 3 0 0" fill={LIGHT} opacity={pulse * 0.58}/>
            {(i % 6 == 0).then(|| glint(Point::new(x, y), 18. * pulse * pulse))}
        )
    })
}

fn small_ripples(time: f64) -> Layer {
    let centers = [(128., 386.), (960., 920.), (369., 1191.), (734., 144.)];
    let mut rings = Vec::new();
    for (i, p) in centers.into_iter().enumerate() {
        let age = (time / 4. + i as f64 * 0.23).fract();
        for t in [age, age - 0.1] {
            if t > 0. {
                let opacity = 0.57 * smoothstep(t / 0.1) * (1. - age).powi(2);
                rings.push(ring(p.into(), 8. + 108. * t, LIGHT, 1.7, opacity));
            }
        }
    }
    rings.into()
}

/// Shared geometry for the seven lily pads and the floating petals.
pub static PLANTS: LazyLock<Layer> = LazyLock::new(|| {
    let edge = |angle: f64| {
        let radius = 98. + 3. * (13. * angle).sin() + 2. * (31. * angle).cos();
        Vec2::from_angle(angle) * radius
    };
    let knots: [_; 121] = from_fn(|i| edge(0.10 + i as f64 * (TAU - 0.23) / 120.).to_point());
    let mut leaf = spline(&knots, Open);
    leaf.quad_to((42., -3.), (8., 0.));
    leaf.close_path();
    let mut veins = BezPath::new();
    for i in 0..18 {
        let angle = 0.25 + f64::from(i) * 0.34;
        let tip = edge(angle);
        let bend = |along, across| (tip * along + tip.turn_90() * across).to_point();
        veins.move_to(Point::ZERO);
        veins.quad_to(bend(0.6, 0.11), tip.to_point());
        veins.move_to(bend(0.55, 0.055));
        veins.quad_to(bend(0.69, 0.17), edge(angle + 0.13).to_point());
    }
    svgr!(
        <path id="leaf" d={data(&leaf)}/>
        <path id="veins" d={data(&veins)}/>
        <path id="petal" d="M-24 0C-10 -3 9 -22 24 -7L20 -2L26 0C12 20 -13 13 -24 0"/>
    )
});

fn lilies(angle: f64, style: Style) -> Layer {
    let pads = [
        (1050., 146., 186., 149.),
        (860., 25., 123., 74.),
        (1106., 354., 82., 160.),
        (107., 1298., 171., -39.),
        (-40., 1102., 105., -12.),
        (290., 1363., 88., 158.),
        (702., -24., 65., 34.),
    ];
    let leaves = layers(pads, |(x, y, radius, rotation)| {
        let phase = angle + rotation;
        let p = Point::new(x + 5. * phase.cos(), y + 7. * phase.sin());
        let transform = place(p, rotation + 6. * phase.sin(), radius / 100.);
        let shadow = match style {
            Style::Paint => svgr!(<use href="#leaf" transform="translate(12 11)" fill="#00182e"
                                       stroke="#00182e" stroke-width="7" opacity=".56"/>),
            Style::Ink => Layer::empty(),
        };
        svgr!(
            <g transform={transform}>
                {shadow}
                <use href="#leaf" fill={style.pick("url(#pad)", "#0e3045")}
                     stroke={style.pick("#a6ecbd", GOLD)} stroke-width="1.1"/>
                <use href="#veins" fill="none" stroke={LIGHT} stroke-width=".65" opacity=".32"/>
                {dew(Point::new(-28., 18.), 5.1)}
                {dew(Point::new(-40., 24.), 2.3)}
                {dew(Point::new(17., -39.), 3.)}
            </g>
        )
    });
    svgr!(
        {leaves}
        {flower(Point::new(925., 164.), 122., angle, style)}
        {flower(Point::new(67., 1207.), 81., -angle, style)}
    )
}

fn dew(p: Point, radius: f64) -> Layer {
    svgr!(
        {dot(p, radius * 1.12, "#002736", 0.74)}
        {dot(p - (0., 1.), radius, "url(#silk)", 0.55)}
        {dot(p - (1., 2.), radius * 0.38, "white", 1.)}
    )
}

fn flower(center: Point, radius: f64, angle: f64, style: Style) -> Layer {
    let p = center + (7. * angle.sin(), 8. * angle.cos());
    let mut petals = Vec::new();
    for row in [0., 1., 2.] {
        for i in 0..9 {
            let turn = f64::from(i) * 40. + row * 21. + noise(i) * 6.;
            let scale = radius / 100.
                * (1.06 - 0.25 * row - noise(i + 2) * 0.11 + 0.055 * (2. * angle + row).cos());
            petals.push(svgr!(
                <g transform={place(Point::ZERO, turn, scale)}>
                    <path d="M0 0C-44 -36 -18 -65 0 -100C17 -77 42 -31 0 0"
                          fill={style.pick("url(#bloom)", "#133046")} stroke={style.pick("#ffefd9", GOLD)} stroke-width="1.8"/>
                    <path d="M0 -1Q-13 -37 -1 -91Q-29 -48 0 -1" fill="#fff6ce" opacity=".32"/>
                </g>
            ));
        }
    }
    let pollen = layers(0..48, |i| {
        let i = f64::from(i);
        let offset = Vec2::from_angle(i * 2.4) * (radius * i.sqrt() * 0.03);
        dot(offset.to_point(), 2.4, LIGHT, 0.92)
    });
    svgr!(
        <g transform={place(p, 5. * angle.sin(), 1.)}>
            {dot(Point::new(9., 15.), radius * 0.80, "#021929", 0.44)}
            {petals}
            {dot(Point::ZERO, radius * 0.19, "#f69c20", 1.)}
            {pollen}
        </g>
    )
}

fn drifting_petals(angle: f64, style: Style) -> Layer {
    layers(0..14, |i| {
        let phase = angle + noise(i) * TAU;
        let x = noise(i + 39) * 1050. + 32. * phase.cos();
        let y = noise(i + 181) * 1325. + 18. * phase.sin();
        let turn = 45. * phase.cos() + noise(i) * 360.;
        petal(Point::new(x, y), turn, 0.35 + noise(i + 477) * 0.5, style)
    })
}

pub fn petal(p: Point, turn: f64, scale: f64, style: Style) -> Layer {
    svgr!(
        <g transform={place(p, turn, scale)}>
            <use href="#petal" transform="translate(3 7)" fill="#00152f" opacity=".36"/>
            <use href="#petal" fill={style.pick("url(#bloom)", "#c88347")} stroke="#fff6ce" stroke-width="1.35"/>
            <path d="M-23 0Q-3 11 19 -2Q-4 4 -23 0" fill="#fff6ce" opacity=".5"/>
        </g>
    )
}
