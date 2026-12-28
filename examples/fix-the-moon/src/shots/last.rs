//! One piece is left, and it is just large enough for one bird.

use std::f32::consts::TAU;

use super::{alone::enter, prompt::AMBER, stubborn::thread};
use crate::{
    bird::{Pose, heart},
    cast::{Fly, blinks, heading, jerk, yaw_of},
    clock::{CLICK, GOLD, HUSH, IGNITION},
    crowd::Crowd,
    light::{
        camera::Camera,
        scene::{Batch, Lamp, World, lamp},
        stone::Placed,
        stroke::Stroke,
        volume::SMOKE,
    },
    math::{
        Frame3, V3, bell, direction, flash, glide, hash, lerp, path, ramp, settle, spread, track,
        unit, v3, wander,
    },
    moon::{BALLS, MOON, RADIUS, wound},
    plan::PEBBLE,
    sparks::Burst,
    stage::{MOON_AT, Moment},
    swarm::{SEVEN, plumage},
};

/// The cuts.
pub const CLOSE: f32 = 87.0;
pub const EDGE: f32 = 89.32;

/// The old light of the moon.
const PALE: [f32; 3] = [0.62, 0.84, 1.0];
/// Close to the camera it is a little larger than the others.
const SIZE: f32 = 0.85;
/// It stops to breathe here.
const REST: (f32, f32) = (87.22, 87.53);

fn gap() -> V3 {
    MOON_AT + wound() * RADIUS
}

/// To the right along the wall of the moon.
fn right() -> V3 {
    V3::UP.cross(wound()).normalize()
}

/// The first bird with the pebble under it, all the way up from the water.
fn climb(t: f32) -> V3 {
    let (w, out) = (gap(), wound());
    let way = path(
        &[
            (HUSH + 0.05, w + out * 46.0 - V3::UP * 88.0),
            (85.9, w + out * 40.0 - V3::UP * 58.0),
            (CLOSE - 0.1, w + out * 21.0 - V3::UP * 11.0),
            (REST.0, w + out * 17.5 - V3::UP * 5.4),
            (REST.1, w + out * 16.8 - V3::UP * 5.9),
            (88.3, w + out * 10.5 - V3::UP * 1.5),
            (EDGE + 0.1, w + out * 4.6 + V3::UP * 0.8),
        ],
        t,
    );
    way + wander(t * 1.4, 171) * 0.12
}

/// How the wings press the body up, and what happens when they stop.
fn bird(t: f32) -> Pose {
    let at = climb(t);
    let tired = ramp(REST.0 - 0.02, REST.0 + 0.10, t) * (1.0 - ramp(REST.1, REST.1 + 0.12, t));
    let forward = -wound() + V3::UP * 0.55;
    let mut pose = Fly {
        at,
        scale: SIZE,
        velocity: forward,
        roll: 0.13 * (t * 2.7).sin(),
        pitch: 0.12 - 0.35 * tired,
        beat: t * 6.4,
        rate: 6.4,
        power: 1.08 * (1.0 - tired),
        fan: 0.7,
        look: [0.0, -0.10 - 0.75 * tired],
        glow: 1.0 - 0.35 * tired + 0.15 * (t * 5.0).sin(),
        ..Default::default()
    }
    .pose();
    for wings in &mut pose.wings {
        wings.flap = lerp(wings.flap, 0.55, tired);
        wings.bend = lerp(wings.bend, -0.1, tired);
    }
    // Eyes shut from the effort, longer and longer.
    let strain = 0.45 + 0.4 * ramp(88.4, 88.8, t);
    pose.lid = tired
        .max(strain * ramp(0.2, 0.8, 0.5 + 0.5 * (t * 7.0).sin()))
        .max(blinks(&[87.7], t));
    pose.beak = (0.75 * flash(87.36, 0.10, t)).max(0.6 * flash(88.72, 0.10, t));
    pose.fluff = 0.22 + 0.2 * tired;
    pose
}

/// How much of the way into its gap the pebble still has, in meters, and how it is turned.
fn left(t: f32) -> (f32, f32) {
    let far = track(
        &[
            (EDGE, 3.05),
            (89.58, 1.98),
            (89.64, 2.02),
            (89.72, 1.94),
            (89.90, 0.13),
            (89.965, 0.11),
            (CLICK, 0.0),
        ],
        t,
    );
    (far, 0.62 * (1.0 - glide(89.55, 89.74, t)))
}

