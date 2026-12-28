//! 117,649 birds, and one small piece for each of them.

use std::f32::consts::TAU;

use super::{
    alone::{enter, master},
    many::{tree, tree_camera},
    prompt::AMBER,
    stubborn::{PLACE, embers, thread},
};
use crate::{
    bird::{Pose, heart},
    cast::Fly,
    clock::{ALL_RISE, BURST, LIFT, STREAM, TAUT},
    crowd::{Crowd, foam, pouring, spray},
    light::{
        camera::{Camera, travel},
        scene::{Batch, lamp},
        stone::corner,
        stroke::Stroke,
        water::Ring,
    },
    math::{V3, bell, flash, glide, hash, lerp, ramp, settle, spread, unit, v3, wander},
    stage::{MOON_AT, Moment, ROOT},
    swarm::{SEVEN, branch, count, light, place, plumage},
};

/// The cuts.
pub const VISION: f32 = 57.1;
pub const TOGETHER: f32 = 62.8;
pub const AWAY: f32 = 67.3;

// ---- the leaves take off ---------------------------------------------------------------

pub fn burst(now: Moment) -> Vec<u8> {
    let t = now.t;
    let still = tree_camera(now);
    let turns = |t: f32| glide(BURST + 0.05, VISION + 0.3, t);
    let look = turns(t);
    let from = still.eye + still.forward * 200.0;
    let target = from.lerp(MOON_AT + v3(14.0, -16.0, 0.0), look);
    let path = |t: f32| still.eye + v3(-6.0, 1.0, -9.0) * turns(t);
    let eye = path(t);
    let camera = Camera::look_at(eye, target, lerp(1250.0, 1180.0, look), 0.0, now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.pan = travel(t, path);
    world.stones.clone_from(&crowd.now.placed);
    let flash = flash(BURST, 0.16, t);
    tree(
        &mut world,
        t,
        (1.0 - ramp(0.0, 0.75, t - BURST)) * (1.0 + 2.0 * flash),
    );
    crowd.enter(&mut world);
    // What is left of the threads rains down.
    let age = t - BURST;
    world.batches.push(Batch::new(14_000, move |i, out| {
        let id = i as u32 * 3 + 1;
        let level = 1 + i % 5;
        let j = (hash(id) * count(level) as f32) as usize;
        let late = 0.5 * hash(id ^ 1);
        let life = 1.0 + 1.6 * hash(id ^ 2);
        let age = age - late;
        if age <= 0.0 || age > life {
            return;
        }
        let from = place(branch(level, j, hash(id ^ 3)), BURST);
        let fall = |age: f32| {
            let slow = (1.0 - (-1.3 * age).exp()) / 1.3;
            from + v3(bell(id ^ 4), 0.6 * bell(id ^ 5) + 0.6, bell(id ^ 6)) * (2.2 * slow)
                - V3::UP * (5.5 * (age - slow) / 1.3)
        };
        let now = fall(age);
        if now.y < 0.0 {
            return;
        }
        let glow = (1.0 - age / life) * (0.4 + 1.2 * hash(id ^ (t * 20.0) as u32));
        out.push(Stroke::line(
            fall((age - 0.03).max(0.0)),
            now,
            0.055,
            light(level, j).map(|c| c * 1.8 * glow),
        ));
    }));
    world.rings.push(Ring {
        at: ROOT,
        start: BURST,
        height: 0.10,
        speed: 46.0,
        length: 9.0,
        life: 0.7,
        light: [0.5, 0.45, 0.4],
    });
    world.finish.exposure = 1.45 * (1.0 + 0.9 * flash);
    world.finish.white = 0.012 * flash;
    world.render()
}

// ---- the plan ----------------------------------------------------------------------------

/// The swarm shows the whole moon, and every piece that is missing in its own color.
pub fn vision(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(VISION, STREAM, t);
    let turn = lerp(0.98, 0.80, k);
    let far = lerp(186.0, 158.0, glide(0.0, 1.0, k * 0.9 + 0.05));
    let eye = MOON_AT + v3(turn.cos() * far, -46.0, turn.sin() * far) + wander(t * 0.4, 81) * 0.6;
    let camera = Camera::look_at(eye, MOON_AT + v3(-6.0, -5.0, 0.0), 1250.0, 0.0, now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.power = 0.62;
    crowd.lamps = 0.30;
    // One piece after the other lights up: every one has its team.
    for (i, glow) in crowd.teams.iter_mut().enumerate() {
        let start = lerp(57.9, 59.6, hash(i as u32 ^ 0x77));
        *glow = 0.75 + 2.4 * flash(start, 0.28, t);
    }
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    world.finish.exposure = 1.35;
    world.render()
}

// ---- inside the stream -------------------------------------------------------------------

/// The way of the first bird in the middle of the others.
fn along(t: f32) -> V3 {
    let v = v3(-13.0, -6.5, 1.5);
    v3(-13.0, 62.0, -24.0)
        + v * (t - STREAM)
        + v3(0.0, 0.5 * (t * 2.1).sin(), 0.4 * (t * 1.6).cos())
}

/// One of the birds that fly along, around the first one.
fn companion(k: usize, t: f32) -> Pose {
    let id = k as u32 * 13 + 7;
    // Room for the first bird and for the view of it.
    let mut off = v3(bell(id) * 7.5, bell(id ^ 1) * 2.7, bell(id ^ 2) * 5.0);
    let room = (off.x * off.x + off.y * off.y * 2.0 + off.z * off.z).sqrt();
    if room < 1.6 {
        off = off * (1.6 / room.max(0.1));
    }
    off += wander(t * 0.55 + hash(id) * 30.0, id % 61).times(v3(0.9, 0.5, 0.7));
    let v = v3(-13.0, -6.5, 1.5) + wander(t * 0.7, id % 53) * 2.0;
    let rate = lerp(3.6, 4.8, hash(id ^ 3));
    Fly {
        at: along(t) + off,
        velocity: v,
        roll: 0.5 * wander(t * 0.8, id % 47).x,
        beat: t * rate + hash(id ^ 4),
        rate,
        power: 0.95,
        look: [0.3 * spread(id ^ 5), 0.05],
        fan: 0.15,
        plumage: plumage(k % SEVEN),
        glow: 1.0,
        ..Default::default()
    }
    .pose()
}

pub fn stream(now: Moment) -> Vec<u8> {
    let t = now.t;
    let at = along(t);
    let k = unit(STREAM, TOGETHER, t);
    // From in front of it to its side.
    let turn = lerp(2.62, 3.65, glide(0.0, 1.0, k));
    let far = lerp(2.5, 2.1, k);
    let eye =
        at + v3(turn.cos() * far, 0.42 + 0.30 * k, -turn.sin() * far) + wander(t * 1.3, 82) * 0.05;
    let camera = Camera::look_at(
        eye,
        at + v3(-0.15, 0.10, 0.0),
        1150.0,
        0.08 - 0.16 * k,
        now.size,
    );
    let mut world = now.world(camera);
    // The time of the others runs slower, so that one can see them.
    let mut crowd = Crowd::new(60.95 + 0.42 * (t - STREAM), 0.42);
    crowd.pan = travel(t, along);
    crowd.power = 0.5;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    world.focus = (at - eye).length();
    world.aperture = 6.5;
    world.birds.extend((0..230).map(|k| companion(k, t)));
    world.batches.push(embers(along, STREAM - 1.0, t, 0.0022));
    let pose = Fly {
        at,
        velocity: v3(-13.0, -4.5, 1.5),
        roll: 0.18 * (t * 1.7).sin(),
        beat: t * 4.2,
        rate: 4.2,
        look: [0.35 * (t * 1.9).sin(), 0.12],
        glow: 1.25,
        ..Default::default()
    }
    .pose();
    enter(&mut world, pose);
    world.finish.exposure = 1.7;
    world.render()
}

// ---- together ------------------------------------------------------------------------------

/// How many of the others are close.
const HELPERS: usize = 46;

/// The same stone and the same place as before, but not alone.
fn helper(k: usize, t: f32) -> (Pose, f32) {
    let id = k as u32 * 19 + 23;
    // A loose wall of birds behind the first one, wider with the distance.
    let deep = 0.35 + 7.5 * ((k as f32 + 0.5) / HELPERS as f32).powf(1.25);
    let across = (k as f32 * 0.618_034).fract() * 2.0 - 1.0;
    let mut side = across * (2.5 + 0.62 * deep);
    let mut high = 0.10 + 0.13 * deep + bell(id ^ 1) * (0.42 + 0.14 * deep);
    // Nobody hides the first one.
    let room = (side / 0.95).hypot(high / 0.80) / (1.0 + 0.14 * deep);
    if room < 1.0 {
        side /= room.max(0.1);
        high /= room.max(0.1);
    }
    let off = v3(0.76, 0.0, -0.62) * side + V3::UP * high - v3(0.62, 0.0, 0.76) * deep;
    let seat = PLACE + off;
    let there = TOGETHER + 0.12 + 0.75 * hash(id ^ 3);
    let come = settle(there - 0.55, there, t);
    let from = seat + v3(-5.0 + 3.0 * spread(id ^ 4), 6.0, -6.0);
    let shake = wander(t * 5.0 + hash(id) * 9.0, id % 41) * 0.035;
    let at = from.lerp(seat, come) + shake;
    let ahead = v3(0.62, 0.30, 0.76);
    let rate = lerp(6.4, 8.0, hash(id ^ 5));
    let pose = Fly {
        at,
        velocity: ahead.lerp((seat - from).normalize(), 1.0 - come),
        roll: 0.2 * (t * 3.0 + hash(id) * TAU).sin(),
        pitch: 0.18 * come,
        beat: t * rate + hash(id ^ 6),
        rate,
        power: 1.05,
        fan: 0.6 * come,
        look: [0.15 * spread(id ^ 7), -0.35 * come],
        plumage: plumage(k % SEVEN),
        glow: 1.0 + 0.6 * flash(TAUT, 0.2, t),
        ..Default::default()
    }
    .pose();
    (pose, there)
}

pub fn together(now: Moment) -> Vec<u8> {
    let t = now.t;
    let crowd = Crowd::new(t, 1.0);
    let stones = crowd.now.placed.clone();
    let knot = corner(&stones[0], v3(0.62, 0.55, 0.56)).0;
    let back = glide(TOGETHER, LIFT, t);
    let eye = v3(-38.6, 4.0, 9.0)
        + v3(1.9, 0.35, 2.3) * back
        + wander(t * 0.8, 51) * 0.05
        + wander(t * 14.0, 52) * (0.02 * flash(TAUT, 0.3, t));
    let target = PLACE + v3(-0.35, 0.25, -0.4) + v3(-1.8, 1.2, -2.0) * back;
    let camera = Camera::look_at(eye, target, 1450.0, 0.03, now.size);
    let mut world = now.world(camera);
    world.stones = stones;
    crowd.enter(&mut world);
    world.focus = (PLACE - eye).length();
    world.aperture = 4.4;
    // So many threads wake it up.
    world.stones[0].ember = lerp(0.25, 1.5, ramp(TOGETHER, TAUT + 0.4, t));
    let tight = ramp(TAUT - 0.2, TAUT, t);
    let pull = v3(0.62, 0.16, 0.76).normalize() * (0.25 * settle(TAUT, TAUT + 0.3, t));
    for k in 0..HELPERS {
        let (mut pose, there) = helper(k, t);
        pose.at += pull;
        if t > there - 0.05 {
            let c = pose.plumage.breast;
            let d = v3(
                0.62 + 0.16 * spread(k as u32),
                0.55 + 0.16 * spread(k as u32 ^ 9),
                0.56 + 0.16 * spread(k as u32 ^ 4),
            );
            let end = corner(&world.stones[0], d.normalize()).0;
            let slack = 3.0 * (1.0 - tight.max(ramp(there, there + 0.35, t) * 0.6));
            let power = 5.0 + 22.0 * flash(TAUT, 0.12, t);
            world
                .batches
                .push(thread(end, heart(&pose), slack, 0.03, power, c, t));
        }
        world
            .lamps
            .push(lamp(heart(&pose), pose.plumage.breast, 0.10, 0.2));
        world.birds.push(pose);
    }
    let at = PLACE + wander(t * 1.7, 41) * 0.14 + wander(t * 6.0, 42) * 0.03 + pull;
    let pose = Fly {
        at,
        velocity: v3(0.62, 0.30, 0.76),
        roll: 0.14 * (t * 3.1).sin(),
        pitch: 0.20,
        beat: t * 7.3,
        rate: 7.3,
        power: 1.05,
        fan: 0.75,
        // It cannot believe it: to the left, to the right, and on.
        look: [
            crate::cast::jerk(
                &[(0.0, 0.0), (63.05, 0.9), (63.4, -0.9), (TAUT, 0.0)],
                0.12,
                t,
            ),
            -0.15,
        ],
        glow: 1.2 + 0.5 * flash(TAUT, 0.2, t),
        ..Default::default()
    }
    .pose();
    world.batches.push(thread(
        knot,
        heart(&pose),
        1.5 * (1.0 - tight),
        0.03,
        10.0 + 22.0 * flash(TAUT, 0.12, t),
        AMBER,
        t,
    ));
    enter(&mut world, pose);
    world.finish.exposure = 1.7 * (1.0 + 0.7 * flash(TAUT, 0.12, t));
    world.render()
}

// ---- the stone comes out of the water ------------------------------------------------------

fn shores(world: &mut crate::light::scene::World, t: f32) {
    let at = v3(-74.0, 0.0, -42.0);
    for k in 0..7 {
        let start = LIFT + 0.10 + 0.42 * k as f32;
        world.rings.push(Ring {
            at: at + v3(bell(k), 0.0, bell(k ^ 5)) * 5.0,
            start,
            height: 0.26,
            speed: 8.5,
            length: 4.2,
            life: 1.5,
            light: [0.0; 3],
        });
    }
    let stone = world.stones[0];
    world.batches.push(pouring(0, 42_000.0, t));
    world.batches.push(foam(&stone, t));
    world.batches.push(spray(at, 21.0, LIFT, 71.0, t));
}

/// Right at its shore, very small.
pub fn heave(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(LIFT, AWAY, t);
    let quake = ramp(LIFT, LIFT + 0.15, t) * (1.0 - 0.7 * k);
    let eye = v3(-41.0, 1.5, -6.0) + v3(1.2, 0.25, 1.4) * k + wander(t * 9.0, 91) * (0.07 * quake);
    let target = v3(-70.0, lerp(11.5, 24.0, glide(0.1, 1.0, k)), -37.0);
    let camera = Camera::look_at(eye, target, 860.0, 0.0, now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.power = 0.55;
    crowd.thread = 0.045;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    shores(&mut world, t);
    world.finish.exposure = 1.6;
    world.render()
}

/// From where it looked hopeless before.
pub fn aloft(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(AWAY, ALL_RISE, t);
    let eye = v3(-2.0, 2.4, 60.0) + v3(-2.0, 0.2, -1.6) * k;
    let target = v3(-54.0, lerp(30.0, 38.0, k), -16.0);
    let camera = Camera::look_at(eye, target, 1000.0, 0.0, now.size);
    let mut world = now.world(camera);
    let crowd = Crowd::new(t, 1.0);
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    shores(&mut world, t);
    world.finish.exposure = 1.45;
    world.render()
}

pub fn wide(now: Moment) -> Vec<u8> {
    let t = now.t;
    let camera = master(now.size);
    let mut world = now.world(camera);
    let crowd = Crowd::new(t, 1.0);
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    world.finish.exposure = 1.35;
    world.render()
}
