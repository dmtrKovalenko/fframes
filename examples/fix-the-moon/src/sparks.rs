//! Small things that fly apart: embers, drops of water, dust. Every one is a formula of
//! the time, nothing is stored between frames.

use crate::{
    light::{scene::Batch, stroke::Stroke},
    math::{V3, bell, hash, lerp, ramp, v3},
};

/// A burst of small things.
#[derive(Clone, Copy, Debug)]
pub struct Burst {
    pub at: V3,
    pub start: f32,
    /// They leave one after the other within this time.
    pub spread: f32,
    pub count: usize,
    pub seed: u32,
    /// The mean velocity, and how much every one differs from it.
    pub speed: V3,
    pub wild: V3,
    /// Down, meters per square second, and how much the air slows them per second.
    pub gravity: f32,
    pub drag: f32,
    pub life: f32,
    pub radius: f32,
    pub color: [f32; 3],
    /// Falls back into the water and is gone.
    pub sinks: bool,
}

impl Default for Burst {
    fn default() -> Self {
        Self {
            at: V3::ZERO,
            start: 0.0,
            spread: 0.0,
            count: 100,
            seed: 1,
            speed: V3::ZERO,
            wild: v3(1.0, 1.0, 1.0),
            gravity: 9.8,
            drag: 0.4,
            life: 1.0,
            radius: 0.004,
            color: [1.0; 3],
            sinks: true,
        }
    }
}

impl Burst {
    fn place(&self, v: V3, age: f32) -> V3 {
        // Gravity and drag have a closed form.
        let k = self.drag.max(1e-3);
        let slow = (1.0 - (-k * age).exp()) / k;
        let fall = self.gravity * (age - slow) / k;
        self.at + v * slow - V3::UP * fall
    }

    /// Everything in the air at the time `t`. The light streaks over `shutter` seconds.
    pub fn at<'a>(self, t: f32, shutter: f32) -> Batch<'a> {
        let alive = t > self.start && t < self.start + self.spread + self.life * 1.6;
        Batch::new(if alive { self.count } else { 0 }, move |i, out| {
            out.extend(self.one(i, t, shutter));
        })
    }

    /// Number `i` of them, while it is in the air.
    pub fn one(&self, i: usize, t: f32, shutter: f32) -> Option<Stroke> {
        let id = self.seed.wrapping_mul(7919) ^ i as u32;
        let age = t - self.start - self.spread * hash(id ^ 0x11);
        let life = self.life * lerp(0.4, 1.6, hash(id ^ 0x12));
        if age <= 0.0 || age > life {
            return None;
        }
        let v = self.speed * lerp(0.6, 1.25, hash(id ^ 0x16))
            + self
                .wild
                .times(v3(bell(id ^ 0x13), bell(id ^ 0x14), bell(id ^ 0x15)));
        let now = self.place(v, age);
        if self.sinks && now.y < 0.0 {
            return None;
        }
        let before = self.place(v, (age - shutter).max(0.0));
        let size = lerp(0.5, 1.5, hash(id ^ 0x17));
        let light = size * (1.0 - ramp(0.55, 1.0, age / life));
        let flicker = 0.8 + 0.4 * hash(id ^ (t * 30.0) as u32);
        Some(Stroke::line(
            before,
            now,
            self.radius * size,
            self.color.map(|c| c * light * flicker),
        ))
    }
}
