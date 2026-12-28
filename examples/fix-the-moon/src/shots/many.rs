//! One bird calls seven, and each of them calls seven more. The threads between them grow
//! into a tree of light.

use std::f32::consts::{PI, TAU};

use super::{alone::enter, prompt::AMBER, stubborn::sulking};
use crate::{
    bird::Pose,
    cast::{Fly, Stand, between, blinks, jerk},
    clock::{BEAT, BURST, CALL, COMPLETE, LEVELS, answer},
    light::{
        camera::Camera,
        scene::{Batch, Lamp, World, lamp},
        stroke::Stroke,
        water::Ring,
    },
    math::{V3, flash, glide, hash, hermite3, lerp, ramp, settle, unit, v3, wander},
    sparks::Burst,
    stage::{Moment, ROOT, broken},
    swarm::{
        self, FAMILIES, SEVEN, TOP, TREE, born, branch, called, count, family, glyph, grown, leaf,
        light, place, plumage, size,
    },
};

/// The cut away from the seven.
pub const RISE: f32 = swarm::RISE;

// ---- the call ------------------------------------------------------------------------

/// Where the bird that answers note `i` lands.
fn seat(i: usize) -> V3 {
    // To the left, to the right, and behind. The seat between the first bird and the camera
    // is the last one: its light flies towards us, and the picture cuts.
    let order = [0.0f32, -3.0, -1.0, 3.0, -2.0, 2.0, 1.0];
    let turn = 0.51 + order[i] * TAU / 7.0 + PI;
    ROOT + v3(turn.cos(), 0.0, -turn.sin()) * (1.02 + 0.10 * hash(i as u32 ^ 0x77))
}

/// The flight of a new light from the breast of the first bird to its seat, as a share.
fn arrival(i: usize, t: f32) -> f32 {
    unit(answer(i) + 0.02, answer(i) + 0.55, t)
}

fn arc(i: usize, k: f32) -> V3 {
    let from = ROOT + v3(0.0, 0.22, 0.0);
    let to = seat(i) + V3::UP * 0.17;
    let p = hermite3(
        from,
        (to - from) * 0.6 + V3::UP * 2.6,
        to,
        (to - from) * 0.5 - V3::UP * 1.7,
        k,
    );
    p.max_y(0.05)
}

/// The first bird while it sings.
fn singer(t: f32) -> Stand {
    let mut stand = sulking(t);
    if t < CALL {
        return stand;
    }
    let yaw = stand.yaw;
    let mut sing: f32 = 0.0;
    for i in 0..SEVEN {
        sing = sing.max(flash(answer(i), 0.10, t));
    }
    let done = answer(6) + 0.45;
    stand.beak = sing;
    // It looks at each of the seven when it calls them.
    let mut look = vec![(0.0, yaw - 0.30)];
    look.extend((0..SEVEN).map(|i| {
        let d = seat(i) - ROOT;
        let turn = (-d.z).atan2(d.x) - yaw;
        let turn = (turn + PI).rem_euclid(TAU) - PI;
        (answer(i) - 0.10, yaw + turn.clamp(-1.7, 1.7) * 0.8)
    }));
    look.push((done, yaw - 0.45));
    stand.look = jerk(&look, 0.12, t);
    stand.nod = lerp(0.22, 0.52, sing) + 0.25 * ramp(done, done + 0.15, t);
    stand.tilt = 0.0;
    stand.fluff = 0.35 + 0.3 * sing;
    stand.lid = 0.5 * sing.powi(2);
    stand.glow = 1.0 + 0.9 * sing;
    stand.pitch = 0.70 + 0.10 * sing;
    stand
}

/// How far bird `i` of the first seven has come out of its light.
fn unfolded(i: usize, t: f32) -> f32 {
    let came = answer(i) + 0.55;
    unit(came - 0.08, came + 0.42, t)
}

