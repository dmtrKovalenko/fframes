//! How a small bird moves: quick turns of the head, breath, blinks, and wings that beat.

use std::f32::consts::{PI, TAU};

use crate::{
    bird::{Plumage, Pose, STAND, Wings},
    light::camera::SHUTTER,
    math::{Frame3, V3, flash, lerp, ramp, ring, settle, unit, v3, wave_noise},
};

/// A direction on the map: 0 looks to the right of the picture (east), a quarter turn
/// looks north into the picture.
pub fn heading(yaw: f32, pitch: f32, roll: f32) -> Frame3 {
    let ahead = v3(pitch.cos(), pitch.sin(), 0.0).turn(V3::UP, yaw);
    Frame3::facing(ahead, V3::UP).turn(ahead, roll)
}

pub const NORTH: f32 = PI / 2.0;
pub const WEST: f32 = PI;
pub const SOUTH: f32 = -PI / 2.0;

/// The yaw of a direction in the world.
pub fn yaw_of(d: V3) -> f32 {
    (-d.z).atan2(d.x)
}

/// Birds hold still and then turn at once. Stays at each value until the next key and
/// moves there within `quick` seconds.
pub fn jerk(keys: &[(f32, f32)], quick: f32, t: f32) -> f32 {
    let mut value = keys[0].1;
    for pair in keys.windows(2) {
        let ((_, _), (at, next)) = (pair[0], pair[1]);
        let k = settle(at, at + quick, t);
        value = lerp(value, next, k);
    }
    value
}

/// How far the eye is closed when it blinks at these times.
pub fn blinks(times: &[f32], t: f32) -> f32 {
    times
        .iter()
        .map(|at| 1.0 - unit(0.045, 0.11, (t - at).abs()))
        .fold(0.0, f32::max)
}

/// What a standing bird does.
#[derive(Clone, Copy, Debug)]
pub struct Stand {
    /// Where its feet are.
    pub feet: V3,
    pub scale: f32,
    pub yaw: f32,
    /// How far it holds the body up.
    pub pitch: f32,
    /// The head against the world.
    pub look: f32,
    pub nod: f32,
    pub tilt: f32,
    pub fluff: f32,
    pub lid: f32,
    pub beak: f32,
    pub glow: f32,
    /// 0 standing, 1 crouched.
    pub crouch: f32,
    pub plumage: Plumage,
    pub seed: u32,
}

impl Default for Stand {
    fn default() -> Self {
        Self {
            feet: V3::ZERO,
            scale: 0.5,
            yaw: 0.0,
            pitch: 0.72,
            look: 0.0,
            nod: 0.05,
            tilt: 0.0,
            fluff: 0.45,
            lid: 0.0,
            beak: 0.0,
            glow: 1.0,
            crouch: 0.0,
            plumage: Plumage::first(),
            seed: 0,
        }
    }
}

impl Stand {
    pub fn pose(&self, t: f32) -> Pose {
        let breath = (t * TAU * 0.55 + self.seed as f32).sin();
        let sway = wave_noise(t * 0.7, self.seed + 3) * 0.02;
        let height = STAND * lerp(1.0, 0.72, self.crouch) + 0.006 * breath;
        Pose {
            at: self.feet + V3::UP * (height * self.scale),
            scale: self.scale,
            body: heading(
                self.yaw + sway,
                self.pitch + 0.012 * breath - 0.35 * self.crouch,
                sway * 0.5,
            ),
            head: heading(self.look, self.nod, self.tilt),
            fluff: (self.fluff + 0.05 * breath).clamp(0.0, 1.0),
            beak: self.beak,
            lid: self.lid,
            glow: self.glow * (1.0 + 0.06 * breath),
            tail: 0.05 + 0.04 * breath,
            fan: 0.02,
            plumage: self.plumage,
            ..Default::default()
        }
    }
}

/// What a flying bird does.
#[derive(Clone, Copy, Debug)]
pub struct Fly {
    pub at: V3,
    pub scale: f32,
    /// Where it flies, not a unit vector.
    pub velocity: V3,
    /// Bank to the right.
    pub roll: f32,
    /// Added to the climb of its path.
    pub pitch: f32,
    /// The wing beat in turns: whole numbers are the middle of the upstroke.
    pub beat: f32,
    /// How many beats there are in a second. It only blurs the wings.
    pub rate: f32,
    /// How far the wings swing. 0 glides.
    pub power: f32,
    /// How far the wings are spread at all.
    pub open: f32,
    pub glow: f32,
    pub fan: f32,
    /// The head against the path: yaw and pitch.
    pub look: [f32; 2],
    pub legs: f32,
    pub plumage: Plumage,
}

