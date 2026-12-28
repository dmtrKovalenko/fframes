//! One light goes out, and its neighbours catch it.

use std::sync::LazyLock;

use super::{alone::enter, prompt::AMBER, stubborn::thread};
use crate::{
    bird::{Pose, heart},
    cast::{Fly, blinks, heading, jerk, yaw_of},
    clock::{ASSEMBLY, CAUGHT, FALTER},
    crowd::Crowd,
    light::{
        camera::{Camera, travel},
        scene::lamp,
    },
    math::{V3, flash, glide, hash, hermite3, lerp, ramp, settle, track, unit, v3, wander, window},
    plan::Plan,
    sparks::Burst,
    stage::{MOON_AT, Moment},
    swarm::{FAMILIES, plumage},
};

/// The bird with the number 41,172. It flies at the edge of its crowd, with the moon
/// behind it.
const LOST: usize = 41_171;
const ROSE: usize = 2;
/// Its light flickers for a moment before the wings give up.
const SLIP: f32 = FALTER + 0.24;
/// All of them fly on.
const ONWARD: f32 = 73.85;

/// From the bird to the camera, and to the right of the picture.
const TO: V3 = v3(0.56, 0.0, 0.83);
const RIGHT: V3 = v3(0.83, 0.0, -0.56);

pub static START: LazyLock<V3> = LazyLock::new(|| Plan::new(FALTER).bird(LOST));

/// How far it has fallen: faster and faster, and then into something soft.
fn drop(t: f32) -> f32 {
    const PULL: f32 = 4.4;
    let fall = |s: f32| PULL * s * s;
    let long = CAUGHT - SLIP;
    let held = t - CAUGHT;
    if held <= 0.0 {
        return fall((t - SLIP).max(0.0));
    }
    let swing = 5.4;
    fall(long) + 2.0 * PULL * long / swing * (-2.3 * held).exp() * (swing * held).sin()
}

/// Where the three hold it.
fn cradle() -> V3 {
    *START - V3::UP * drop(CAUGHT) + RIGHT * 0.30
}

fn lost(t: f32) -> V3 {
    let s = (t - SLIP).max(0.0);
    let aside = 0.30 * settle(0.0, CAUGHT - SLIP, s) + 0.10 * (s * 2.6).sin() * ramp(0.0, 0.5, s);
    let on = (t - ONWARD).max(0.0);
    *START - V3::UP * drop(t)
        + RIGHT * aside
        + (V3::UP * 1.9 - TO * 1.8 - RIGHT * 0.25) * (on * on * 2.1)
}

/// The light in its breast.
fn spark(t: f32) -> f32 {
    // It sputters, longer dark every time.
    let step = (t * 26.0) as u32;
    let k = unit(FALTER, FALTER + 0.42, t);
    let on = if hash(step ^ 0x4a1) > 0.25 + 0.75 * k {
        1.0
    } else {
        0.08
    };
    if t < FALTER + 0.42 {
        return 1.1 * on;
    }
    let back = ramp(CAUGHT + 0.10, CAUGHT + 1.0, t);
    0.05 + 1.15 * back + 0.5 * flash(CAUGHT + 1.02, 0.12, t) + 0.35 * flash(73.8, 0.12, t)
}

