//! The moon shines again, and every bird becomes a star.

use super::alone::{enter, master};
use crate::{
    bird::Pose,
    cast::{Fly, blinks, heading, jerk, yaw_of},
    clock::{HOME, IGNITION},
    crowd::Crowd,
    light::{
        camera::Camera,
        scene::{Batch, Lamp, World, lamp},
        sky::Sky,
        stroke::Stroke,
        water::Ring,
    },
    math::{V3, flash, glide, lerp, path, ramp, unit, v3, wander},
    moon::RADIUS,
    stage::{MOON_AT, Moment, moonlit, night},
};

/// The cuts.
pub const CLOSE: f32 = 94.55;
pub const UPWARD: f32 = 97.5;
pub const VAST: f32 = 101.2;

/// How strong the first light still is.
fn blaze(t: f32) -> f32 {
    (-(t - IGNITION).max(0.0) * 1.5).exp()
}

/// The world after the moon has caught fire.
pub fn shining(world: &mut World, t: f32) {
    let age = t - IGNITION;
    let first = blaze(t);
    let k = ramp(0.0, 1.8, age);
    let (a, b) = (night(), moonlit());
    let between =
        |a: [f32; 3], b: [f32; 3]| -> [f32; 3] { std::array::from_fn(|i| lerp(a[i], b[i], k)) };
    world.sky = Sky {
        zenith: between(a.zenith, b.zenith),
        horizon: between(a.horizon, b.horizon),
        glow: between(a.glow, b.glow),
        ambient: between(a.ambient, b.ambient),
        moon: b.moon.map(|c| c * ramp(0.0, 0.1, age)),
        key: between(a.key, b.key),
        // The wave of light tears the storm apart.
        cleared: if age < 3.0 {
            3.4 * (age / 3.0).max(0.0).powf(0.82)
        } else {
            9.0
        },
        front: if age < 3.0 {
            5.0 * (-age * 0.9).exp()
        } else {
            0.0
        },
        stars: b.stars * ramp(0.4, 3.0, age),
        galaxy: b.galaxy * ramp(0.8, 5.0, age),
        drift: world.sky.drift,
    };
    world.gold.reach = 400.0;
    world.gold.light = 0.95 + 3.4 * first;
    world.gold.moon = ramp(0.0, 0.07, age) * (3.5 + 9.0 * first);
    world.haze.mist = lerp(0.0035, 0.009, first);
    world.shafts = 0.05 + 0.45 * first;
    world.finish.bloom = 0.20 + 0.08 * first;
    world.lamps.push(Lamp {
        halo: 0.06 + 0.9 * first * first,
        ..lamp(
            MOON_AT,
            [1.0, 0.80, 0.55],
            2600.0 * ramp(0.0, 0.07, age),
            RADIUS * 1.02,
        )
    });
    // The air close to it glows. A moon out of focus has no sharp edge that could cut the
    // glow off, so there it lies in front.
    let glow = ramp(0.0, 0.2, age);
    let air = if t >= HOME {
        MOON_AT + (world.camera.eye - MOON_AT).normalize() * (RADIUS * 1.1)
    } else {
        MOON_AT
    };
    world.batches.push(Batch::new(1, move |_, out| {
        for (radius, light) in [(105.0, 0.17), (190.0, 0.030)] {
            out.push(Stroke::point(
                air,
                radius,
                [1.0, 0.68, 0.38].map(|c| c * light * glow),
            ));
        }
    }));
    // The push of the light runs over the plain.
    for (k, (speed, height, length)) in [(150.0, 0.13, 15.0), (96.0, 0.08, 9.0)]
        .into_iter()
        .enumerate()
    {
        world.rings.push(Ring {
            at: v3(MOON_AT.x, 0.0, MOON_AT.z),
            start: IGNITION + 0.06 + 0.2 * k as f32,
            height,
            speed,
            length,
            life: 2.4,
            light: [0.9, 0.62, 0.34].map(|c| c * 3.0 * height),
        });
    }
    world.swell = lerp(
        0.005,
        0.022,
        ramp(94.0, 94.3, t) * (1.0 - ramp(94.5, 97.0, t)),
    );
}

