//! Someone types a request, and the cursor falls out of the line.

use crate::{
    clock::{CLOUDS, FALL, PROMPT, REQUEST, REQUEST_ENTER, REQUEST_KEYS},
    light::{
        camera::Camera,
        image::Image,
        post::{self, Finish},
        stroke::{self, Lens, Stroke},
        volume::{BILLOWS, CRUMBS},
    },
    math::{V3, glide, hash, lerp, ramp, spread, unit, v3},
    sparks::Burst,
    stage::Moment,
    terminal::{CELL, Cursor, Line},
};

/// The color of the light that becomes the first bird.
pub const AMBER: [f32; 3] = [1.0, 0.42, 0.10];
pub const WHITE: [f32; 3] = [0.62, 0.60, 0.56];
/// Everything above has 14 letters: `> fix the moon`.
const START: V3 = v3(-7.0 * CELL, 0.0, 0.0);
/// The clouds begin this far below the line.
const CEILING: f32 = -1.6;

/// Where the cursor is after it has left the line.
fn fallen(t: f32) -> V3 {
    let rest = Cursor::after(START, 14).at;
    let age = (t - FALL).max(0.0);
    // A small hop before it falls.
    rest + v3(0.22 * age, 0.75 * age - 5.2 * age * age, 0.0)
}

pub fn typed(now: Moment) -> Vec<u8> {
    let t = now.t;
    let at = fallen(t);
    let falling = ramp(FALL, FALL + 0.4, t);
    let rest = fallen(0.0);
    let follow = fallen(t - 0.07) - rest;
    let camera = {
        let middle = v3(0.0, 0.14, 0.0);
        let close = lerp(7.0, 6.3, glide(0.0, REQUEST_ENTER, t));
        let close = lerp(close, 3.4, glide(FALL - 0.2, CLOUDS - 0.3, t));
        let center = middle.lerp(v3(at.x, middle.y, 0.0), glide(FALL - 0.4, FALL + 0.8, t));
        let shake = v3(spread(now.frame), spread(now.frame ^ 0x51), 0.0)
            * (0.03 * ramp(FALL + 0.7, CLOUDS, t));
        let eye = center + V3::UP * (follow.y * 0.96 + 0.22 * falling) + v3(0.0, 0.0, close);
        let target = center + V3::UP * (follow.y + (at.y - rest.y - follow.y) * 0.75) + shake;
        Camera::look_at(eye, target, 1900.0, 0.03 * falling, now.size)
    };
    let mut image = Image::new(now.size[0], now.size[1]);
    if t < PROMPT {
        return post::develop(&image, &image.half(), &finish(now));
    }

    // The words.
    let typed = REQUEST_KEYS.partition_point(|key| *key <= t);
    let sent = ramp(REQUEST_ENTER, REQUEST_ENTER + 0.35, t);
    let dim = lerp(1.0, 0.45, sent);
    let grey = [0.16, 0.165, 0.18].map(|c| c * dim);
    for (text, column, color) in [
        (">", 0.0, grey),
        (&REQUEST[..typed], 2.0, WHITE.map(|c| c * dim)),
    ] {
        Line {
            text,
            at: START + v3(column * CELL, 0.0, 0.0),
            em: crate::terminal::EM,
            color,
            solid: 1.0,
        }
        .draw(&mut image, &camera, &[], false);
    }

    // The cursor: it blinks, waits, warms up, shivers and lets go.
    let mut cursor = Cursor::after(START, 2 + typed);
    let since = REQUEST_KEYS[..typed]
        .last()
        .map_or(t - PROMPT, |key| t - key - 0.1);
    let on = (since.max(0.0) % 1.06) < 0.62 || t > REQUEST_ENTER - 0.3;
    let warm = ramp(REQUEST_ENTER + 0.05, FALL, t);
    let small = ramp(FALL + 0.15, FALL + 0.85, t);
    let light = 1.0 + 1.6 * warm + 9.0 * small;
    cursor.color = std::array::from_fn(|i| lerp(WHITE[i], AMBER[i], warm) * light);
    if t > REQUEST_ENTER {
        let shiver = 0.011 * warm * (1.0 - falling);
        let step = (t * 60.0) as u32;
        cursor.at = at + v3(spread(step), spread(step ^ 0x4d) * 0.6, 0.0) * shiver;
        cursor.angle = -0.12 * warm * falling - 2.6 * unit(FALL, FALL + 1.2, t).powi(2)
            + spread(step ^ 5) * 0.05 * warm * (1.0 - falling);
        let ball = 0.10;
        cursor.size = cursor.size.map(|s| lerp(s, ball, small));
        cursor.round = lerp(cursor.round, ball * 0.5, small);
    }
    if on {
        cursor.draw(&mut image, &camera);
    }

    let lens = Lens {
        camera,
        focus: camera.eye.z,
        aperture: 0.0,
        haze: 0.0,
        mirror: false,
    };
    if t > FALL - 0.1 {
        // A trail of light, and embers that stay behind.
        let power = 7.0 * ramp(FALL + 0.1, FALL + 0.8, t);
        stroke::draw(&mut image, None, &lens, 26, |i, out| {
            let k = i as f32 / 26.0;
            let (a, b) = (fallen(t - k * 0.16), fallen(t - (k + 1.0 / 26.0) * 0.16));
            let fade = (1.0 - k).powi(2);
            out.push(Stroke::link(
                a,
                b,
                0.028 * fade + 0.004,
                [AMBER.map(|c| c * power * fade); 2],
            ));
        });
        for (k, start) in (0..18).map(|k| (k, FALL + k as f32 * 0.1)) {
            let batch = Burst {
                at: fallen(start),
                start,
                spread: 0.1,
                count: if k == 0 { 60 } else { 26 },
                seed: 400 + k,
                speed: v3(0.0, if k == 0 { 0.5 } else { -2.0 }, 0.0),
                wild: v3(0.5, 0.5, 0.35),
                gravity: 1.2,
                drag: 1.6,
                life: 0.9,
                radius: 0.0045,
                color: AMBER.map(|c| c * 8.0),
                sinks: false,
            }
            .at(t, 0.02);
            stroke::draw(&mut image, None, &lens, batch.count, &batch.make);
        }
        clouds(&mut image, &camera, cursor.at, light, t);
    }
    let glow = post::bloom(&image);
    post::develop(&image, &glow, &finish(now))
}

