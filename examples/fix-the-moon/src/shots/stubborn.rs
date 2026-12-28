//! One bird against one stone: it flies out, ties a thread, pulls with all it has, and
//! the thread snaps.

use std::f32::consts::TAU;

use super::{alone::enter, prompt::AMBER};
use crate::{
    bird::{Pose, Wings, heart},
    cast::{Fly, Stand, blinks, heading, jerk, shake, yaw_of},
    clock::{BEAT, CALL, PULL, SNAP, TAKEOFF, TIE, TOUCHES},
    light::{
        camera::{Camera, SHUTTER, travel},
        scene::{Batch, World, lamp},
        stone::{Placed, corner},
        stroke::Stroke,
        water::Ring,
    },
    math::{
        V3, bell, flash, glide, hash, lerp, path, ramp, settle, spread, track, unit, v3, wander,
    },
    sparks::Burst,
    stage::{Moment, ROOT, broken},
};

/// The cuts.
pub const LOW: f32 = TAKEOFF + 0.95;
pub const ARRIVE: f32 = 27.0;
pub const AWAY: f32 = 30.55;
pub const STRAIN: f32 = 31.65;
pub const DAZED: f32 = 33.35;

// ---- over the water ------------------------------------------------------------------

fn skim(t: f32) -> V3 {
    let run = (t - LOW) * 11.5 + 0.9 * (t - 26.3).max(0.0).powi(2);
    let dip = TOUCHES[..5]
        .iter()
        .map(|at| (-((t - at) / 0.16).powi(2)).exp())
        .sum::<f32>();
    let climb = 1.6 * (t - 26.35).max(0.0).powi(2);
    v3(
        9.0 - run,
        0.52 - 0.20 * dip + climb,
        80.0 - 0.5 * (t * 1.3).sin(),
    )
}

pub fn skimming(now: Moment) -> Vec<u8> {
    let t = now.t;
    let at = skim(t);
    let velocity = (skim(t + 0.02) - skim(t - 0.02)) * 25.0;
    let bank = 0.22 * (t * 1.9).sin();
    let pose = Fly {
        at,
        velocity,
        roll: bank,
        // The wings are down whenever they touch the water.
        beat: (t - TOUCHES[0]) * 3.0 / BEAT + 0.75,
        rate: 3.0 / BEAT,
        power: 0.95,
        look: [0.10 * (t * 2.3).sin(), 0.05],
        fan: 0.18,
        ..Default::default()
    }
    .pose();
    let k = unit(LOW, ARRIVE, t);
    let eye = at.times(v3(1.0, 0.0, 0.0))
        + v3(
            lerp(-1.75, 0.35, glide(0.0, 1.0, k)),
            lerp(0.34, 0.62, k),
            82.55 - 0.35 * k,
        )
        + wander(t * 1.1, 21) * 0.035;
    let target = at * 1.0 + v3(lerp(-0.12, -0.38, k), 0.12 + 0.10 * k, 0.0);
    let camera = Camera::look_at(eye, target, 1500.0, -0.03, now.size);
    let mut world = now.world(camera);
    world.stones = broken(t);
    world.focus = (at - eye).length();
    world.aperture = 5.0;
    world.haze.mist = 0.008;
    for (i, start) in TOUCHES.into_iter().enumerate() {
        let from = skim(start);
        for side in [-1.0f32, 1.0] {
            let tip = v3(from.x + 0.05, 0.0, from.z + 0.30 * side);
            world.rings.push(Ring {
                speed: 1.9,
                length: 0.30,
                life: 0.55,
                light: AMBER.map(|c| c * 1.1),
                ..Ring::touch(tip, start, 0.20)
            });
            world.batches.push(
                Burst {
                    at: tip,
                    start,
                    spread: 0.06,
                    count: 46,
                    seed: 300 + i as u32 * 2 + u32::from(side > 0.0),
                    speed: v3(-4.5, 1.7, 0.25 * side),
                    wild: v3(1.4, 0.7, 0.35),
                    drag: 0.5,
                    life: 0.55,
                    radius: 0.0032,
                    color: [3.2, 1.9, 0.9],
                    ..Default::default()
                }
                .at(t, 0.012),
            );
        }
    }
    world.batches.push(embers(skim, LOW - 1.0, t, 0.0020));
    enter(&mut world, pose);
    world.render()
}

