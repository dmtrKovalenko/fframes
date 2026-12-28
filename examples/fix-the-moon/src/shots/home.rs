//! The first bird comes back to the line that it fell out of. It is the cursor again.

use std::f32::consts::TAU;

use super::{
    alone::enter,
    healed::{crowd, shining},
    prompt::{AMBER, WHITE},
};
use crate::{
    bird::{Pose, STAND, Wings},
    cast::{Fly, Stand, between, blinks, heading, jerk, landing},
    clock::{
        DIVE, DOUBLE_TAKE, HOME, LANDED, NEXT, NEXT_ENTER, NEXT_KEYS, NEXT_PROMPT, REPLY,
        REPLY_KEYS, REQUEST,
    },
    light::{
        camera::{Camera, SHUTTER, travel},
        scene::{Lamp, World, lamp},
        water::Ring,
    },
    math::{V3, flash, glide, lerp, path, ramp, settle, track, unit, v3, wander},
    sparks::Burst,
    stage::Moment,
    terminal::{CELL, EM, Line},
};

/// The left end of the lines, on the water.
const START: V3 = v3(-9.75 * CELL, 0.0, 120.0);
/// From one line to the next.
const ABOVE: f32 = 0.54;
const SIZE: f32 = 0.5;

/// Its feet when it stands in for the letter of this column.
fn seat(column: f32) -> V3 {
    START + v3((column + 0.5) * CELL, 0.0, 0.03)
}

/// The column that it stands on. Its own keys take it to the next one, and those of the
/// other one push it there.
fn column(t: f32) -> f32 {
    let own: f32 = REPLY_KEYS
        .iter()
        .map(|key| settle(key - 0.045, key + 0.075, t))
        .sum();
    let back = lerp(own, 2.0, glide(NEXT_PROMPT + 0.03, NEXT_PROMPT + 0.29, t));
    let pushed: f32 = NEXT_KEYS
        .iter()
        .map(|key| settle(key - 0.02, key + 0.072, t))
        .sum();
    back + pushed
}

/// How high it is above the water.
fn hop(t: f32) -> f32 {
    let arc = |from: f32, to: f32, high: f32| {
        let k = unit(from, to, t);
        4.0 * k * (1.0 - k) * high
    };
    let own: f32 = REPLY_KEYS
        .iter()
        .map(|key| arc(key - 0.05, key + 0.075, 0.055))
        .sum();
    let pushed: f32 = NEXT_KEYS
        .iter()
        .map(|key| arc(key - 0.025, key + 0.075, 0.040))
        .sum();
    own + pushed
        + arc(NEXT_PROMPT + 0.02, NEXT_PROMPT + 0.30, 0.17)
        + arc(NEXT_ENTER, NEXT_ENTER + 0.19, 0.12)
}

/// Down from the moon.
fn gliding(t: f32) -> V3 {
    let end = seat(0.0) + V3::UP * (STAND * SIZE);
    path(
        &[
            (104.4, v3(3.4, 10.5, 88.0)),
            (HOME, v3(2.6, 8.4, 96.0)),
            (105.7, v3(0.9, 5.0, 107.5)),
            (106.15, v3(-0.4, 3.1, 113.4)),
            (106.7, v3(-1.6, 1.55, 117.8)),
            (107.15, v3(-2.22, 0.74, 119.6)),
            (LANDED, end),
        ],
        t,
    )
}

fn coming(t: f32) -> Pose {
    let at = gliding(t);
    let v = (gliding(t + 0.03) - gliding(t - 0.03)) * 16.0;
    let brake = ramp(106.35, 107.2, t);
    let glides = ramp(105.68, 105.78, t) * (1.0 - ramp(106.12, 106.22, t));
    let mut pose = Fly {
        at,
        scale: SIZE,
        velocity: v.normalize().lerp(v3(0.55, 0.75, 0.55), brake),
        roll: 0.25 * (t * 2.2).sin() * (1.0 - brake),
        beat: t * 7.6,
        rate: 7.6,
        power: (1.0 - glides) * lerp(0.9, 1.15, brake),
        fan: lerp(0.2, 1.0, brake),
        look: [0.0, -0.35 * brake],
        legs: ramp(106.8, 107.2, t),
        glow: 1.0,
        ..Default::default()
    }
    .pose();
    // It looks at the place where it wants to land.
    let aim = heading(-0.9, -0.25, 0.0);
    pose.head = pose.head.blend(&aim, brake);
    pose
}

/// Where the camera is when it needs a look.
const VIEWER: f32 = -1.42;
const BACK: f32 = -2.95;