fn finish(now: Moment) -> Finish {
    Finish {
        frame: now.frame,
        exposure: 1.5,
        bloom: 0.20,
        grain: 0.7,
        // The first frames come out of the dark.
        black: 1.0 - ramp(0.1, 0.5, now.t),
        ..Default::default()
    }
}

/// The inside of clouds that only the falling light shows.
fn clouds(image: &mut Image, camera: &Camera, lamp: V3, light: f32, t: f32) {
    const STEPS: usize = 34;
    if camera.eye.y > CEILING + 3.0 {
        return;
    }
    let [w, h] = camera.size;
    let small = camera.resized([w / 4, h / 4]);
    let mut veil = Image::new(w / 4, h / 4);
    let seed = (t * 997.0) as u32;
    veil.paint(|x, y| {
        let ray = small.ray(x, y).normalize();
        let id = (y as u32) << 12 | x as u32;
        let jitter = hash(id ^ seed);
        let (mut sum, mut left) = ([0.0f32; 3], 1.0f32);
        let mut before = 0.35;
        for k in 0..STEPS {
            let far = 0.35 + 15.0 * ((k as f32 + jitter) / STEPS as f32).powf(1.6);
            let step = far - before;
            before = far;
            let p = camera.eye + ray * far;
            let deep = ramp(CEILING, CEILING - 4.0, p.y);
            if deep <= 0.0 {
                continue;
            }
            let q = p + v3(31.0, 0.0, 17.0);
            let shape = BILLOWS.at(q * (1.0 / 11.0)) * 0.9 + CRUMBS.at(q * (1.0 / 3.1)) * 0.38;
            let dense = ramp(0.42, 1.0, shape) * deep * 1.25;
            if dense < 0.003 {
                continue;
            }
            let caught = left * (1.0 - (-dense * step).exp());
            let to = lamp - p;
            let d2 = to.dot(to);
            let lit = 0.062 * light * (-0.17 * d2.sqrt()).exp() / (d2 + 0.10);
            for (i, s) in sum.iter_mut().enumerate() {
                *s += caught * (AMBER[i] * lit + [0.0006, 0.0014, 0.0022][i] * deep);
            }
            left *= (-dense * step).exp();
        }
        // What lies between the light and the eye covers it.
        [sum[0], sum[1], sum[2], left]
    });
    let veil = veil.blur(0.8);
    image.change(|x, y, p| {
        let v = veil.sample(x * 0.25, y * 0.25);
        let left = v[3].powf(0.45);
        [
            p[0] * left + v[0],
            p[1] * left + v[1],
            p[2] * left + v[2],
            0.0,
        ]
    });
}