/// Sparks that a flying bird leaves in the air, one after the other since `from`.
pub fn embers<'a>(
    way: impl Fn(f32) -> V3 + Sync + Send + 'a,
    from: f32,
    t: f32,
    radius: f32,
) -> Batch<'a> {
    const PER_SECOND: f32 = 190.0;
    let first = ((t - 1.6).max(from) * PER_SECOND) as usize;
    let last = (t * PER_SECOND) as usize;
    Batch::new(last - first + 1, move |i, out| {
        let k = (first + i) as u32;
        let start = (k as f32 + hash(k)) / PER_SECOND;
        let spark = Burst {
            at: way(start),
            start,
            seed: k,
            wild: v3(0.28, 0.22, 0.28),
            gravity: 0.35,
            drag: 1.4,
            life: 1.0,
            radius,
            color: AMBER.map(|c| c * 9.0),
            ..Default::default()
        };
        out.extend(spark.one(0, t, 0.015));
    })
}

// ---- the stone -----------------------------------------------------------------------

/// The largest stone on the plain, and how it shivers while the bird pulls.
fn giant(t: f32) -> (Vec<Placed>, usize) {
    let mut stones = broken(t);
    // The stones are sorted by their size.
    let effort = ramp(PULL, PULL + 0.8, t) * (1.0 - ramp(SNAP, SNAP + 0.05, t));
    let shiver = 0.035 * effort * (1.0 + 0.6 * (t * 2.6).sin());
    let step = (t * 60.0) as u32;
    stones[0].at += v3(spread(step), spread(step ^ 5), spread(step ^ 9)) * shiver;
    stones[0].turned = stones[0].turned.turn(v3(0.6, 0.0, -0.8), 0.010 * effort);
    // It settles again.
    stones[0].at.y -= 0.25 * flash(SNAP, 0.25, t) * (t * 9.0).cos();
    (stones, 0)
}

/// Where the thread is tied.
fn knot(stones: &[Placed]) -> V3 {
    corner(&stones[0], v3(0.62, 0.55, 0.56)).0
}

/// The bird with the thread: out of the dark, once around the top of the stone, and back.
fn tying(t: f32, knot: V3) -> V3 {
    path(
        &[
            (ARRIVE - 0.6, knot + v3(42.0, -20.0, 44.0)),
            (ARRIVE - 0.1, knot + v3(17.0, 0.0, 14.0)),
            (TIE - 0.22, knot + v3(-3.0, 3.0, 4.5)),
            (TIE - 0.05, knot + v3(-6.5, 1.0, -2.0)),
            (TIE + 0.12, knot + v3(1.0, -1.0, 0.5)),
            (TIE + 0.45, knot + v3(9.0, -4.0, 13.0)),
            (PULL - 0.35, PLACE + v3(-3.0, 0.4, -4.4)),
            (PULL, PLACE),
        ],
        t,
    )
}

/// Here the thread is as long as it gets.
pub const PLACE: V3 = v3(-41.0, 5.2, 6.0);

/// The bird on the taut thread: it fights, slips back, and fights harder.
fn fighting(t: f32) -> (V3, f32) {
    let effort = track(
        &[
            (PULL - 0.1, 0.55),
            (PULL + 0.5, 1.0),
            (PULL + 1.3, 0.80),
            (PULL + 2.0, 1.05),
            (PULL + 2.7, 0.85),
            (SNAP - 0.5, 1.15),
            (SNAP, 1.3),
        ],
        t,
    );
    let sway = wander(t * 1.7, 41) * 0.16 + wander(t * 6.0, 42) * 0.035;
    let ahead = v3(0.62, 0.16, 0.76).normalize();
    (PLACE + ahead * (0.30 * (effort - 0.8)) + sway, effort)
}