fn fallen(t: f32) -> Pose {
    let at = lost(t);
    let toward = yaw_of(TO);
    let s = (t - SLIP).max(0.0);
    let held = t - CAUGHT;
    if t < SLIP {
        // It looks at what happens to its light.
        return Fly {
            at: at + wander(t * 9.0, 141) * 0.03,
            velocity: TO + V3::UP * 0.35,
            beat: t * 6.1,
            rate: 6.1,
            power: 0.85,
            fan: 0.6,
            look: [0.10, -0.75 * ramp(FALTER + 0.05, FALTER + 0.13, t)],
            roll: 0.12 * (t * 21.0).sin(),
            plumage: plumage(ROSE),
            glow: spark(t),
            ..Default::default()
        }
        .pose();
    }
    if held < 0.0 {
        // The air presses the wings up. They still try.
        let k = ramp(0.0, 0.35, s);
        let mut pose = Fly {
            at,
            velocity: TO,
            beat: t * 5.2 + 0.6 * (t * 9.0).sin(),
            rate: 5.2 + 5.4 * (t * 9.0).cos(),
            power: 0.45 * (1.0 - 0.5 * k),
            fan: 0.5,
            plumage: plumage(ROSE),
            glow: spark(t),
            ..Default::default()
        }
        .pose();
        pose.body = heading(
            toward + 0.9 * s,
            lerp(0.4, -0.30, k) + 0.25 * (s * 5.0).sin() * k,
            0.55 * (s * 6.2).sin() * k,
        );
        pose.head = heading(toward + 0.5 * s, 0.15 - 0.25 * k, 0.4 * (s * 5.0).sin() * k);
        for wings in &mut pose.wings {
            wings.flap = lerp(wings.flap, 0.85, k);
            wings.bend = lerp(wings.bend, 0.25, k);
            wings.load = 1.0;
        }
        pose.lid = 0.62 * k;
        pose.fluff = 0.35;
        return pose;
    }
    // In the threads: it hangs, wakes up, and does not know where it is.
    let awake = settle(72.86, 73.02, t);
    let fly = ramp(73.36, 73.75, t);
    let swing = 0.42 * (-1.7 * held).exp() * (held * 5.4 + 0.6).sin();
    let mut pose = Fly {
        at,
        velocity: TO.lerp(MOON_AT - at, 0.004 * ramp(ONWARD, ASSEMBLY, t))
            + V3::UP * (0.3 + 1.2 * ramp(ONWARD, ONWARD + 0.5, t)),
        beat: t * 6.6,
        rate: 6.6,
        power: 0.95 * fly,
        fan: lerp(0.15, 0.6, fly),
        plumage: plumage(ROSE),
        glow: spark(t),
        ..Default::default()
    }
    .pose();
    let hanging = 1.0 - fly;
    pose.body = heading(
        toward + 0.35 - 0.3 * awake,
        lerp(0.42, 0.55, awake),
        swing * hanging,
    )
    .blend(&pose.body, fly);
    pose.head = heading(
        toward
            + jerk(
                &[
                    (0.0, 0.30),
                    (72.92, 0.95),
                    (73.18, -1.0),
                    (73.48, -0.1),
                    (73.95, -0.4),
                ],
                0.10,
                t,
            ),
        jerk(
            &[
                (0.0, -0.85),
                (72.80, 0.05),
                (72.92, 0.30),
                (73.18, 0.18),
                (73.48, 0.42),
                (73.95, 0.6),
            ],
            0.12,
            t,
        ),
        jerk(&[(0.0, 0.35), (72.86, 0.0), (73.48, 0.18)], 0.12, t),
    );
    for wings in &mut pose.wings {
        wings.flap = lerp(-0.42 + 0.5 * swing, wings.flap, fly);
        wings.bend = lerp(-0.25, wings.bend, fly);
        wings.open = lerp(0.62, wings.open, fly);
    }
    pose.lid = (1.0 - awake).max(blinks(&[73.08, 73.36], t));
    pose.fluff = 0.55 * hanging + 0.12;
    pose.beak = 0.9 * flash(73.52, 0.08, t).max(flash(73.8, 0.09, t));
    pose
}

/// The three that catch it: where they hold it from, whose light they carry, when they
/// throw their thread, and when they speak.
struct Catcher {
    side: f32,
    high: f32,
    back: f32,
    family: Option<usize>,
    late: f32,
    speaks: f32,
}

const CATCHERS: [Catcher; 3] = [
    Catcher {
        side: -1.18,
        high: 0.72,
        back: 0.15,
        family: Some(1),
        late: -0.13,
        speaks: 72.82,
    },
    Catcher {
        side: 1.12,
        high: 0.58,
        back: 0.30,
        family: Some(4),
        late: -0.065,
        speaks: 73.12,
    },
    Catcher {
        side: -0.16,
        high: 1.02,
        back: 0.95,
        family: None,
        late: 0.0,
        speaks: 74.05,
    },
];