/// What it does as a cursor.
fn standing(t: f32) -> Pose {
    let turned = ramp(NEXT_PROMPT + 0.02, NEXT_PROMPT + 0.24, t);
    let yaw = lerp(-0.62, -2.50, turned);
    let peck: f32 = REPLY_KEYS
        .iter()
        .map(|key| 1.0 - unit(0.03, 0.085, (t - key).abs()))
        .fold(0.0, f32::max);
    let look = jerk(
        &[
            (0.0, -0.75),
            (107.80, 0.05),
            (108.02, -0.55),
            (109.24, -2.55),
            (109.66, 1.05),
            (110.20, VIEWER),
            (110.94, BACK),
            (111.98, VIEWER - 0.15),
            (112.46, BACK),
            (114.60, -4.35),
            (114.86, BACK),
            (DOUBLE_TAKE - 0.02, VIEWER),
            (116.00, BACK + 0.1),
            (116.20, VIEWER),
        ],
        0.105,
        t,
    );
    let nod = jerk(
        &[
            (0.0, -0.20),
            (107.80, 0.80),
            (108.02, -0.42),
            (109.24, -0.10),
            (109.66, 0.42),
            (110.20, 0.05),
            (110.94, 0.05),
            (111.98, 0.22),
            (112.46, 0.05),
            (114.60, 0.40),
            (114.86, 0.08),
            (DOUBLE_TAKE - 0.02, 0.16),
            (116.00, 0.02),
            (116.20, 0.02),
            (116.44, -0.25),
        ],
        0.12,
        t,
    ) - 0.55 * peck;
    let tilt = jerk(
        &[
            (0.0, 0.0),
            (109.24, -0.18),
            (109.66, 0.0),
            (110.20, 0.30),
            (110.94, 0.0),
            (111.98, -0.22),
            (112.46, 0.0),
            (114.22, 0.38),
            (114.60, 0.0),
            (114.86, -0.36),
            (NEXT_ENTER, 0.0),
            (DOUBLE_TAKE + 0.14, 0.50),
            (116.00, 0.0),
        ],
        0.11,
        t,
    );
    let keys = REPLY_KEYS.iter().chain(&NEXT_KEYS);
    let bounce = keys.fold(0.0f32, |sum, key| sum.max(landing(key + 0.075, t) * 0.35));
    let sigh = ramp(116.36, 116.44, t);
    let ready = ramp(DIVE, DIVE + 0.05, t);
    let mut pose = Stand {
        feet: seat(column(t)) + V3::UP * hop(t),
        scale: SIZE,
        yaw,
        pitch: 0.72,
        look,
        nod,
        tilt,
        fluff: jerk(
            &[
                (0.0, 0.30),
                (107.62, 0.75),
                (107.95, 0.30),
                (110.35, 0.95),
                (110.94, 0.05),
                (111.6, 0.40),
                (112.0, 0.80),
                (112.6, 0.35),
                (NEXT_ENTER, 0.0),
                (DOUBLE_TAKE, 0.06),
                (116.40, 0.85),
                (DIVE, 0.0),
            ],
            0.16,
            t,
        ),
        // Happy, and later not so sure.
        lid: jerk(
            &[
                (0.0, 0.0),
                (110.42, 0.80),
                (110.92, 0.0),
                (116.20, 0.42),
                (116.36, 0.95),
                (DIVE + 0.01, 0.0),
            ],
            0.09,
            t,
        )
        .max(blinks(&[107.9, 109.45, 111.1, 112.4, 114.4, 115.92], t)),
        beak: 0.9
            * flash(112.02, 0.055, t)
                .max(flash(112.20, 0.065, t))
                .max(0.7 * flash(112.985, 0.05, t))
                .max(0.7 * flash(113.585, 0.05, t))
                .max(flash(DOUBLE_TAKE, 0.06, t))
                .max(flash(115.69, 0.09, t))
                .max(0.5 * sigh * (1.0 - ready)),
        crouch: (landing(LANDED, t) * 0.8)
            .max(landing(NEXT_PROMPT + 0.30, t) * 0.7)
            .max(landing(NEXT_ENTER + 0.19, t) * 0.8)
            .max(bounce)
            .max(0.45 * sigh)
            .max(0.95 * ready),
        glow: 1.0 + 0.35 * flash(112.1, 0.2, t) + 0.3 * flash(109.05, 0.2, t),
        ..Default::default()
    }
    .pose(t);
    // On the way back to the left, and when Enter throws it up, it needs its wings.
    let flutter = ramp(NEXT_PROMPT + 0.02, NEXT_PROMPT + 0.08, t)
        * (1.0 - ramp(NEXT_PROMPT + 0.25, NEXT_PROMPT + 0.38, t));
    let thrown =
        ramp(NEXT_ENTER, NEXT_ENTER + 0.04, t) * (1.0 - ramp(NEXT_ENTER + 0.17, 115.33, t));
    let wings = flutter.max(0.8 * thrown);
    if wings > 0.0 {
        pose.wings = [-0.5, 0.0, 0.5].map(|k| {
            let beat = ((t + k * SHUTTER) * 11.0 * TAU).sin();
            Wings {
                open: 0.85 * wings,
                flap: 0.35 + 0.9 * beat,
                bend: -0.25 * beat,
                ..Default::default()
            }
        });
        pose.fan = 0.5 * wings;
    }
    pose
}