/// The pebble in front of its gap.
fn fitting(t: f32) -> Placed {
    let stone = &MOON.stones[0];
    let (far, turn) = left(t);
    let out = wound();
    let float = wander(t * 1.6, 172) * (0.05 * ramp(1.95, 2.6, far));
    Placed {
        stone: 0,
        at: MOON_AT + stone.center + out * far + float,
        turned: Frame3::IDENTITY.turn(out, turn),
        ember: 0.6,
    }
}

/// The pebble on the thread.
fn hanging(t: f32, from: V3) -> Placed {
    let swing = v3((t * 3.4).sin(), 0.0, (t * 2.6 + 1.0).cos()) * 0.16;
    Placed {
        stone: 0,
        at: from - V3::UP * 1.95 + swing + wound() * 0.10,
        turned: Frame3::IDENTITY
            .turn(V3::UP, 0.5 * (t * 0.9).sin() + 0.8)
            .turn(right(), 1.25 + 0.06 * (t * 3.0).sin()),
        ember: 0.6,
    }
}

/// The point on the pebble in the direction `d` from its middle.
fn skin(placed: &Placed, d: V3) -> V3 {
    let stone = &MOON.stones[0];
    let local = placed.turned.into_local(d);
    let (mut sum, mut weight) = (0.0, 1e-9);
    for (ball, at) in BALLS[4].corners.iter().zip(&stone.at) {
        let apart = 1.0 - ball.dot(local);
        if apart < 0.01 {
            let w = (-apart / 0.0015).exp();
            sum += w * (*at - stone.center).length();
            weight += w;
        }
    }
    placed.at + d * (sum / weight)
}

/// The thread with the knot around the pebble.
fn tie(world: &mut World, placed: &Placed, pose: &Pose, t: f32) {
    const PARTS: usize = 64;
    const THICK: f32 = 0.010;
    // Two loops around the stone, tied together where they cross.
    let loops = [v3(1.0, 0.0, 0.0), v3(0.0, 0.0, 1.0)].map(|axis| {
        let around: Vec<V3> = (0..=PARTS)
            .map(|k| {
                let (sin, cos) = (k as f32 / PARTS as f32 * TAU).sin_cos();
                let d = axis * sin + V3::UP * cos;
                skin(placed, d) + d * (THICK * 1.8)
            })
            .collect();
        around
    });
    let knot = loops[0][0];
    world
        .batches
        .push(thread(knot, heart(pose), 0.0, 0.004, 9.0, AMBER, t));
    world.batches.push(Batch::new(2 * PARTS, move |i, out| {
        let around = &loops[i / PARTS];
        out.push(Stroke::link(i % PARTS, PARTS, |k| {
            let at = around[(k * PARTS as f32).round() as usize];
            (at, THICK, AMBER.map(|c| c * 5.0))
        }));
    }));
}