impl Default for Fly {
    fn default() -> Self {
        Self {
            at: V3::ZERO,
            scale: 0.5,
            velocity: v3(1.0, 0.0, 0.0),
            roll: 0.0,
            pitch: 0.0,
            beat: 0.0,
            rate: 0.0,
            power: 1.0,
            open: 1.0,
            glow: 1.0,
            fan: 0.25,
            look: [0.0; 2],
            legs: 0.0,
            plumage: Plumage::first(),
        }
    }
}

impl Fly {
    pub fn pose(&self) -> Pose {
        let (s, c) = (self.beat * TAU).sin_cos();
        let wings = |beat: f32| {
            let (s, c) = (beat * TAU).sin_cos();
            let (down, up) = ((-c).max(0.0) * self.power, c.max(0.0) * self.power);
            Wings {
                open: self.open * (1.0 - 0.34 * up),
                flap: 0.14 + 0.92 * self.power * s,
                bend: 0.12 + 0.22 * down - 0.80 * up,
                twist: 0.42 * down - 0.30 * up,
                load: 0.25 + 0.9 * down - 0.5 * up,
            }
        };
        let v = self.velocity;
        let yaw = yaw_of(v);
        let climb = v.y.atan2(v.x.hypot(v.z)) + self.pitch;
        // The body rises on the downstroke and sinks on the upstroke.
        let bob = -0.045 * self.power * c * self.scale;
        Pose {
            at: self.at + V3::UP * bob,
            scale: self.scale,
            body: heading(yaw, climb + 0.10 + 0.05 * self.power * s, self.roll),
            head: heading(
                yaw + self.look[0],
                climb * 0.5 + self.look[1],
                self.roll * 0.35,
            ),
            neck: 1.0,
            wings: [-0.5, 0.0, 0.5].map(|k| wings(self.beat + k * self.rate * SHUTTER)),
            fan: self.fan,
            tail: 0.04 - 0.05 * self.power * s,
            fluff: 0.12,
            legs: self.legs,
            glow: self.glow,
            plumage: self.plumage,
            ..Default::default()
        }
    }
}

/// Shakes a pose the way a bird shakes water out of its feathers.
pub fn shake(pose: &mut Pose, start: f32, t: f32) {
    let k = ramp(start, start + 0.10, t) * (1.0 - ramp(start + 0.55, start + 0.95, t));
    if k <= 0.0 {
        return;
    }
    let swing = (t * TAU * 9.5).sin() * k;
    pose.body = pose.body.turn(pose.body.x, swing * 0.30);
    pose.head = pose.head.turn(pose.head.x, -swing * 0.55);
    pose.fluff = lerp(pose.fluff, 1.0, k);
    pose.lid = pose.lid.max(k);
    pose.fan = lerp(pose.fan, 0.5, k);
    pose.tail += swing * 0.12;
    // The wings hang a little out of the coat.
    for wings in &mut pose.wings {
        wings.open = wings.open.max(0.10 * k * (1.0 + swing.abs()));
    }
}

/// The body gives way when it lands.
pub fn landing(at: f32, t: f32) -> f32 {
    flash(at, 0.10, t) * 0.8 + 0.25 * ring(at, 4.0, 0.12, t).max(0.0)
}

/// A pose between two others.
pub fn between(a: &Pose, b: &Pose, k: f32) -> Pose {
    let f = |a: f32, b: f32| lerp(a, b, k);
    Pose {
        at: a.at.lerp(b.at, k),
        way: a.way.lerp(b.way, k),
        scale: f(a.scale, b.scale),
        body: a.body.blend(&b.body, k),
        head: a.head.blend(&b.head, k),
        neck: f(a.neck, b.neck),
        wings: std::array::from_fn(|i| a.wings[i].toward(&b.wings[i], k)),
        fan: f(a.fan, b.fan),
        tail: f(a.tail, b.tail),
        fluff: f(a.fluff, b.fluff),
        beak: f(a.beak, b.beak),
        lid: f(a.lid, b.lid),
        legs: f(a.legs, b.legs),
        glow: f(a.glow, b.glow),
        grown: f(a.grown, b.grown),
        solid: f(a.solid, b.solid),
        plumage: a.plumage,
    }
}