/// The others, no closer to the camera than `room`.
pub fn crowd(world: &mut World, t: f32, power: f32, room: f32) {
    let mut crowd = Crowd::new(t, 1.0);
    crowd.room = room;
    crowd.power = power;
    crowd.thread = 0.0;
    crowd.lamps = 0.0;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(world);
}

/// From the place where it looked hopeless.
pub fn ignition(now: Moment) -> Vec<u8> {
    let t = now.t;
    let age = t - IGNITION;
    // The ground shakes, and again when the wave comes by.
    let quake = flash(IGNITION + 0.05, 0.25, t) + 0.6 * flash(94.2, 0.30, t);
    let from = master(now.size);
    let back = 5.0 * ramp(0.0, 1.0, age / 2.0).sqrt();
    let eye = from.eye
        + v3(0.0, 0.35 * back, back)
        + wander(t * 13.0, 181).times(v3(0.5, 0.35, 0.0)) * (0.7 * quake);
    let mut camera = Camera::look_at(
        eye,
        eye + v3(0.0, 0.2, -1.0) + wander(t * 11.0, 182) * (0.012 * quake),
        1300.0,
        0.012 * quake * (t * 23.0).sin(),
        now.size,
    );
    camera.focal *= 1.0 - 0.05 * flash(IGNITION, 0.35, t);
    let mut world = now.world(camera);
    shining(&mut world, t);
    crowd(&mut world, t, 0.62 + 1.6 * blaze(t), 0.0);
    world.finish.exposure = 1.35;
    world.finish.white = 0.95 * (-(age.max(0.0) / 0.10)).exp();
    world.render()
}

/// The first bird in front of its work.
fn watching(t: f32) -> V3 {
    let eye = LONG_VIEW;
    let to = (MOON_AT - eye).normalize();
    let side = to.cross(V3::UP).normalize();
    let up = side.cross(to);
    let way = path(
        &[
            (CLOSE - 0.6, v3(-3.1, -2.0, 11.0)),
            (95.3, v3(-1.15, -0.75, 13.2)),
            (96.2, v3(-0.35, -0.42, 14.0)),
            (UPWARD + 0.4, v3(-0.1, -0.30, 14.8)),
        ],
        t,
    );
    eye + side * way.x + up * way.y + to * way.z + wander(t * 1.3, 183) * 0.10
}

const LONG_VIEW: V3 = v3(4.0, 34.0, 112.0);

fn silhouette(t: f32) -> Pose {
    let at = watching(t);
    let v = (watching(t + 0.05) - watching(t - 0.05)) * 10.0;
    let hover = ramp(95.0, 96.0, t);
    let to = MOON_AT - at;
    let mut pose = Fly {
        at,
        scale: 0.8,
        velocity: (v * 0.4 + v3(0.4, 0.3, -1.0)).lerp(to.normalize() + V3::UP * 0.42, hover),
        roll: 0.16 * (t * 1.9).sin(),
        beat: t * 4.6,
        rate: 4.6,
        power: 0.95,
        fan: lerp(0.35, 0.7, hover),
        glow: 1.1,
        ..Default::default()
    }
    .pose();
    // It looks at the moon, then at those that fly past, and then after them.
    let north = yaw_of(to);
    pose.head = heading(
        north
            + jerk(
                &[
                    (0.0, 0.0),
                    (95.55, 0.75),
                    (95.95, -0.85),
                    (96.45, 0.35),
                    (96.95, -0.1),
                ],
                0.13,
                t,
            ),
        jerk(&[(0.0, 0.2), (96.45, 0.75), (96.95, 0.95)], 0.16, t),
        jerk(&[(0.0, 0.0), (96.95, 0.3)], 0.14, t),
    );
    pose.lid = blinks(&[95.75, 96.7], t);
    pose
}