/// Everybody waits. One light rises from the water.
pub fn waiting(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(HUSH, CLOSE, t);
    let eye = v3(
        lerp(-64.0, -60.0, k),
        lerp(7.0, 8.0, k),
        lerp(70.0, 62.0, k),
    );
    let target = MOON_AT + v3(16.0, -36.0, 0.0);
    let camera = Camera::look_at(eye, target, 820.0, 0.0, now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.power = 0.62;
    crowd.lamps = 0.35;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    leak(&mut world, t);
    let pose = bird(t);
    let placed = hanging(t, pose.at);
    world.stones[*PEBBLE] = placed;
    tie(&mut world, &placed, &pose, t);
    enter(&mut world, pose);
    world.swell = 0.004;
    world.chop = 0.0025;
    world.finish.exposure = 2.0;
    world.render()
}

/// A bird of the ring that watches the first one pass.
fn watching(i: usize, t: f32) -> Pose {
    let id = i as u32 * 17 + 5;
    let (w, out) = (gap(), wound());
    // Along the way, on the far side of it.
    let along = lerp(24.0, 7.5, hash(id));
    let at = w + out * along
        - V3::UP * (along * 0.42 - 1.0 + 1.6 * spread(id ^ 1))
        - right() * lerp(2.1, 9.5, hash(id ^ 2).powf(0.8))
        + wander(t * 0.7 + hash(id) * 20.0, id % 71) * 0.12;
    let to = climb(t) - at;
    let turn = yaw_of(to);
    let rate = lerp(4.4, 5.6, hash(id ^ 3));
    let mut pose = Fly {
        at,
        velocity: (to.times(v3(1.0, 0.0, 1.0)).normalize() + right() * 0.5) + V3::UP * 0.45,
        beat: t * rate + hash(id ^ 4),
        rate,
        power: 0.72,
        fan: 0.6,
        plumage: plumage(i % SEVEN),
        glow: 0.95,
        ..Default::default()
    }
    .pose();
    pose.head = heading(turn, to.y.atan2(to.x.hypot(to.z)), 0.12 * spread(id ^ 5));
    pose.lid = blinks(&[87.2 + 2.0 * hash(id ^ 6)], t);
    pose
}

/// Next to it: how heavy one small piece can be.
pub fn carrying(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(CLOSE, EDGE, t);
    let pose = bird(t);
    let at = climb(t);
    let slow = climb(t - 0.10).lerp(at, 0.35);
    let eye = slow + right() * lerp(4.5, 4.0, k) + wound() * lerp(1.2, -0.9, k)
        - V3::UP * lerp(0.75, 0.35, k)
        + wander(t * 0.8, 173) * 0.06;
    let target = slow - V3::UP * 0.98 - wound() * lerp(0.15, 0.85, k);
    let camera = Camera::look_at(eye, target, 1080.0, -0.03, now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.power = 0.62;
    crowd.lamps = 0.25;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    leak(&mut world, t);
    // In the beam the light falls onto its face.
    let from = at - gap();
    let along = from.dot(wound());
    let off = (from - wound() * along).length();
    world.lamps.push(Lamp {
        halo: 0.0,
        ..lamp(
            at - wound() * 1.6 + V3::UP * 0.5,
            PALE,
            1.7 * ramp(5.0, 1.0, off),
            0.6,
        )
    });
    world.focus = (at - eye).length();
    world.aperture = 7.0;
    world.birds.extend((0..34).map(|i| watching(i, t)));
    let placed = hanging(t, pose.at);
    world.stones[*PEBBLE] = placed;
    tie(&mut world, &placed, &pose, t);
    enter(&mut world, pose);
    world.finish.exposure = 1.7;
    world.render()
}

/// How much of the light in the moon gets out through the last gap.
fn open(t: f32) -> f32 {
    let (far, _) = left(t);
    let covered = 1.0 - ramp(0.0, 1.9, far);
    ramp(81.6, 84.2, t) * (1.0 - covered) * (0.92 + 0.08 * (t * 7.0).sin() * (t * 2.3).cos())
}

/// As long as one piece is missing, the moon cannot hold its light.
pub fn leak(world: &mut World, t: f32) {
    let power = open(t);
    if power <= 0.0 {
        return;
    }
    let (w, out) = (gap(), wound());
    let up = out.cross(right());
    world.lamps.push(Lamp {
        halo: 0.55,
        ..lamp(w + out * 0.25, PALE, 5.5 * power, 0.55)
    });
    // The pebble throws its shadow into the beam.
    let (far, _) = left(t);
    let shade = if t > EDGE - 0.4 { far + 0.8 } else { 1e3 };
    let width = |s: f32| 0.50 + 0.085 * s;
    world.batches.push(Batch::new(110, move |i, strokes| {
        let along = |k: f32| 0.35 * (1.058f32.powf(k) - 1.0) / 0.058;
        let (a, b) = (along(i as f32), along(i as f32 + 1.0));
        let fade = (-a / 52.0).exp() * power;
        let r = width(a);
        let hidden = 1.0 - 0.72 * ramp(shade - 0.4, shade + 0.4, a);
        // Smoke that drifts through it.
        let puff = 0.75 + 0.55 * SMOKE.at((w + out * a) * (1.0 / 23.0) + v3(t * 0.05, 0.0, 0.0));
        strokes.push(Stroke::point(
            w + out * a,
            r * 1.25,
            PALE.map(|c| c * 0.085 * (b - a) / r * fade * hidden * puff),
        ));
    }));
    world.batches.push(Batch::new(420, move |i, strokes| {
        // Dust that shines while it is in the beam.
        let id = i as u32 * 3 + 77;
        let s = (hash(id) * 46.0 + t * lerp(0.3, 1.2, hash(id ^ 1))) % 46.0;
        let (sin, cos) = (hash(id ^ 2) * TAU + t * 0.3 * spread(id ^ 3)).sin_cos();
        let off = hash(id ^ 4).sqrt() * width(s);
        let at = w + out * s + (right() * cos + up * sin) * off;
        let glint = (t * lerp(1.0, 3.0, hash(id ^ 5)) + hash(id ^ 6) * TAU)
            .sin()
            .max(0.0);
        strokes.push(Stroke::point(
            at,
            0.008 + 0.0004 * s,
            PALE.map(|c| c * 3.4 * glint.powi(4) * power * (-s / 40.0).exp()),
        ));
    }));
    if t > EDGE - 0.4 {
        // What still finds its way between the pebble and the edge.
        world.batches.push(Batch::new(110, move |i, strokes| {
            let id = i as u32 * 11 + 5;
            let (sin, cos) = (i as f32 / 110.0 * TAU + 0.02 * (t * 9.0).sin()).sin_cos();
            let around = right() * cos + up * sin;
            let from = w + around * 0.62;
            let long = lerp(0.7, 4.2, hash(id).powi(2)) * (0.35 + 0.65 * power);
            let way = (around * lerp(0.55, 1.0, hash(id ^ 1)) + out * 0.9).normalize();
            let light = lerp(0.1, 0.7, hash(id ^ 2)) * power * (1.0 - 0.45 * power);
            strokes.push(Stroke {
                a: from,
                b: from + way * long,
                radius: [0.03, 0.22],
                color: [PALE.map(|c| c * light), [0.0; 3]],
                ends: [None; 2],
            });
        }));
    }
}

/// It pushes with its head, with its eyes shut.
fn pushing(t: f32) -> Pose {
    let out = wound();
    let placed = fitting(t);
    // The end of the pebble that looks at the bird.
    let end = MOON.stones[0]
        .at
        .iter()
        .take(642)
        .map(|p| (*p - MOON.stones[0].center).dot(out))
        .fold(0.0, f32::max);
    let hit = flash(CLICK, 0.10, t);
    let away = track(
        &[
            (CLICK, 0.0),
            (90.52, 0.05),
            (90.75, 0.45),
            (91.3, 1.7),
            (92.0, 3.6),
            (IGNITION, 5.0),
        ],
        t,
    );
    let at = placed.at + out * (end + 0.40 * SIZE + 0.05 * hit + away)
        - V3::UP * (0.10 * SIZE)
        - right() * (0.35 * away)
        + V3::UP * (0.30 * away)
        + wander(t * 3.0, 174) * (0.02 + 0.02 * away.min(1.0));
    let yaw = yaw_of(-out);
    let done = t - CLICK;
    let rest = ramp(0.05, 0.3, done);
    let push = 1.0 - rest;
    let mut pose = Fly {
        at,
        scale: SIZE,
        velocity: -out + V3::UP * lerp(0.05, 0.55, rest),
        beat: t * 7.0,
        rate: 7.0,
        power: lerp(1.1, 0.72, rest),
        fan: 0.6,
        glow: 1.05 + 0.3 * flash(CLICK, 0.2, t) + 0.35 * ramp(90.6, 91.0, t),
        ..Default::default()
    }
    .pose();
    // The forehead against the stone; then it opens one eye, and looks after the gold.
    pose.head = heading(
        yaw + jerk(
            &[
                (0.0, 0.0),
                (90.45, 0.12),
                (90.78, 0.95),
                (91.12, -0.95),
                (91.55, 0.25),
            ],
            0.11,
            t,
        ),
        jerk(
            &[
                (0.0, -0.42),
                (90.45, -0.12),
                (90.78, 0.12),
                (91.12, 0.20),
                (91.55, 0.35),
            ],
            0.13,
            t,
        ),
        jerk(&[(0.0, 0.0), (90.45, 0.20), (90.78, 0.0)], 0.12, t),
    );
    pose.neck = 1.0;
    pose.lid = jerk(&[(0.0, 0.95), (90.36, 0.45), (90.6, 0.0)], 0.10, t).max(blinks(&[90.98], t));
    pose.fluff = 0.25 * push + 0.30 * flash(CLICK, 0.12, t) + 0.1;
    pose
}

/// How far the gold has run.
fn reach(t: f32) -> f32 {
    track(
        &[
            (GOLD - 0.06, 0.0),
            (GOLD + 0.12, 2.6),
            (91.2, 15.0),
            (91.75, 55.0),
            (92.2, 125.0),
            (IGNITION, 215.0),
        ],
        t,
    )
}

/// It fits. Gold runs out of the smallest piece, and we have to step back to see it all.
pub fn click(now: Moment) -> Vec<u8> {
    let t = now.t;
    let (w, out) = (gap(), wound());
    let back = unit(GOLD - 0.10, IGNITION + 0.10, t);
    // Further away by the same factor every moment.
    let far = lerp(4.5, 5.0, unit(EDGE, GOLD, t)) * (172.0f32 / 5.0).powf(back.powf(1.45));
    let side = lerp(0.92, 0.10, glide(GOLD - 0.1, IGNITION - 0.3, t));
    let high = lerp(0.22, -0.16, glide(GOLD - 0.1, IGNITION - 0.2, t));
    let way = (out + right() * side + V3::UP * high).normalize();
    let hit = flash(CLICK, 0.07, t);
    let eye = w + way * far + direction(now.frame) * (0.012 * hit) + wander(t * 0.7, 175) * 0.03;
    let whole = w.lerp(MOON_AT, glide(91.0, IGNITION, t));
    let ahead = lerp(1.75, 0.95, glide(89.6, CLICK, t));
    let target = whole + out * (ahead * (1.0 - ramp(1.0, 6.0, far / 5.0)));
    let camera = Camera::look_at(eye, target, 1150.0, 0.04 * (1.0 - back), now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.power = 0.62;
    crowd.lamps = 0.35;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    world.stones[*PEBBLE] = fitting(t);
    leak(&mut world, t);
    let pose = pushing(t);
    world.focus = (pose.at - eye).length();
    world.aperture = lerp(5.0, 0.0, ramp(6.0, 20.0, far));
    // Dust from the edge, a little when it touches, more when it fits.
    for (start, count, speed) in [(89.58, 26, 0.35), (89.70, 26, 0.35), (CLICK, 150, 1.0)] {
        world.batches.push(ring_of_dust(start, count, speed, t));
    }
    world.gold.reach = reach(t);
    world.gold.light = 1.5 * ramp(GOLD - 0.04, GOLD + 0.03, t);
    let light = ramp(GOLD - 0.02, GOLD + 0.1, t) * 0.25 + ramp(GOLD, IGNITION, t);
    world.lamps.push(lamp(
        w + out * lerp(0.35, 9.0, ramp(GOLD, IGNITION, t)),
        [1.0, 0.56, 0.17],
        2.2 * light + 90.0 * ramp(91.2, IGNITION, t).powi(2) + 0.5 * hit,
        lerp(0.4, 14.0, ramp(GOLD, IGNITION, t)),
    ));
    world.batches.push(
        Burst {
            at: w + out * 0.05,
            start: GOLD,
            spread: 0.5,
            count: 240,
            seed: 640,
            speed: out * 1.6,
            wild: v3(2.2, 2.2, 2.2),
            gravity: 1.2,
            drag: 1.4,
            life: 1.2,
            radius: 0.006,
            color: [16.0, 9.0, 2.7],
            ..Default::default()
        }
        .at(t, 0.016),
    );
    enter(&mut world, pose);
    world.finish.exposure = 1.7;
    world.render()
}

/// Dust around the edge of the gap.
fn ring_of_dust<'a>(start: f32, count: usize, speed: f32, t: f32) -> Batch<'a> {
    let (w, out, side) = (gap(), wound(), right());
    let up = out.cross(side);
    let age = t - start;
    let alive = (0.0..1.6).contains(&age);
    Batch::new(if alive { count } else { 0 }, move |i, strokes| {
        let id = i as u32 * 5 + (start * 100.0) as u32;
        let (s, c) = (hash(id) * TAU).sin_cos();
        let around = side * c + up * s;
        let slow = (1.0 - (-3.4 * age).exp()) / 3.4;
        let v = (around * lerp(0.4, 3.2, hash(id ^ 1)) + out * lerp(0.4, 2.6, hash(id ^ 2)))
            * speed
            + V3::UP * (0.1 * bell(id ^ 3));
        let at = w + around * lerp(0.70, 0.95, hash(id ^ 4)) + v * slow;
        let life = lerp(0.5, 1.6, hash(id ^ 5));
        let fade = 1.0 - settle(0.0, life, age);
        strokes.push(Stroke::point(
            at,
            0.05 + 0.30 * slow * hash(id ^ 6),
            [0.10, 0.075, 0.05].map(|c| c * fade * 0.8),
        ));
        if i % 3 == 0 {
            strokes.push(Stroke::point(
                w + around * 0.8 + v * slow * 1.7,
                0.008,
                [0.9, 0.8, 0.65].map(|c| c * fade),
            ));
        }
    })
}