/// Away, right past us.
fn leaving(t: f32, eye: V3) -> Pose {
    let from = seat(19.0) + V3::UP * (STAND * SIZE * 0.72);
    let to = eye - from;
    let way = path(
        &[
            (DIVE + 0.02, from),
            (DIVE + 0.13, from + to * 0.10 + V3::UP * 0.20),
            (DIVE + 0.25, from + to * 0.42 + V3::UP * 0.16),
            (DIVE + 0.36, from + to * 0.78 + V3::UP * 0.13),
            (DIVE + 0.46, from + to * 1.06 + V3::UP * 0.10),
        ],
        t,
    );
    let folded = ramp(DIVE + 0.20, DIVE + 0.28, t);
    Fly {
        at: way,
        scale: SIZE,
        velocity: to.normalize() + V3::UP * (0.8 * (1.0 - ramp(DIVE, DIVE + 0.2, t))),
        beat: (t - DIVE) * 9.0 + 0.5,
        rate: 9.0,
        power: 1.15 * (1.0 - folded),
        open: lerp(1.0, 0.35, folded),
        roll: 0.9 * folded,
        glow: 1.3,
        ..Default::default()
    }
    .pose()
}

fn hero(t: f32, eye: V3) -> Pose {
    if t < LANDED - 0.08 {
        return coming(t);
    }
    if t < LANDED + 0.12 {
        return between(
            &coming(t.min(LANDED)),
            &standing(t),
            settle(LANDED - 0.08, LANDED + 0.12, t),
        );
    }
    if t < DIVE + 0.05 {
        return standing(t);
    }
    between(
        &standing(t),
        &leaving(t, eye),
        ramp(DIVE + 0.05, DIVE + 0.11, t),
    )
}

/// Everything that is written, letter by letter.
fn lines<'a>(world: &mut World<'a>, t: f32) {
    // A new line moves the old ones up.
    let up = ABOVE * settle(NEXT_PROMPT - 0.03, NEXT_PROMPT + 0.10, t);
    let dim = |c: [f32; 3], k: f32| c.map(|c| c * k);
    let mut put = |text: &'a str, column: usize, high: f32, color: [f32; 3], solid: f32| {
        world.lines.push(Line {
            text,
            at: START + v3(column as f32 * CELL, high, 0.0),
            em: EM,
            color,
            solid,
        });
    };
    // They light up out of the dark when the bird comes closer.
    let old =
        ramp(HOME + 0.1, HOME + 1.1, t) * (1.0 - ramp(NEXT_PROMPT - 0.02, NEXT_PROMPT + 0.12, t));
    if old > 0.0 {
        put(">", 0, ABOVE + up, dim(GREY, 0.5), old);
        put(REQUEST, 2, ABOVE + up, dim(WHITE, 0.34), old);
    }
    for (i, key) in REPLY_KEYS.iter().enumerate() {
        if t < *key {
            break;
        }
        let new = (-(t - key) * 4.5).exp();
        let calm = lerp(1.0, 0.42, ramp(NEXT_PROMPT, NEXT_PROMPT + 0.5, t));
        let warm = [1.0, 0.66, 0.34].map(|c| c * (0.66 * calm + 5.0 * new));
        put(&REPLY[i..=i], i, up, warm, 1.0);
    }
    if t >= NEXT_PROMPT {
        put(">", 0, 0.0, GREY, 1.0);
    }
    for (i, key) in NEXT_KEYS.iter().enumerate() {
        if t < *key {
            break;
        }
        let new = (-(t - key) * 9.0).exp();
        let sent = 1.4 * flash(NEXT_ENTER, 0.16, t);
        let light = dim(WHITE, 1.0 + 1.8 * new + sent);
        put(&NEXT[i..=i], 2 + i, 0.0, light, 1.0);
    }
}

const GREY: [f32; 3] = [0.20, 0.205, 0.22];