fn puller(t: f32) -> Pose {
    let (at, effort) = fighting(t);
    let ahead = v3(0.62, 0.30, 0.76);
    let mut pose = Fly {
        at,
        velocity: ahead,
        roll: 0.16 * (t * 3.1).sin(),
        pitch: 0.20 + 0.10 * (t * 2.0).sin(),
        beat: t * 7.3,
        rate: 7.3,
        power: 1.08,
        fan: 0.75,
        look: [0.12 * (t * 4.0).sin(), -0.25 - 0.12 * effort],
        glow: 0.9 + 0.35 * effort,
        ..Default::default()
    }
    .pose();
    // Eyes shut from the effort.
    pose.lid = 0.62 * ramp(0.95, 1.12, effort);
    pose.fluff = 0.3;
    pose
}

/// A thread of light between two points. `slack` lets it hang, `noise` trembles.
pub fn thread(
    a: V3,
    b: V3,
    slack: f32,
    noise: f32,
    light: f32,
    color: [f32; 3],
    t: f32,
) -> Batch<'static> {
    const PARTS: usize = 40;
    let side = (b - a).cross(V3::UP).normalize();
    let long = (b - a).length();
    let point = move |k: f32| {
        let hang = 4.0 * k * (1.0 - k);
        let tremble = hang * noise * ((k * 31.0 + t * 71.0).sin() + (k * 17.0 - t * 53.0).sin());
        a.lerp(b, k) - V3::UP * (slack * hang) + (V3::UP * 0.6 + side) * tremble
    };
    Batch::new(PARTS, move |i, out| {
        // Light runs along it from the bird to the stone.
        let tone = |k: f32, light: f32| {
            let run = (0.5 + 0.5 * ((k * long * 0.35 + t * 9.0) * TAU * 0.35).sin()).powi(3);
            color.map(|c| c * light * (0.7 + 1.6 * run))
        };
        for (radius, light) in [(0.012, light), (0.05, light * 0.05)] {
            out.push(Stroke::link(i, PARTS, |k| {
                (point(k), radius, tone(k, light))
            }));
        }
    })
}

pub fn tie_and_pull(now: Moment) -> Vec<u8> {
    let t = now.t;
    let (stones, _) = giant(t);
    let knot = knot(&stones);
    let eye = v3(-38.7, 3.9, 8.9)
        + v3(0.4, 0.1, 0.35) * glide(PULL - 0.6, AWAY, t)
        + wander(t * 0.8, 51) * 0.05
        + wander(t * 14.0, 52) * (0.012 * ramp(PULL, PULL + 0.2, t));
    let wide = 1.0 - glide(PULL - 1.0, PULL + 0.1, t);
    let far = v3(-66.0, 21.0, -36.0);
    let pull = t >= PULL;
    let bird = if pull { fighting(t).0 } else { tying(t, knot) };
    let target = (PLACE + v3(-0.25, -0.02, -0.4)).lerp(far, 0.86 * wide);
    let camera = Camera::look_at(eye, target, lerp(1800.0, 1080.0, wide), 0.04, now.size);
    let mut world = now.world(camera);
    world.stones = stones;
    let pose = if pull {
        puller(t)
    } else {
        let velocity = (tying(t + 0.03, knot) - tying(t - 0.03, knot)) * 16.0;
        Fly {
            at: bird,
            velocity,
            roll: 0.5 * (t * 5.0).sin(),
            beat: t * 6.4,
            rate: 6.4,
            fan: 0.3 + 0.4 * ramp(PULL - 0.4, PULL, t),
            glow: 1.2,
            ..Default::default()
        }
        .pose()
    };
    world.focus = lerp((PLACE - eye).length(), 60.0, wide);
    world.aperture = lerp(7.0, 0.0, ramp(0.0, 0.15, wide));
    let held = heart(&pose);
    if t > TIE {
        let tight = ramp(PULL - 0.35, PULL + 0.04, t);
        let hum = 0.05 * ramp(PULL, PULL + 0.1, t);
        world.batches.push(thread(
            knot,
            held,
            5.0 * (1.0 - tight),
            hum,
            9.0 + 5.0 * tight,
            AMBER,
            t,
        ));
    }
    world.lamps.push(lamp(
        knot + v3(0.8, 0.6, 0.8),
        AMBER,
        30.0 * ramp(TIE - 0.1, TIE, t) + 230.0 * flash(TIE, 0.10, t),
        1.2,
    ));
    // The light it draws around the stone.
    let trail = move |s: f32| tying(s, knot);
    let fade = 1.0 - ramp(TIE + 0.4, PULL, t);
    world.batches.push(Batch::new(
        if fade > 0.0 { 60 } else { 0 },
        move |i, out| {
            out.push(Stroke::link(i, 60, |k| {
                let light = AMBER.map(|c| c * 26.0 * (1.0 - k).powi(2) * fade);
                (trail(t - k * 0.55), 0.05, light)
            }));
        },
    ));
    world.batches.push(
        Burst {
            at: knot,
            start: TIE,
            spread: 0.1,
            count: 120,
            seed: 77,
            wild: v3(3.4, 3.4, 3.4),
            gravity: 3.0,
            drag: 1.4,
            life: 1.1,
            radius: 0.035,
            color: AMBER.map(|c| c * 16.0),
            ..Default::default()
        }
        .at(t, 0.02),
    );
    storm_of_wings(&mut world, t);
    enter(&mut world, pose);
    world.render()
}