/// The seven while they sit around the first bird.
fn answering(i: usize, t: f32) -> Pose {
    let came = answer(i) + 0.55;
    let d = ROOT - seat(i);
    let yaw = (-d.z).atan2(d.x) + 0.25 * ((i * 5 % 7) as f32 - 3.0) / 3.0;
    let id = i as f32;
    let mut pose = Stand {
        feet: seat(i),
        yaw,
        look: jerk(
            &[
                (0.0, yaw),
                (came + 0.45, yaw + 0.6 - 0.2 * id),
                (came + 0.95, yaw),
                (39.0 + 0.04 * id, yaw + 0.1),
            ],
            0.12,
            t,
        ),
        nod: jerk(
            &[(0.0, -0.3), (came + 0.35, 0.16), (39.0 + 0.04 * id, 0.62)],
            0.13,
            t,
        ),
        tilt: jerk(
            &[
                (0.0, 0.0),
                (came + 0.6, 0.25 - 0.08 * id),
                (came + 1.1, 0.0),
            ],
            0.12,
            t,
        ),
        fluff: jerk(&[(0.0, 0.9), (came + 0.6, 0.35)], 0.25, t),
        lid: (1.0 - ramp(came + 0.18, came + 0.32, t)).max(blinks(&[came + 0.9], t)),
        crouch: 1.0 - settle(came + 0.2, came + 0.45, t),
        glow: 1.0 + 1.5 * flash(came, 0.15, t),
        plumage: plumage(i),
        seed: i as u32 * 3 + 1,
        ..Default::default()
    }
    .pose(t);
    pose.grown = unfolded(i, t);
    pose.legs = ramp(0.8, 1.0, pose.grown);
    pose
}

/// The rings of the call on the water: one for every note, one for every bird that lands.
fn echoes(world: &mut World, t: f32) {
    for (i, c) in FAMILIES.into_iter().enumerate() {
        let (start, landed) = (answer(i), answer(i) + 0.55);
        if t >= start {
            world.rings.push(Ring {
                speed: 2.2,
                length: 0.42,
                light: AMBER.map(|c| c * 0.55),
                ..Ring::touch(ROOT, start, 0.09)
            });
        }
        if t >= landed {
            world.rings.push(Ring {
                speed: 1.5,
                length: 0.30,
                light: c.map(|v| v * 0.8),
                ..Ring::touch(seat(i), landed, 0.12)
            });
        }
    }
}

pub fn calling(now: Moment) -> Vec<u8> {
    let t = now.t;
    let middle = ROOT + v3(0.0, 0.20, 0.0);
    let back = glide(CALL + 0.1, RISE + 0.6, t);
    let turn = lerp(0.846, 1.75, back);
    let far = lerp(1.736, 3.55, back);
    let eye = middle
        + v3(turn.cos() * far, 0.06 + 1.15 * back, turn.sin() * far)
        + wander(t * 0.4, 61) * 0.012;
    let target = middle + v3(-0.10, lerp(0.10, 0.02, back), -0.1) * (1.0 - 0.7 * back);
    let camera = Camera::look_at(eye, target, lerp(1500.0, 1400.0, back), 0.0, now.size);
    let mut world = now.world(camera);
    world.stones = broken(t);
    let pose = singer(t).pose(t);
    world.focus = (pose.at - eye).length() - 0.05;
    world.aperture = lerp(5.0, 3.0, back);
    echoes(&mut world, t);
    for (i, c) in FAMILIES.into_iter().enumerate() {
        let start = answer(i);
        if t < start {
            continue;
        }
        let k = arrival(i, t);
        // The light crosses over, and leaves a thread that stays.
        let glow = 0.16 + 1.0 * flash(start + 0.55, 0.22, t);
        world.batches.push(Batch::new(30, move |n, out| {
            out.push(Stroke::link(n, 30, |s| {
                let tone = std::array::from_fn(|n| lerp(AMBER[n], c[n], s * k) * 11.0 * glow);
                (arc(i, s * k), 0.0035, tone)
            }));
            if n == 0 && k < 1.0 {
                out.push(Stroke::point(arc(i, k), 0.022, c.map(|v| v * 60.0)));
                out.push(Stroke::point(arc(i, k), 0.07, c.map(|v| v * 6.0)));
            }
        }));
        if k < 1.0 {
            world.lamps.push(lamp(arc(i, k), c, 0.30, 0.1));
        } else {
            let landed = start + 0.55;
            world.batches.push(
                Burst {
                    at: seat(i) + V3::UP * 0.15,
                    start: landed,
                    spread: 0.1,
                    count: 40,
                    seed: 210 + i as u32,
                    speed: v3(0.0, 0.5, 0.0),
                    wild: v3(0.45, 0.4, 0.45),
                    gravity: 0.6,
                    drag: 1.4,
                    life: 0.9,
                    radius: 0.0018,
                    color: c.map(|v| v * 14.0),
                    ..Default::default()
                }
                .at(t, 0.016),
            );
            enter(&mut world, answering(i, t));
        }
    }
    enter(&mut world, pose);
    world.render()
}