impl Catcher {
    fn seat(&self) -> V3 {
        cradle() + RIGHT * self.side + V3::UP * self.high - TO * self.back
    }

    /// Down past it, and up again next to it.
    fn way(&self, t: f32) -> V3 {
        let seat = self.seat();
        let there = CAUGHT + self.late - 0.16;
        let start = there - 0.72;
        let from = seat + RIGHT * (self.side * 1.4) + V3::UP * 6.4 - TO * 1.6;
        let k = unit(start, there, t);
        let on = (t - ONWARD - 0.05).max(0.0);
        // The weight pulls it down a little.
        let sag = 0.16 * flash(CAUGHT, 0.22, t) * ramp(CAUGHT, CAUGHT + 0.08, t);
        hermite3(
            from,
            V3::UP * -9.0 - RIGHT * self.side,
            seat,
            V3::UP * 1.6 - RIGHT * (0.8 * self.side),
            k * (2.0 - k),
        ) + wander(t * 1.6, 151 + (self.side * 9.0) as u32) * (0.05 * k)
            - V3::UP * sag
            + (V3::UP * 1.9 - TO * 1.8 - RIGHT * 0.25) * (on * on * 2.0)
    }

    fn pose(&self, t: f32) -> Pose {
        let at = self.way(t);
        let v = (self.way(t + 0.02) - self.way(t - 0.02)) * 25.0;
        let there = CAUGHT + self.late - 0.16;
        let hover = ramp(there - 0.25, there, t) * (1.0 - ramp(ONWARD, ONWARD + 0.4, t));
        let ahead = v.normalize().lerp(
            TO * 0.85 - RIGHT * (0.55 * self.side) + V3::UP * 0.42,
            hover,
        );
        let dive = 1.0 - ramp(there - 0.35, there - 0.05, t);
        let mut pose = Fly {
            at,
            velocity: ahead,
            beat: t * 7.4 + self.side,
            rate: 7.4,
            power: lerp(1.05, 0.12, dive),
            open: lerp(1.0, 0.45, dive),
            fan: lerp(0.65, 0.1, dive),
            glow: 1.15 + 0.6 * flash(self.speaks, 0.1, t) + 0.5 * flash(CAUGHT, 0.15, t),
            plumage: self
                .family
                .map_or_else(crate::bird::Plumage::first, plumage),
            ..Default::default()
        }
        .pose();
        // Its eyes are on the one that fell.
        let to = lost(t) - at;
        let look = heading(
            yaw_of(to) * 0.55 + yaw_of(TO) * 0.45,
            to.y.atan2(to.x.hypot(to.z)) * 0.55,
            0.0,
        );
        pose.head = pose.head.blend(&look, hover);
        pose.beak = 0.9 * flash(self.speaks, 0.09, t);
        pose
    }
}

/// The camera falls behind it.
fn path(t: f32) -> V3 {
    let follow = track(
        &[
            (FALTER, 0.0),
            (SLIP + 0.10, -0.03),
            (72.05, -1.35),
            (CAUGHT, -4.30),
            (72.95, -5.05),
            (ONWARD, -4.95),
            (ASSEMBLY, -3.9),
        ],
        t,
    );
    let back = back(t);
    *START
        + TO * (lerp(2.35, 2.75, glide(SLIP, CAUGHT, t)) + 0.80 * back)
        + RIGHT * 0.28
        + V3::UP * (follow - 0.30 - 0.5 * onward(t))
}

/// One step back when the threads catch it, so that all four are in the picture.
fn back(t: f32) -> f32 {
    window(72.05, 72.45, 72.75, 73.25, t)
}

/// At the end it looks up to the moon again.
fn onward(t: f32) -> f32 {
    glide(ONWARD - 0.1, ASSEMBLY + 0.35, t)
}

/// What the camera looks at, as far away as the bird.
fn aim(t: f32) -> V3 {
    let (at, eye) = (lost(t), path(t));
    let others = cradle().y + 0.72;
    let near = at
        + V3::UP
            * lerp(
                0.22 * ramp(72.0, CAUGHT, t),
                0.5 * (others - at.y) + 0.12,
                back(t),
            )
        - RIGHT * 0.1;
    let far = near - eye;
    let ahead = (MOON_AT - v3(0.0, 24.0, 0.0) - eye).normalize();
    let way = far.normalize().lerp(ahead, onward(t)).normalize();
    eye + way * far.length()
}

