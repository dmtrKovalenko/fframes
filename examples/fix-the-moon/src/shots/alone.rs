//! One light falls onto the plain, becomes a bird, and sees what it has to do.

use super::prompt::AMBER;
use crate::{
    bird::{Pose, heart},
    cast::{Fly, Stand, blinks, jerk, landing, shake},
    clock::{CHIRP, CLOUDS, REVEAL, SHAKE, SPLASH, TAKEOFF, UNFOLD},
    light::{
        camera::Camera,
        scene::{Batch, Lamp, World, lamp},
        stroke::Stroke,
        water::Ring,
    },
    math::{V3, flash, glide, lerp, ramp, settle, unit, v3, wander},
    sparks::Burst,
    stage::{Moment, broken},
};

/// Where the light meets the water.
pub const LANDING: V3 = v3(-3.0, 0.0, 92.0);
/// The cut from the splash to the light on the water.
pub const CLOSER: f32 = 10.75;

/// Sets a bird and the light that it carries. From far away the light is all one sees of
/// it, so it grows with the distance.
pub fn enter(world: &mut World, pose: Pose) {
    let far = (pose.at - world.camera.eye).length();
    let near = 3.0;
    let boost = (far / near).max(1.0);
    let mut light = carried(&pose);
    light.light = light.light.map(|c| c * boost.powf(1.25));
    light.size *= boost.sqrt();
    world.lamps.push(light);
    if boost > 1.6 {
        let at = light.at;
        let power = pose.glow * 5.0 * ramp(1.6, 5.0, boost);
        let radius = 0.05 * boost.powf(0.45);
        world.batches.push(Batch::new(1, move |_, out| {
            out.push(Stroke::point(
                at,
                radius,
                pose.plumage.breast.map(|c| c * power),
            ));
            out.push(Stroke::point(
                at,
                radius * 0.4,
                pose.plumage.belly.map(|c| c * power * 2.0),
            ));
        }));
    }
    world.birds.push(pose);
}

/// The light in the breast of a bird.
pub fn carried(pose: &Pose) -> Lamp {
    let size = pose.scale / 0.5;
    lamp(
        heart(pose),
        pose.plumage.breast,
        0.20 * pose.glow * size * size,
        0.12 * size,
    )
}

fn star(t: f32) -> V3 {
    let k = unit(CLOUDS - 0.15, SPLASH, t);
    LANDING + v3(-11.0, 64.0, 14.0) * (1.0 - k.powf(1.06))
}

pub fn falling_star(now: Moment) -> Vec<u8> {
    let t = now.t;
    let at = star(t);
    let eye = LANDING + v3(2.0, 1.3, -40.0) + v3(0.0, 0.0, 5.0 * unit(CLOUDS, CLOSER, t));
    // The camera follows the star, a little below it, until the water is in the picture.
    let to = at - eye;
    let lead = 0.13 * glide(CLOUDS, CLOUDS + 1.2, t);
    let (rest, soft) = (0.0575, 0.055);
    let high = to.y.atan2(to.x.hypot(to.z)) - lead;
    let high = rest + soft * ((high - rest) / soft).exp().ln_1p();
    let turn = to.x.atan2(to.z) * (1.0 - glide(CLOUDS + 0.6, SPLASH, t)) - 0.05;
    let hit = flash(SPLASH, 0.12, t);
    let quake = wander(t * 17.0, 3) * (0.0055 * hit);
    let ahead = v3(turn.sin() * high.cos(), high.sin(), turn.cos() * high.cos());
    let camera = Camera::look_at(eye, eye + ahead + quake, 1150.0, 0.0, now.size);
    let mut world = now.world(camera);
    let out = 1.0 - ramp(SPLASH, SPLASH + 0.25, t);
    let power = 16.0 * out + 60.0 * hit;
    if t < SPLASH + 0.5 {
        world.lamps.push(lamp(at.max_y(0.12), AMBER, power, 0.4));
    }
    let flying = t < SPLASH;
    world
        .batches
        .push(Batch::new(if flying { 40 } else { 0 }, move |i, out| {
            let k = i as f32 / 40.0;
            let (a, b) = (star(t - k * 0.55), star(t - (k + 1.0 / 40.0) * 0.55));
            let fade = (1.0 - k).powi(2);
            out.push(Stroke::link(
                a,
                b,
                0.05 * fade + 0.012,
                [AMBER.map(|c| c * 38.0 * fade); 2],
            ));
            if i == 0 {
                out.push(Stroke::point(a, 0.22, AMBER.map(|c| c * 90.0)));
                out.push(Stroke::point(a, 3.0, AMBER.map(|c| c * 0.30)));
            }
        }));
    // Embers float down behind it.
    for k in 0..16u32 {
        let start = CLOUDS + k as f32 * 0.15;
        world.batches.push(
            Burst {
                at: star(start),
                start,
                spread: 0.15,
                count: 14,
                seed: 900 + k,
                speed: v3(1.0, -7.0, -1.0),
                wild: v3(1.2, 1.2, 1.2),
                gravity: 1.0,
                drag: 1.2,
                life: 1.5,
                radius: 0.022,
                color: AMBER.map(|c| c * 9.0),
                ..Default::default()
            }
            .at(t, 0.03),
        );
    }
    splash(&mut world, t, 1.0, 0.014);
    world.haze.mist = 0.006;
    world.stones = broken(t);
    world.finish.exposure = 2.2;
    world.render()
}