// ---- the tree ------------------------------------------------------------------------

/// When the last bird is there, one wave of light runs from the root to the highest twig.
/// Then the tree holds its breath.
fn wave(at: V3, t: f32) -> f32 {
    let age = t - COMPLETE;
    if age <= 0.0 {
        return 1.0;
    }
    let far = (at - ROOT).length() / (70.0 * size(t));
    let front = (far - age * 0.95) / if far > age * 0.95 { 0.05 } else { 0.22 };
    let breath = 1.0 - 0.55 * ramp(BURST - 0.75, BURST - 0.05, t) * ramp(BURST + 0.05, BURST, t);
    (1.0 + 2.6 * (-front * front).exp()) * breath
}

/// When bird `i` of the first seven leaves its seat. The picture cuts while they start.
fn lift(i: usize) -> f32 {
    RISE - 0.12 + 0.035 * i as f32
}

/// The way of bird `i` of the first seven from its seat to its place in the tree, as a share.
fn risen(i: usize, t: f32) -> f32 {
    ramp(lift(i), lift(i) + 0.90, t)
}

/// The point at `s` of the thread between the first bird and one of its seven. They go
/// around it while they rise, and their threads become the trunk.
fn bough(i: usize, s: f32, t: f32) -> V3 {
    let there = place(branch(1, i, s), t);
    let k = risen(i, t);
    if k >= 1.0 {
        return there;
    }
    let heading = |v: V3| (-v.z).atan2(v.x);
    let turn = heading(TREE[1][i].at) - heading(seat(i) - ROOT);
    let turn = (turn + PI).rem_euclid(TAU) - PI;
    let from = ROOT + (arc(i, s) - ROOT).turn(V3::UP, turn * k);
    from.lerp(there, k)
}

/// The point at `s` of the thread to node `j` of a level, at the time `t`.
fn thread(level: usize, j: usize, s: f32, t: f32) -> V3 {
    match level {
        1 => bough(j, s, t),
        // The first of them are called while the seven are still on their way.
        2 => {
            let i = j / SEVEN;
            place(branch(level, j, s), t) + bough(i, 1.0, t) - place(TREE[1][i].at, t)
        }
        _ => place(branch(level, j, s), t),
    }
}

/// How far bird `j` of a level is away from its parent, as a share.
fn away(level: usize, j: usize, t: f32) -> f32 {
    if level == 1 { 1.0 } else { grown(level, j, t) }
}

/// The threads of one level, `parts` pieces each.
fn threads<'a>(level: usize, parts: usize, t: f32, power: f32, radius: f32) -> Batch<'a> {
    let on = t > born(level);
    Batch::new(if on { count(level) } else { 0 }, move |j, out| {
        let k = away(level, j, t);
        if k <= 0.0 {
            return;
        }
        let tone = light(level, j);
        let below = if level == 1 {
            AMBER
        } else {
            light(level - 1, j / SEVEN)
        };
        // A pulse of light climbs the tree with every new level.
        let beat = (t / BEAT).fract();
        let point = |n: usize| {
            let s = n as f32 / parts as f32;
            let at = thread(level, j, s * k, t);
            let rise = (at.y - ROOT.y) / (62.0 * size(t)).max(0.5);
            let pulse = 1.0 + 1.4 * (-((rise - beat * 1.25) / 0.09).powi(2)).exp();
            let power = power * pulse * wave(at, t);
            (
                at,
                std::array::from_fn(|i| lerp(below[i], tone[i], s) * power),
            )
        };
        let mut before = None;
        let (mut a, mut b) = (point(0), point(1));
        for n in 1..=parts {
            let after = (n < parts).then(|| point(n + 1));
            out.push(Stroke {
                a: a.0,
                b: b.0,
                radius: [radius; 2],
                color: [a.1, b.1],
                ends: [
                    before.map(|p| b.0 - p),
                    after.map(|p: (V3, [f32; 3])| p.0 - a.0),
                ],
            });
            before = Some(a.0);
            (a, b) = (b, after.unwrap_or(b));
        }
    })
}

