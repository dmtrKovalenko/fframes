//! Five telephone wires. They hang between two poles, and they swing when a bird sings.

use std::f32::consts::{PI, TAU};

use crate::{
    math::{V3, v3},
    score::{FIRST_SONG, TAKEOFF, TUNE, landing},
};

/// The pole at the left. The next one is out of the picture.
pub const POLE: f32 = -1.32;
const NEXT_POLE: f32 = 38.0;
/// Height of the lowest wire on the pole, and the distance between two wires.
pub const LOWEST: f32 = 8.0;
pub const GAP: f32 = 0.2;

/// Where bird `i` of the tune sits along the wires.
pub fn seat(i: usize) -> f32 {
    -0.80 + 0.385 * i as f32
}

/// The swing of a wire at `x`: every landing and every note plucks it.
fn swing(wire: usize, x: f32, t: f32) -> f32 {
    let pluck = |at: f32, by: usize, strength: f32| {
        let age = t - at;
        if TUNE[by] != wire || age <= 0.0 || age > 6.0 {
            return 0.0;
        }
        let distance = (x - seat(by)).abs();
        // The wave leaves the bird and dies on its way.
        let phase = age * 5.2 - distance * 0.55;
        if phase < 0.0 {
            return 0.0;
        }
        -strength * (-age * 1.35).exp() * (-distance * 0.5).exp() * (phase * TAU / 1.9).sin()
    };
    let mut y = pluck(TAKEOFF, 6, 0.030);
    for at in FIRST_SONG {
        y += pluck(at, 6, 0.006);
    }
    for i in 0..TUNE.len() {
        y += pluck(landing(i), i, 0.026);
    }
    y
}

/// The height of a wire at `x`.
pub fn height(wire: usize, x: f32, t: f32) -> f32 {
    let u = (x - POLE) / (NEXT_POLE - POLE);
    // A breath of wind.
    let wind = 0.004 * (t * 0.9 + wire as f32 * 0.7).sin() * (u * PI * 9.0).sin().abs();
    LOWEST + GAP * wire as f32 - 3.6 * u * (1.0 - u) * 0.9 + wind + swing(wire, x, t)
}

/// Where bird `i` of the tune sits.
pub fn perch(i: usize, t: f32) -> V3 {
    let x = seat(i);
    v3(x, height(TUNE[i], x, t), 0.0)
}