/// The wings press the air onto the water below.
fn storm_of_wings(world: &mut World, t: f32) {
    let below = PLACE.times(v3(1.0, 0.0, 1.0));
    let first = ((t - 2.0).max(PULL) * 3.65).ceil() as u32;
    for k in first..=(t.min(SNAP) * 3.65) as u32 {
        let start = k as f32 / 3.65;
        world.rings.push(Ring {
            speed: 2.6,
            length: 0.55,
            life: 0.6,
            ..Ring::touch(below, start, 0.05)
        });
    }
    // The stone groans: its whole shore shivers.
    for k in 0..6u32 {
        world.rings.push(Ring {
            at: v3(-64.0, 0.0, -30.0) + v3(bell(k), 0.0, bell(k ^ 9)) * 6.0,
            start: PULL + 0.55 * k as f32,
            height: 0.10,
            speed: 5.0,
            length: 1.6,
            life: 1.6,
            light: [0.0; 3],
        });
    }
}

/// From far away: how small it is.
pub fn from_afar(now: Moment) -> Vec<u8> {
    let t = now.t;
    let (stones, _) = giant(t);
    let knot = knot(&stones);
    let slow = unit(AWAY, STRAIN, t);
    let eye = v3(-4.0, 2.2, 49.0) + v3(-1.6, 0.1, -1.0) * slow;
    let camera = Camera::look_at(eye, v3(-55.0, 13.5, -16.0), 1300.0, 0.0, now.size);
    let mut world = now.world(camera);
    world.stones = stones;
    let pose = puller(t);
    world
        .batches
        .push(thread(knot, heart(&pose), 0.0, 0.05, 26.0, AMBER, t));
    world
        .lamps
        .push(lamp(knot + v3(0.8, 0.6, 0.8), AMBER, 60.0, 1.5));
    storm_of_wings(&mut world, t);
    // Grit falls out of its cracks.
    for k in 0..7u32 {
        let d = v3(0.55 + 0.3 * spread(k), 0.25 * spread(k ^ 3), 0.7).normalize();
        let from = corner(&world.stones[0], d).0;
        world.batches.push(
            Burst {
                at: from,
                start: AWAY - 0.6 + 0.24 * k as f32,
                spread: 0.5,
                count: 40,
                seed: 500 + k,
                speed: v3(0.6, 0.0, 0.6),
                wild: v3(0.7, 0.3, 0.7),
                drag: 0.15,
                life: 1.9,
                radius: 0.06,
                color: [0.10, 0.17, 0.20],
                ..Default::default()
            }
            .at(t, 0.03),
        );
    }
    enter(&mut world, pose);
    world.render()
}

// ---- the thread snaps ----------------------------------------------------------------

/// Thrown forward, head over tail, onto the water.
fn thrown(t: f32) -> V3 {
    let age = t - SNAP;
    let (from, _) = fighting(SNAP);
    let v = v3(3.4, 2.3, -1.9);
    let at = from + v * age - V3::UP * (0.5 * 20.0 * age * age);
    if at.y > 0.10 {
        return at;
    }
    at.max_y(0.10)
}