/// All threads. Every level is as bright as the one before it, however many there are.
pub fn tree(world: &mut World, t: f32, fade: f32) {
    let far = (world.camera.eye - ROOT).length();
    // The threads stay visible from far away, and stay thin from close by.
    let wide = (0.0011 * far).max(0.0035);
    for (level, parts, power, radius) in [
        (1, 26, 3.0, 1.5),
        (2, 12, 1.0, 1.0),
        (3, 8, 0.42, 0.72),
        (4, 4, 0.17, 0.55),
        (5, 2, 0.050, 0.45),
        (6, 1, 0.014, 0.40),
    ] {
        let start = born(level);
        if t > start {
            // The newest threads are the brightest.
            let new = 1.0 + 2.2 * flash(start + 0.8, 1.4, t.max(start + 0.8));
            // The threads of the seven are thin until they carry something.
            let load = if level == 1 {
                lerp(0.2, 1.0, ramp(RISE, 40.2, t))
            } else {
                1.0
            };
            let power = power * new * load * fade;
            world
                .batches
                .push(threads(level, parts, t, power, radius * wide));
        }
    }
}

/// The bird on node `j` of a level.
fn perched(level: usize, j: usize, t: f32) -> Pose {
    let on = |t: f32| thread(level, j, away(level, j, t), t);
    let at = on(t);
    let k = if level == 1 {
        risen(j, t)
    } else {
        grown(level, j, t)
    };
    let id = (j * 13 + level) as u32;
    let base = Fly {
        at,
        scale: lerp(0.5, 0.34, ramp(RISE, 42.0, t)),
        plumage: plumage(family(level, j)),
        glow: 0.62,
        ..Default::default()
    };
    let v = on(t + 0.02) - on(t - 0.02);
    let mut flying = Fly {
        velocity: v + V3::UP * 0.02,
        beat: t * 7.0 + hash(id),
        rate: 7.0,
        ..base
    }
    .pose();
    // They leave as sparks and open their feathers on the way.
    flying.grown = if level == 1 {
        unfolded(j, t)
    } else {
        unit(0.10, 0.85, k)
    };
    if k < 0.8 {
        return flying;
    }
    // They hover and look out.
    let yaw = hash(id ^ 5) * TAU + 0.4 * (t * 0.6 + hash(id) * 9.0).sin();
    let rate = 4.2 + hash(id ^ 6);
    let mut pose = Fly {
        at: at + V3::UP * 0.08,
        velocity: v3(yaw.cos(), 0.45, -yaw.sin()),
        beat: t * rate + hash(id),
        rate,
        power: 0.75,
        fan: 0.6,
        look: [0.0, -0.3],
        ..base
    }
    .pose();
    // One call for each of its own seven.
    if level < TOP {
        let call = (0..SEVEN)
            .map(|i| flash(called(level + 1, j * SEVEN + i), 0.07, t))
            .fold(0.0, f32::max);
        pose.beak = 0.9 * call;
        pose.glow += 0.5 * call;
    }
    between(&flying, &pose, ramp(0.8, 1.0, k))
}

/// The birds of a level while they are still sparks, on their way out of their parents.
fn newborn<'a>(level: usize, t: f32) -> Batch<'a> {
    Batch::new(count(level), move |j, out| {
        let k = grown(level, j, t);
        let power = ramp(0.0, 0.10, k) * (1.0 - ramp(0.40, 0.90, k));
        if power <= 0.0 {
            return;
        }
        let on = |t: f32| thread(level, j, grown(level, j, t), t);
        let c = light(level, j).map(|v| v * power);
        let at = on(t);
        out.push(Stroke::line(on(t - 0.03), at, 0.014, c.map(|v| v * 14.0)));
        out.push(Stroke::point(at, 0.026, c.map(|v| v * 46.0)));
        out.push(Stroke::point(at, 0.095, c.map(|v| v * 4.0)));
    })
}