/// Beside the bird, and far enough to read.
fn camera(t: f32, size: [usize; 2]) -> Camera {
    let x = track(
        &[
            (HOME, 0.05),
            (107.4, 0.0),
            (109.0, -0.24),
            (110.6, -0.18),
            (112.6, 0.20),
            (113.9, 0.70),
            (115.3, 2.02),
            (116.4, 2.12),
        ],
        t,
    );
    let far = track(
        &[
            (HOME, 3.55),
            (107.4, 2.90),
            (109.2, 2.16),
            (110.5, 2.12),
            (112.6, 2.80),
            (113.9, 2.92),
            (115.3, 1.54),
            (116.4, 1.36),
        ],
        t,
    );
    let shake = 0.018 * flash(NEXT_ENTER, 0.12, t);
    let eye = v3(x, lerp(0.40, 0.66, ramp(1.4, 3.1, far)), START.z + far)
        + wander(t * 0.5, 191) * 0.02
        + wander(t * 21.0, 192) * shake;
    Camera::look_at(eye, eye + v3(-0.155, 0.105, -1.0), 950.0, 0.0, size)
}

pub fn written(now: Moment) -> Vec<u8> {
    let t = now.t;
    let camera = camera(t, now.size);
    let eye = camera.eye;
    let mut world = now.world(camera);
    shining(&mut world, t);
    crowd(&mut world, t, 0.75, 14.0);
    let mut pose = hero(t, eye);
    pose.way = travel(t, |t| {
        let eye = self::camera(t, now.size).eye;
        hero(t, eye).at - eye
    });
    let away = (pose.at - eye).dot(camera.forward);
    world.focus = if t < 106.9 {
        lerp(
            away,
            (START - eye).dot(camera.forward),
            ramp(106.2, 106.9, t),
        )
    } else {
        away.max(0.55)
    };
    // The moon is soft, but its golden seams can be seen.
    world.aperture = 2.5;
    world.gold.wider = 0.45;
    world.gold.light *= 1.5;
    lines(&mut world, t);
    // Every step rings on the water.
    let steps = REPLY_KEYS
        .iter()
        .enumerate()
        .map(|(i, key)| (key + 0.075, i as f32 + 1.0, 0.05))
        .chain(
            NEXT_KEYS
                .iter()
                .enumerate()
                .map(|(i, key)| (key + 0.072, i as f32 + 3.0, 0.035)),
        )
        .chain([
            (LANDED, 0.0, 0.10),
            (NEXT_PROMPT + 0.30, 2.0, 0.09),
            (NEXT_ENTER + 0.19, 19.0, 0.10),
            (DIVE + 0.06, 19.0, 0.12),
        ]);
    for (start, column, height) in steps {
        world.rings.push(Ring {
            light: AMBER.map(|c| c * 1.5 * height),
            ..Ring::touch(seat(column), start, height)
        });
    }
    // The moon draws an edge of light around it.
    for (side, power) in [(-0.8, 0.75), (0.9, 0.95)] {
        world.lamps.push(Lamp {
            halo: 0.0,
            ..lamp(
                pose.at + v3(side, 0.9, -0.9),
                [1.0, 0.86, 0.64],
                power,
                0.35,
            )
        });
    }
    // And the sky lights its face a little.
    world.lamps.push(Lamp {
        halo: 0.0,
        ..lamp(pose.at + v3(-0.5, 0.7, 1.3), [0.55, 0.70, 1.0], 0.22, 0.4)
    });
    // What it types is still light.
    for (i, key) in REPLY_KEYS.iter().enumerate() {
        world.batches.push(
            Burst {
                at: seat(i as f32) + V3::UP * 0.16,
                start: *key,
                spread: 0.12,
                count: 40,
                seed: 660 + i as u32,
                speed: v3(0.0, 0.42, 0.0),
                wild: v3(0.42, 0.30, 0.42),
                gravity: 0.35,
                drag: 1.7,
                life: 1.1,
                radius: 0.0026,
                color: AMBER.map(|c| c * 12.0),
                ..Default::default()
            }
            .at(t, 0.016),
        );
    }
    enter(&mut world, pose);
    world.swell = 0.004;
    world.chop = 0.0022;
    world.gold.moon *= 0.56;
    world.finish.exposure = 1.5;
    world.render()
}

/// The last words.
pub fn card(now: Moment) -> Vec<u8> {
    let mut bytes = vec![0u8; now.size[0] * now.size[1] * 4];
    for px in bytes.as_chunks_mut::<4>().0 {
        px[3] = 255;
    }
    bytes
}