pub fn snapping(now: Moment) -> Vec<u8> {
    let t = now.t;
    let (stones, _) = giant(t);
    let knot = knot(&stones);
    let age = (t - SNAP).max(0.0);
    let slow = unit(STRAIN, DAZED, t);
    let shock = flash(SNAP, 0.10, t);
    let eye = v3(-38.35, 4.75, 8.35)
        + v3(-0.15, -0.05, -0.15) * slow
        + wander(t * 15.0, 53) * (0.014 + 0.10 * shock);
    let bird = if t < SNAP { fighting(t).0 } else { thrown(t) };
    // It falls out of the picture. The stone stays.
    let look = |bird: V3, t: f32| PLACE.lerp(bird, 0.30 * ramp(SNAP + 0.04, SNAP + 0.45, t));
    let away = 1.0 - ramp(SNAP, SNAP + 0.4, t);
    let camera = Camera::look_at(
        eye,
        look(bird, t) + v3(-0.10, 0.02, -0.3) * away,
        1850.0,
        -0.05,
        now.size,
    );
    let mut world = now.world(camera);
    world.stones = stones;
    let pose = if t < SNAP {
        puller(t)
    } else {
        let mut pose = puller(t);
        pose.at = bird;
        pose.way = travel(t.max(SNAP + 0.5 * SHUTTER), |t| {
            thrown(t) - look(thrown(t), t)
        });
        let tumble = heading(yaw_of(v3(0.62, 0.0, 0.76)), 0.3 - 7.5 * age, 1.6 * age);
        pose.body = tumble;
        pose.head = tumble;
        pose.lid = 1.0;
        pose.fluff = 0.8;
        // The air keeps them where they are.
        let wings = Wings {
            open: lerp(0.9, 0.5, ramp(0.0, 0.4, age)),
            flap: 0.8,
            bend: 0.3,
            load: 0.6,
            ..Default::default()
        };
        pose.wings = [wings; 3];
        pose.glow = lerp(1.3, 0.35, ramp(0.0, 0.7, age));
        pose
    };
    world.focus = (bird - eye).length().max(0.7);
    world.aperture = 8.0;
    let held = heart(&pose);
    if t < SNAP {
        // It frays: single fibres jump off.
        let worn = ramp(SNAP - 0.8, SNAP, t);
        world
            .batches
            .push(thread(knot, held, 0.0, 0.05 + 0.10 * worn, 16.0, AMBER, t));
        let way = (knot - held).normalize();
        world
            .batches
            .push(Batch::new((worn * 26.0) as usize, move |i, out| {
                let id = i as u32 * 7 + 3;
                let at = held + way * (0.6 + 2.6 * hash(id));
                let curl = v3(bell(id), bell(id ^ 5), bell(id ^ 8)) * 0.10;
                let flicker = hash(id ^ (t * 30.0) as u32);
                out.push(Stroke::line(
                    at,
                    at + curl + way * 0.05,
                    0.003,
                    AMBER.map(|c| c * 16.0 * flicker),
                ));
            }));
    } else {
        // Both ends whip away and burn out.
        let gone = 0.5f32.powf(age / 0.16);
        for (from, to, side) in [(knot, held, 1.0f32), (held, knot, -1.0)] {
            let left = if side > 0.0 {
                ramp(0.9, 0.0, age)
            } else {
                0.10 * gone
            };
            world.batches.push(Batch::new(
                if gone > 0.01 { 90 } else { 0 },
                move |i, out| {
                    let p = |k: f32| {
                        let k = k * left;
                        let whip =
                            (k * 15.0 - age * 34.0 * side).sin() * k * 5.0 * (age * 5.0).min(1.0);
                        from.lerp(to, k) + v3(0.3, 1.0, -0.3) * whip
                            - V3::UP * (age * age * 30.0 * k)
                    };
                    let light = AMBER.map(|c| c * 22.0 * gone);
                    out.push(Stroke::link(i, 90, |k| (p(k), 0.012, light)));
                },
            ));
        }
        world.batches.push(
            Burst {
                at: PLACE + v3(-0.4, 0.0, -0.5),
                start: SNAP,
                spread: 0.03,
                count: 260,
                seed: 88,
                speed: v3(0.8, 0.8, 1.0),
                wild: v3(2.6, 2.2, 2.6),
                gravity: 5.0,
                drag: 1.6,
                life: 0.8,
                radius: 0.006,
                color: AMBER.map(|c| c * 18.0),
                ..Default::default()
            }
            .at(t, 0.016),
        );
        world.lamps.push(lamp(PLACE, AMBER, 14.0 * shock, 0.5));
        let hit = SNAP + 0.83;
        let below = thrown(hit).times(v3(1.0, 0.0, 1.0));
        for (speed, length) in [(5.0, 0.6), (2.6, 0.35)] {
            world.rings.push(Ring {
                speed,
                length,
                light: AMBER.map(|c| c * 0.5),
                ..Ring::touch(below, hit, 0.3)
            });
        }
        world.batches.push(
            Burst {
                at: below,
                start: hit,
                spread: 0.05,
                count: 160,
                seed: 89,
                speed: v3(0.0, 3.4, 0.0),
                wild: v3(1.2, 1.0, 1.2),
                life: 0.8,
                radius: 0.010,
                color: [1.6, 1.3, 1.1],
                ..Default::default()
            }
            .at(t, 0.016),
        );
    }
    storm_of_wings(&mut world, t);
    enter(&mut world, pose);
    world.finish.exposure *= 1.0 + 0.8 * flash(SNAP, 0.09, t);
    world.render()
}