/// Lights at the ends of the branches: for the water, the stones and the clouds.
fn crown(world: &mut World, t: f32, fade: f32) {
    let s = size(t);
    // Every level brings its light in the time that its birds need to their places.
    let level: f32 = (2..=TOP)
        .map(|l| glide(born(l) + 0.2, born(l) + 1.9, t))
        .sum();
    let many = (SEVEN as f32).powf(1.0 + level);
    // Seven big lamps stand for all the lights of a family.
    let power = 1.6 * many.powf(0.55) * fade;
    for (i, node) in TREE[1].iter().enumerate() {
        let c = FAMILIES[i];
        let at = ROOT + (node.at * 1.35 + V3::UP * 4.0) * s;
        let at = bough(i, 1.0, t).lerp(at, risen(i, t));
        let c: [f32; 3] = std::array::from_fn(|k| lerp(c[k], [1.0, 0.72, 0.45][k], 0.35));
        world.lamps.push(Lamp {
            // The more lights there are, the clearer is the air that they need.
            halo: lerp(0.05, 0.021, ramp(3.4, 5.0, level)),
            ..lamp(at, c, power * lerp(1.0, wave(at, t), 0.4), 1.0 + 11.0 * s)
        });
    }
}

/// The tree with everything that lives in it. Birds have feathers if their size is at least
/// `fine` pixels, the others are lights with wings.
fn grow(world: &mut World, t: f32, fine: f32) {
    let eye = world.camera.eye;
    let focal = world.camera.focal;
    world.stones = broken(t);
    tree(world, t, 1.0);
    crown(world, t, 1.0);
    for level in 1..=TOP {
        if t <= born(level) {
            break;
        }
        let far = (eye - ROOT).length();
        if count(level) <= 343 && 0.5 * focal / far > fine {
            world
                .birds
                .extend((0..count(level)).map(|j| perched(level, j, t)));
            if level > 1 {
                world.batches.push(newborn(level, t));
            }
            continue;
        }
        let newest = level == TOP || t < born(level + 1);
        let crowd = [0.0, 3.0, 2.4, 1.8, 1.3, 0.62, 0.17][level];
        let power = crowd * if newest { 1.0 } else { 0.5 };
        world.batches.push(Batch::new(count(level), move |j, out| {
            let k = grown(level, j, t);
            if k <= 0.0 {
                return;
            }
            let at = leaf(level, j, t);
            let id = j as u32;
            let c = light(level, j);
            // A few shine out of the crowd, now this one, now that one.
            let shine = (t * (0.8 + hash(id)) + hash(id ^ 3) * 9.0)
                .sin()
                .max(0.0)
                .powi(12);
            let power = (power * 0.6 + 2.4 * shine * hash(id ^ 9).powi(3)) * wave(at, t);
            let flap = (t * (26.0 + 9.0 * hash(id ^ 5)) + hash(id) * TAU).sin();
            let ahead = if k < 1.0 {
                (leaf(level, j, t + 0.02) - at + V3::UP * 1e-4).normalize()
            } else {
                let turn = hash(id ^ 5) * TAU;
                v3(turn.cos(), 0.35, turn.sin()).normalize()
            };
            glyph(
                out,
                at,
                ahead,
                flap,
                0.34,
                0.045 + 0.00020 * far,
                c.map(|v| v * power),
            );
        }));
    }
    for (n, start) in LEVELS.into_iter().enumerate() {
        world.rings.push(Ring {
            at: ROOT,
            start,
            height: 0.05,
            speed: 6.0 * 1.9f32.powi(n as i32),
            length: 0.8 * 1.75f32.powi(n as i32),
            life: 0.7,
            light: AMBER.map(|c| c * 0.35),
        });
    }
    // The eye gets used to the light.
    world.finish.exposure = lerp(2.0, 1.55, ramp(42.0, 50.0, t));
}

pub fn growing(now: Moment) -> Vec<u8> {
    let t = now.t;
    let camera = tree_camera(now);
    let mut world = now.world(camera);
    world.focus = (ROOT - world.camera.eye).length();
    let pose = singer(t.min(39.3)).pose(t);
    enter(&mut world, pose);
    echoes(&mut world, t);
    for (i, c) in FAMILIES.into_iter().enumerate() {
        world.rings.push(Ring {
            speed: 1.7,
            length: 0.32,
            light: c.map(|v| v * 0.8),
            ..Ring::touch(seat(i), lift(i), 0.12)
        });
    }
    grow(&mut world, t, 9.0);
    world.render()
}

