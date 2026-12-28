//! Piece after piece finds its place, on every beat.

use crate::{
    clock::{ASSEMBLY, HUSH, LOCKS, lock},
    crowd::Crowd,
    light::{
        camera::{Camera, travel},
        scene::{Batch, World},
        stroke::Stroke,
    },
    math::{V3, direction, flash, glide, hash, lerp, ramp, unit, v3, wander},
    moon::{MOON, RADIUS, wound},
    plan::PIECES,
    stage::{MOON_AT, Moment},
};

/// The cuts.
pub const NEAR: f32 = lock(4);
pub const GAP: f32 = lock(9);

/// Everything on the moon jumps when a stone falls into its place.
fn quake(t: f32) -> V3 {
    let mut sum = V3::ZERO;
    for i in 0..LOCKS {
        let k = flash(lock(i), 0.10, t);
        if k > 0.01 {
            sum += direction(i as u32 + 31) * (k * ((t - lock(i)) * 58.0).cos());
        }
    }
    sum
}

/// Dust that the closing cracks blow out, and sparks of the old light.
pub fn dust(world: &mut World<'_>, t: f32) {
    const LIFE: f32 = 1.9;
    let moon = crate::plan::moon_frame(t);
    for (i, piece) in PIECES.iter().enumerate() {
        let age = t - piece.lock;
        if piece.lock <= 0.0 || !(0.0..LIFE).contains(&age) {
            continue;
        }
        let stone = &MOON.stones[piece.stone];
        let edges: Vec<V3> = stone
            .at
            .iter()
            .step_by(3)
            .filter(|p| {
                let r = p.length();
                r > RADIUS - 2.0 && MOON.skin.crack(**p * (1.0 / r)) < 0.8
            })
            .copied()
            .collect();
        if edges.is_empty() {
            continue;
        }
        // The small ones around the last gap only puff.
        let size = ramp(1.0, 5.0, stone.ring as f32) * 0.85 + 0.15;
        let count = (stone.reach * 34.0 * size) as usize;
        world.batches.push(Batch::new(count, move |n, out| {
            let id = (n + i * 9001) as u32;
            let local = edges[(hash(id) * edges.len() as f32) as usize];
            let up = local.normalize();
            let life = LIFE * lerp(0.35, 1.0, hash(id ^ 1));
            if age > life {
                return;
            }
            let spark = hash(id ^ 2) < 0.30;
            let drag = if spark { 1.6 } else { 3.2 };
            let speed = (up * lerp(2.0, if spark { 26.0 } else { 17.0 }, hash(id ^ 3).powi(2))
                + direction(id ^ 4) * lerp(1.0, 5.0, hash(id ^ 5)))
                * size;
            let way =
                |age: f32| MOON_AT + moon.out(local + speed * ((1.0 - (-drag * age).exp()) / drag));
            let left = 1.0 - ramp(0.25, 1.0, age / life);
            if spark {
                out.push(Stroke::line(
                    way((age - 0.02).max(0.0)),
                    way(age),
                    0.035 * size,
                    [0.9, 1.6, 2.6].map(|c| c * left * hash(id ^ (t * 24.0) as u32)),
                ));
            } else {
                out.push(Stroke::point(
                    way(age),
                    (0.5 + 2.6 * age) * size,
                    [0.016, 0.022, 0.028].map(|c| c * left * size),
                ));
            }
        }));
    }
}

/// From below: they come from all sides, over our head.
pub fn under(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(ASSEMBLY, NEAR, t);
    let path = |t: f32| {
        let k = (t - ASSEMBLY) / (NEAR - ASSEMBLY);
        v3(
            lerp(-44.0, 10.0, k),
            lerp(9.0, 19.0, k),
            lerp(-14.0, -20.0, k),
        )
    };
    let eye = path(t);
    let target = MOON_AT + v3(lerp(6.0, -2.0, k), -10.0, 0.0);
    let camera = Camera::look_at(eye, target, 800.0, lerp(-0.10, 0.06, k), now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.pan = travel(t, path);
    crowd.power = 0.5;
    crowd.lamps = 0.55;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    dust(&mut world, t);
    world.finish.exposure = 1.5;
    world.render()
}

/// On the crust: stones as large as houses fall in right in front of us.
pub fn slam(now: Moment) -> Vec<u8> {
    let t = now.t;
    let k = unit(NEAR, GAP, t);
    let eye = v3(-51.0, 97.0, -84.0) + v3(5.0, -3.0, 2.0) * k + quake(t) * 0.28;
    let target = v3(-8.0, lerp(97.0, 92.0, k), -82.0);
    let camera = Camera::look_at(eye, target, 900.0, 0.05, now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.power = 0.5;
    crowd.lamps = 0.45;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    dust(&mut world, t);
    world.finish.exposure = 1.6;
    world.render()
}

/// The gap closes, until only the place of one pebble is left.
pub fn gap(now: Moment) -> Vec<u8> {
    let t = now.t;
    let glides = |t: f32| glide(GAP - 1.0, HUSH + 0.4, t);
    let k = glides(t);
    let out = wound();
    let at = MOON_AT + out * RADIUS;
    let far = |k: f32| lerp(58.0, 13.0, k);
    let side = V3::UP.cross(out).normalize();
    let path = |t: f32| {
        let k = glides(t);
        let from = out + side * lerp(-0.42, -0.10, k) + V3::UP * lerp(-0.25, 0.05, k);
        at + from.normalize() * far(k)
    };
    let eye = path(t) + quake(t) * (0.16 * ramp(8.0, 40.0, far(k))) + wander(t * 0.5, 161) * 0.15;
    let camera = Camera::look_at(eye, at, 1080.0, lerp(0.16, 0.0, k), now.size);
    let mut world = now.world(camera);
    let mut crowd = Crowd::new(t, 1.0);
    crowd.pan = travel(t, path);
    crowd.power = 0.5;
    crowd.lamps = 0.45;
    world.stones.clone_from(&crowd.now.placed);
    crowd.enter(&mut world);
    dust(&mut world, t);
    super::last::leak(&mut world, t);
    world.finish.exposure = 1.6;
    world.render()
}