/// The ring of light and the drops.
fn splash(world: &mut World, t: f32, size: f32, drop: f32) {
    for (speed, length, light, life) in [(15.0, 1.7, 1.5, 0.42), (7.0, 0.8, 0.8, 0.55)] {
        world.rings.push(Ring {
            at: LANDING,
            start: SPLASH,
            height: 0.32,
            speed: speed * size,
            length: length * size,
            life,
            light: AMBER.map(|c| c * light),
        });
    }
    for (count, up, wild, seed) in [(260, 7.0, 1.5, 31), (200, 3.0, 2.4, 32)] {
        world.batches.push(
            Burst {
                at: LANDING,
                start: SPLASH,
                spread: 0.04,
                count,
                seed,
                speed: v3(0.0, up, 0.0),
                wild: v3(wild, 1.4, wild),
                life: 1.5,
                radius: drop,
                color: [2.4, 1.3, 0.6],
                ..Default::default()
            }
            .at(t, 0.02),
        );
    }
}

/// The first bird while it wakes up.
fn waking(t: f32) -> Stand {
    let up = settle(13.55, 14.1, t);
    let yaw = 1.05;
    Stand {
        feet: LANDING,
        yaw,
        pitch: lerp(0.62, 0.74, up),
        look: jerk(
            &[
                (0.0, yaw - 0.15),
                (13.6, yaw + 0.10),
                (15.15, yaw - 0.75),
                (15.62, yaw + 1.05),
                (16.05, yaw + 0.55),
                (16.92, yaw + 0.70),
            ],
            0.11,
            t,
        ),
        nod: jerk(
            &[
                (0.0, -0.75),
                (13.45, 0.02),
                (15.15, -0.10),
                (15.62, 0.06),
                (16.05, 0.18),
                (16.72, 0.05),
                (16.95, 0.52),
            ],
            0.16,
            t,
        ),
        tilt: jerk(
            &[(0.0, 0.0), (15.62, 0.30), (16.05, 0.0), (17.12, -0.22)],
            0.12,
            t,
        ),
        fluff: jerk(&[(0.0, 0.95), (15.1, 0.42), (16.95, 0.08)], 0.25, t),
        lid: (1.0 - ramp(13.35, 13.6, t))
            .max(0.55 * (1.0 - ramp(13.9, 14.05, t)))
            .max(blinks(&[13.8, 15.42, 16.0, 16.8], t)),
        beak: flash(CHIRP, 0.09, t).max(0.85 * flash(CHIRP + 0.27, 0.07, t)),
        crouch: (1.0 - up).max(landing(CHIRP, t) * 0.25),
        ..Default::default()
    }
}

pub fn unfolding(now: Moment) -> Vec<u8> {
    let t = now.t;
    let mut pose = waking(t).pose(t);
    pose.grown = unit(UNFOLD, 13.85, t).powf(1.35);
    pose.legs = ramp(0.85, 1.0, pose.grown);
    shake(&mut pose, SHAKE, t);
    // Before it has a body it is a light that breathes on the water.
    let pulse = 1.0 + 0.35 * (t * 6.0).sin() * (1.0 - ramp(UNFOLD, 12.6, t));
    let bare = 1.0 - ramp(UNFOLD + 0.2, 13.4, t);
    pose.glow *= lerp(1.0, 1.35 * pulse, bare);
    let middle = LANDING + v3(0.0, 0.19, 0.0);
    let near = glide(CLOSER, 13.4, t);
    let round = lerp(-0.62, -0.30, glide(CLOSER, REVEAL, t));
    let far = lerp(2.5, 1.34, near) + 0.12 * ramp(SHAKE - 0.1, SHAKE + 0.4, t);
    let eye = middle
        + v3(
            round.sin() * far,
            lerp(0.20, 0.10, near),
            -round.cos() * far,
        )
        + wander(t * 0.35, 8) * 0.012;
    let target = middle + v3(0.0, lerp(0.02, 0.055, near), 0.0) + wander(t * 0.4, 9) * 0.006;
    let camera = Camera::look_at(eye, target, 1900.0, 0.0, now.size);
    let mut world = now.world(camera);
    world.focus = (heart(&pose) - eye).length() - 0.05;
    world.aperture = lerp(16.0, 26.0, near);
    world.haze.mist = 0.004;
    let source = heart(&pose);
    world.batches.push(Batch::new(1, move |_, out| {
        // The naked light.
        for (size, power) in [(0.016, 40.0), (0.05, 5.0)] {
            let k = bare * pulse;
            out.push(Stroke::point(
                source,
                size * (0.6 + 0.4 * k),
                AMBER.map(|c| c * power * k),
            ));
        }
    }));
    splash(&mut world, t, 0.8, 0.0035);
    for (k, start) in [11.25f32, 11.7, 12.1, 12.5, 12.9, 13.3]
        .into_iter()
        .enumerate()
    {
        world.rings.push(Ring {
            light: AMBER.map(|c| c * 0.10),
            ..Ring::touch(LANDING, start, 0.05 + 0.012 * k as f32)
        });
        world.batches.push(
            Burst {
                at: source,
                start,
                spread: 0.45,
                count: 34,
                seed: 70 + k as u32,
                speed: v3(0.0, 0.16, 0.0),
                wild: v3(0.30, 0.26, 0.30),
                gravity: -0.12,
                drag: 1.2,
                life: 1.5,
                radius: 0.0016,
                color: AMBER.map(|c| c * 14.0),
                ..Default::default()
            }
            .at(t, 0.02),
        );
    }
    // Drops and sparks out of the feathers.
    for (seed, color, radius) in [
        (5, [1.2, 0.9, 0.6], 0.0022),
        (6, AMBER.map(|c| c * 9.0), 0.0018),
    ] {
        world.batches.push(
            Burst {
                at: pose.at,
                start: SHAKE + 0.05,
                spread: 0.5,
                count: 130,
                seed,
                speed: v3(0.0, 0.7, 0.0),
                wild: v3(0.85, 0.6, 0.85),
                drag: 1.0,
                life: 0.7,
                radius,
                color,
                ..Default::default()
            }
            .at(t, 0.012),
        );
    }
    for (k, start) in [(0, 15.15), (1, 15.62)] {
        world
            .rings
            .push(Ring::touch(LANDING, start, 0.03 + 0.01 * k as f32));
    }
    world.rings.push(Ring {
        light: AMBER.map(|c| c * 0.25),
        ..Ring::touch(LANDING, CHIRP, 0.08)
    });
    if pose.grown > 0.0 {
        enter(&mut world, pose);
    } else {
        world.lamps.push(carried(&pose));
    }
    world.render()
}