/// In the crown, while 49 birds call 343.
pub fn inside(now: Moment) -> Vec<u8> {
    let t = now.t;
    let start = LEVELS[1];
    // The one in the middle of the picture sits on the outside of the crown.
    let out = v3(0.62, 0.30, 0.72).normalize();
    let far = |j: &usize| {
        let node = &TREE[2][*j];
        (node.at - V3::UP * 30.0).dot(out)
    };
    let one = (0..count(2))
        .max_by(|a, b| far(a).total_cmp(&far(b)))
        .unwrap_or(0);
    let k = unit(start, LEVELS[2], t);
    let scale = size(t) / size(start);
    let at = leaf(2, one, t);
    let turn = lerp(-0.35, 0.30, k);
    let side = out.cross(V3::UP).normalize();
    let to = (out * turn.cos() + side * turn.sin()).normalize();
    let eye = at
        + to * (1.55 * scale.powf(1.15))
        + V3::UP * lerp(0.10, 0.45, k)
        + wander(t * 0.5, 75) * 0.02;
    let look = at + V3::UP * 0.10 - out * 0.3;
    let camera = Camera::look_at(eye, look, 1050.0, lerp(0.10, -0.06, k), now.size);
    let mut world = now.world(camera);
    world.focus = (at - eye).length();
    world.aperture = 5.0;
    grow(&mut world, t, 0.0);
    for bird in &mut world.birds {
        bird.glow += 0.30;
    }
    world.render()
}

/// From above, while 2,401 birds call 16,807.
pub fn above(now: Moment) -> Vec<u8> {
    let t = now.t;
    let s = size(t + 0.1);
    let k = unit(LEVELS[3], LEVELS[4], t);
    let turn = lerp(0.2, 1.1, k);
    let eye = ROOT + V3::UP * (146.0 * s) + v3(turn.cos(), 0.0, turn.sin()) * (14.0 * s);
    let camera = Camera::look_at(eye, ROOT + V3::UP * (30.0 * s), 1000.0, 0.0, now.size);
    let mut world = now.world(camera);
    world.focus = (ROOT + V3::UP * (45.0 * s) - eye).length();
    grow(&mut world, t, 9.0);
    for ring in &mut world.rings {
        ring.light = ring.light.map(|c| c * 2.2);
    }
    world.render()
}

pub fn tree_camera(now: Moment) -> Camera {
    let t = now.t;
    let s = size(t + 0.15);
    // The tree grows faster than the camera backs away.
    let far = 2.6 + 142.0 * s.powf(0.94);
    // The last time it comes closer again.
    let far = far * (1.0 + 0.13 * ramp(LEVELS[3], LEVELS[4], t) * (1.0 - glide(50.0, 57.0, t)));
    // It starts where the birds sat, close to them.
    let close = lerp(0.42, 0.66, ramp(RISE, LEVELS[1], t));
    let close = if t < LEVELS[1] { close } else { 1.0 };
    let far = far * close;
    let turn = lerp(1.75, 0.80, glide(RISE, COMPLETE + 1.2, t));
    let high = 0.9 + 7.0 * s;
    let eye = ROOT + v3(turn.cos() * far, high, turn.sin() * far) + wander(t * 0.3, 71) * (0.1 * s);
    let high = lerp(0.42, 0.3 + 25.0 * s, ramp(RISE - 0.1, RISE + 1.1, t));
    let target = ROOT + V3::UP * high + v3(26.0, 0.0, -26.0) * (s * close);
    Camera::look_at(eye, target, 1250.0, 0.0, now.size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_seven_become_the_tree_without_a_jump() {
        for i in 0..SEVEN {
            for s in [0.3, 0.7, 1.0] {
                // The threads of the shot before, and those of the grown tree.
                assert!((bough(i, s, lift(i)) - arc(i, s)).length() < 1e-4);
                let there = place(branch(1, i, s), 41.0);
                assert!((bough(i, s, 41.0) - there).length() < 1e-4);
                for frame in 0..60 {
                    let t = lift(i) + frame as f32 / 30.0;
                    let step = (bough(i, s, t + 1.0 / 30.0) - bough(i, s, t)).length();
                    assert!(step < 0.2, "bird {i} jumps {step} m at {t}");
                }
            }
        }
    }

    #[test]
    fn a_thread_starts_at_the_bird_that_called() {
        for j in 0..count(2) {
            for t in [40.1, 40.3, 41.0, 43.0] {
                let gap = thread(2, j, 0.0, t) - bough(j / SEVEN, 1.0, t);
                assert!(gap.length() < 1e-3, "{j} {t}");
            }
        }
    }
}