// ---- alone again ---------------------------------------------------------------------

/// Dazed on the water. It looks back at the stone, and has an idea.
pub fn sulking(t: f32) -> Stand {
    let yaw = 0.35;
    Stand {
        feet: ROOT,
        yaw,
        pitch: 0.66,
        look: jerk(
            &[
                (0.0, yaw - 0.3),
                (33.85, yaw + 1.75),
                (34.42, yaw - 0.55),
                (CALL - 0.12, yaw - 0.30),
            ],
            0.13,
            t,
        ),
        nod: jerk(
            &[
                (0.0, -0.42),
                (33.85, 0.30),
                (34.42, -0.45),
                (34.72, 0.10),
                (CALL - 0.12, 0.42),
            ],
            0.14,
            t,
        ),
        tilt: jerk(
            &[(0.0, 0.32), (33.85, 0.0), (34.42, 0.15), (34.72, 0.0)],
            0.13,
            t,
        ),
        fluff: jerk(
            &[(0.0, 0.95), (34.1, 0.70), (34.72, 0.25), (CALL, 0.45)],
            0.22,
            t,
        ),
        lid: (0.55 * (1.0 - ramp(33.7, 33.85, t))).max(blinks(&[33.5, 34.3, 34.68], t)),
        glow: lerp(0.32, 1.0, settle(34.62, CALL + 0.1, t)),
        crouch: 0.65 * (1.0 - ramp(34.6, 34.85, t)),
        ..Default::default()
    }
}

pub fn dazed(now: Moment) -> Vec<u8> {
    let t = now.t;
    let mut pose = sulking(t).pose(t);
    shake(&mut pose, DAZED - 0.25, t);
    let middle = ROOT + v3(0.0, 0.20, 0.0);
    let eye = middle + v3(1.30, 0.06, 1.15) + wander(t * 0.4, 61) * 0.012;
    let target = middle + v3(-0.10, 0.10, -0.1);
    let camera = Camera::look_at(eye, target, 1500.0, 0.0, now.size);
    let mut world = now.world(camera);
    world.stones = broken(t);
    world.focus = (pose.at - eye).length() - 0.05;
    world.aperture = 5.0;
    for k in 0..4 {
        let start = DAZED - 0.35 + 0.22 * k as f32;
        world
            .rings
            .push(Ring::touch(ROOT, start, 0.13 - 0.02 * k as f32));
    }
    enter(&mut world, pose);
    world.render()
}