/// The first bird from behind, small in front of the broken moon.
fn seeing(t: f32) -> Stand {
    let yaw = 2.62;
    Stand {
        feet: LANDING,
        yaw,
        look: jerk(
            &[
                (0.0, yaw - 0.45),
                (18.9, yaw + 0.55),
                (19.8, yaw - 1.25),
                (20.9, yaw - 0.35),
            ],
            0.14,
            t,
        ),
        nod: jerk(
            &[(0.0, 0.46), (18.9, 0.12), (19.8, 0.10), (20.9, 0.40)],
            0.14,
            t,
        ),
        tilt: jerk(
            &[(0.0, 0.0), (18.1, 0.26), (18.9, 0.0), (21.4, 0.2)],
            0.14,
            t,
        ),
        fluff: jerk(&[(0.0, 0.08), (18.4, 0.40), (21.9, 0.10)], 0.3, t),
        lid: blinks(&[17.95, 19.85, 21.3], t),
        crouch: 0.75 * ramp(TAKEOFF - 0.28, TAKEOFF - 0.05, t),
        ..Default::default()
    }
}

/// The view that the film comes back to: the whole plain and the moon above it.
pub fn master(size: [usize; 2]) -> Camera {
    let eye = v3(0.0, 5.5, 130.0);
    Camera::look_at(eye, eye + v3(0.0, 0.2, -1.0), 1300.0, 0.0, size)
}

pub fn reveal(now: Moment) -> Vec<u8> {
    let t = now.t;
    let back = glide(18.2, TAKEOFF + 0.9, t);
    let creep = 0.10 * (t - REVEAL);
    let from = LANDING + v3(-0.95 - creep * 0.3, 0.33 + creep * 0.1, 1.62 + creep);
    let to = v3(0.0, 5.5, 130.0);
    // Straight back first, then up.
    let eye = v3(
        lerp(from.x, to.x, back),
        lerp(from.y, to.y, back * back),
        lerp(from.z, to.z, back),
    );
    let ahead = v3(lerp(0.09, 0.0, back), lerp(0.215, 0.2, back), -1.0);
    let camera = Camera::look_at(eye, eye + ahead, 1300.0, 0.0, now.size);
    let mut world = now.world(camera);
    world.stones = broken(t);
    let pose = if t < TAKEOFF {
        seeing(t).pose(t)
    } else {
        leaving(t).pose()
    };
    world.focus = (pose.at - eye).length();
    world.aperture = lerp(1.3, 0.0, ramp(REVEAL + 0.3, REVEAL + 2.0, t));
    enter(&mut world, pose);
    world.rings.push(Ring {
        light: AMBER.map(|c| c * 0.5),
        ..Ring::touch(LANDING, TAKEOFF, 0.12)
    });
    world.render()
}

/// Off to the north-west, low over the water.
fn leaving(t: f32) -> Fly {
    let age = t - TAKEOFF;
    let way = v3(-0.80, 0.0, -0.60);
    let run = 11.0 * age * age / (age + 0.35);
    Fly {
        at: LANDING + way * run + V3::UP * (0.18 + 1.1 * age * (-1.2 * age).exp()),
        velocity: way * 10.0 + V3::UP * 4.0 * (1.0 - 2.4 * age),
        beat: age * 6.0,
        ..Default::default()
    }
}