pub fn before_it(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(CLOSE, UPWARD, t);
    let eye = LONG_VIEW + v3(0.6 * k, 0.4 * k, 0.0);
    let target = MOON_AT + v3(0.0, lerp(-3.0, 3.0, k), 0.0);
    let camera = Camera::look_at(eye, target, 2150.0, 0.0, now.size);
    let mut world = now.world(camera);
    shining(&mut world, t);
    crowd(&mut world, t, 0.75, 48.0);
    let pose = silhouette(t);
    world.focus = (pose.at - eye).length();
    world.aperture = 2.6;
    // The moon behind it draws a thin line of light around its feathers.
    let behind = (MOON_AT - pose.at).normalize();
    for side in [-1.0, 1.0] {
        world.lamps.push(Lamp {
            halo: 0.0,
            ..lamp(
                pose.at + behind * 2.2 + v3(1.5 * side, 1.0, 0.0),
                [1.0, 0.86, 0.62],
                9.0,
                0.6,
            )
        });
    }
    enter(&mut world, pose);
    world.finish.exposure = 1.0;
    world.render()
}

/// Low over the water, with the first bird between us and the sky.
fn looking_up(t: f32) -> V3 {
    let way = path(
        &[
            (UPWARD - 0.3, v3(-1.55, 2.55, 122.4)),
            (99.0, v3(-1.75, 2.85, 122.0)),
            (100.4, v3(-1.60, 3.05, 121.6)),
            (VAST + 0.3, v3(-1.2, 3.3, 121.0)),
        ],
        t,
    );
    way + wander(t * 1.1, 184) * 0.07
}

pub fn upward(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(UPWARD, VAST, t);
    let eye = v3(0.4, 2.1, 127.0) + v3(-0.3, 0.1, 0.5) * k;
    let ahead = v3(
        lerp(-0.10, -0.16, k),
        lerp(0.47, 0.60, glide(0.0, 1.0, k)),
        -1.0,
    );
    let camera = Camera::look_at(eye, eye + ahead, 830.0, 0.0, now.size);
    let mut world = now.world(camera);
    shining(&mut world, t);
    crowd(&mut world, t, 0.75, 14.0);
    let at = looking_up(t);
    let north = 1.72;
    let mut pose = Fly {
        at,
        scale: 0.8,
        velocity: heading(north, 0.0, 0.0).out(v3(1.0, 0.0, 0.0)) + V3::UP * 0.55,
        roll: 0.12 * (t * 1.6).sin(),
        beat: t * 4.6,
        rate: 4.6,
        power: 0.9,
        fan: 0.65,
        glow: 1.05,
        ..Default::default()
    }
    .pose();
    pose.head = heading(
        north
            + jerk(
                &[
                    (0.0, -0.1),
                    (98.15, 0.75),
                    (98.9, -0.55),
                    (99.7, 0.9),
                    (100.5, 0.1),
                ],
                0.13,
                t,
            ),
        jerk(
            &[
                (0.0, 0.7),
                (98.15, 0.95),
                (98.9, 0.6),
                (99.7, 1.0),
                (100.5, 1.1),
            ],
            0.15,
            t,
        ),
        jerk(&[(0.0, 0.0), (99.7, 0.25), (100.5, 0.0)], 0.13, t),
    );
    pose.lid = blinks(&[98.5, 100.1], t);
    world.focus = (at - eye).length();
    world.aperture = 1.2;
    enter(&mut world, pose);
    world.swell = 0.005;
    world.chop = 0.003;
    world.finish.exposure = 1.6;
    world.render()
}

/// The night as it should be.
pub fn vast(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = glide(VAST - 0.6, HOME + 0.6, t);
    let eye = v3(0.0, lerp(4.0, 7.0, k), lerp(136.0, 158.0, k));
    let camera = Camera::look_at(
        eye,
        eye + v3(0.0, lerp(0.30, 0.255, k), -1.0),
        lerp(780.0, 720.0, k),
        0.0,
        now.size,
    );
    let mut world = now.world(camera);
    shining(&mut world, t);
    crowd(&mut world, t, 0.75, 14.0);
    world.swell = 0.004;
    world.chop = 0.0025;
    world.finish.exposure = 1.7;
    world.render()
}