pub fn caught(now: Moment) -> Vec<u8> {
    let t = now.t;
    let on = onward(t);
    let eye = path(t)
        + wander(t * 7.0, 142) * (0.03 * ramp(SLIP, SLIP + 0.3, t) * (1.0 - ramp(72.4, 72.7, t)));
    let camera = Camera::look_at(
        eye,
        aim(t),
        lerp(1350.0, 1100.0, on),
        0.10 * ramp(SLIP, 72.2, t) * (1.0 - ramp(CAUGHT, 73.0, t)),
        now.size,
    );
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.without = Some(LOST);
    crowd.pan = travel(t, path);
    crowd.power = 0.5;
    let knot = crowd.now.knot(LOST);
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    world.focus = (lost(t) - eye).length();
    world.aperture = lerp(9.0, 1.5, on);

    let mut pose = fallen(t);
    pose.way = travel(t, |t| lost(t) - aim(t));
    // Its own thread goes dark from the bird on, and falls.
    let gone = t - SLIP;
    if gone < 0.5 {
        let dark = ramp(0.0, 0.22, gone);
        let end = heart(&pose).lerp(knot, ramp(0.02, 0.4, gone));
        world.batches.push(thread(
            knot,
            end,
            2.2 * ramp(0.0, 0.5, gone),
            0.02,
            7.0 * (0.25 + 0.75 * spark(t)) * (1.0 - dark),
            FAMILIES[ROSE],
            t,
        ));
    }
    for (n, catcher) in CATCHERS.iter().enumerate() {
        let mut other = catcher.pose(t);
        other.way = travel(t, |t| catcher.way(t) - aim(t));
        let color = catcher.family.map_or(AMBER, |f| FAMILIES[f]);
        let flight = unit(CAUGHT + catcher.late - 0.17, CAUGHT + catcher.late, t);
        let free = ramp(ONWARD + 0.1, ONWARD + 0.5, t);
        if flight > 0.0 && free < 1.0 {
            let from = heart(&other);
            let to = heart(&pose);
            world.batches.push(thread(
                from.lerp(to, flight),
                from,
                0.10 * (1.0 - flight) + 0.5 * free,
                0.004 + 0.045 * flash(CAUGHT, 0.16, t),
                (11.0 + 40.0 * flash(CAUGHT + catcher.late, 0.09, t)) * (1.0 - free),
                color,
                t,
            ));
        }
        world.batches.push(
            Burst {
                at: cradle(),
                start: CAUGHT + catcher.late,
                spread: 0.04,
                count: 70,
                seed: 610 + n as u32,
                speed: V3::UP * 0.4,
                wild: v3(1.5, 1.3, 1.5),
                gravity: 2.4,
                drag: 1.6,
                life: 0.9,
                radius: 0.0035,
                color: color.map(|c| c * 14.0),
                ..Default::default()
            }
            .at(t, 0.016),
        );
        if t > CAUGHT - 1.1 {
            enter(&mut world, other);
        }
    }
    world.lamps.push(lamp(
        heart(&pose),
        [1.0, 0.55, 0.4],
        1.6 * flash(CAUGHT - 0.06, 0.12, t),
        0.25,
    ));
    // Sparks of the light that dies.
    world.batches.push(
        Burst {
            at: *START,
            start: FALTER,
            spread: 0.40,
            count: 60,
            seed: 600,
            speed: v3(0.0, 0.2, 0.0),
            wild: v3(0.7, 0.6, 0.7),
            gravity: 3.0,
            drag: 1.2,
            life: 0.7,
            radius: 0.0032,
            color: FAMILIES[ROSE].map(|c| c * 14.0),
            ..Default::default()
        }
        .at(t, 0.016),
    );
    enter(&mut world, pose);
    world.finish.exposure = 1.6;
    world.render()
}
