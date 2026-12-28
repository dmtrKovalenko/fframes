//! The balance of the film: how loud music and effects are in every scene. The two tables
//! are the faders to reach for when something is too loud or too soft.

use crate::clock::{
    ALL_RISE, ASSEMBLY, BURST, CALL, CAUGHT, CLICK, CLOUDS, COMPLETE, FALL, FALTER, GOLD, HOME, HUSH, IGNITION, LANDED, LEVELS, LIFT,
    PULL, REVEAL, SNAP, SPLASH, STARS, STREAM, TAKEOFF, TAUT, UNFOLD,
};
use crate::dsp::{curve, db};

/// The scenes of the loudness report.
pub const SCENES: [(&str, f32, f32); 26] = [
    ("prompt", 0.0, 5.0),
    ("enter, fall", 5.0, CLOUDS),
    ("falling star", CLOUDS, SPLASH),
    ("splash", SPLASH, UNFOLD),
    ("unfold", UNFOLD, REVEAL),
    ("reveal", REVEAL, TAKEOFF),
    ("flight", TAKEOFF, PULL),
    ("pull", PULL, SNAP),
    ("snap, alone", SNAP, CALL),
    ("the call", CALL, LEVELS[0]),
    ("49, 343", LEVELS[0], LEVELS[2]),
    ("2401 ...", LEVELS[2], COMPLETE),
    ("inhale", COMPLETE, BURST),
    ("burst", BURST, STREAM),
    ("stream", STREAM, TAUT),
    ("taut", TAUT, LIFT),
    ("lift", LIFT, ALL_RISE),
    ("all rise", ALL_RISE, FALTER),
    ("falter", FALTER, CAUGHT),
    ("caught", CAUGHT, ASSEMBLY),
    ("assembly", ASSEMBLY, HUSH),
    ("hush", HUSH, CLICK),
    ("click, gold", CLICK, IGNITION),
    ("ignition", IGNITION, STARS),
    ("stars", STARS, HOME),
    ("home, end", HOME, 120.0),
];

/// Level of the music in dB by film time.
const MUSIC: [(f32, f32); 34] = [
    (0.0, -10.0),
    (FALL, -2.0),
    (CLOUDS, -3.0),
    (SPLASH, -4.0),
    (UNFOLD, -6.0),
    (REVEAL - 1.0, -5.0),
    (REVEAL, 1.0),
    (TAKEOFF - 0.5, 1.0),
    (TAKEOFF + 1.0, -3.0),
    (PULL, -5.0),
    (SNAP, -7.0),
    (SNAP + 0.6, -5.0),
    (CALL, 0.0),
    (LEVELS[1], 2.0),
    (LEVELS[2], -2.0),
    (LEVELS[4], -6.0),
    (COMPLETE, -7.0),
    (BURST - 0.1, -10.0),
    (BURST, -6.6),
    (STREAM - 0.3, -6.6),
    (STREAM + 0.5, -2.5),
    (TAUT, -5.0),
    (LIFT, -7.7),
    (FALTER - 0.1, -8.5),
    (FALTER + 0.4, -6.0),
    (CAUGHT, -3.0),
    (ASSEMBLY, -4.0),
    (HUSH - 0.5, -7.5),
    (HUSH + 0.6, -4.0),
    (GOLD, -5.0),
    (IGNITION, -7.2),
    (STARS + 3.0, -9.0),
    (HOME, -2.5),
    (120.0, -2.5),
];

/// Level of the effects in dB by film time.
const EFFECTS: [(f32, f32); 30] = [
    (0.0, 0.0),
    (FALL, -2.0),
    (CLOUDS, 0.0),
    (SPLASH - 0.05, -3.0),
    (UNFOLD, -3.0),
    (UNFOLD + 1.0, 1.0),
    (SNAP, 0.0),
    (CALL - 0.5, 0.0),
    (CALL, -7.0),
    (LEVELS[1], -7.0),
    (LEVELS[4], -2.5),
    (COMPLETE, -6.0),
    (BURST - 0.05, -5.0),
    (BURST, -1.5),
    (STREAM, 0.5),
    (LIFT - 0.1, 0.0),
    (LIFT, -6.0),
    (ALL_RISE, -8.0),
    (FALTER - 0.1, -8.0),
    (FALTER + 0.2, -4.0),
    (CAUGHT, -2.0),
    (ASSEMBLY, -1.0),
    (HUSH, -1.0),
    (CLICK, 1.0),
    (GOLD, 4.0),
    (IGNITION - 0.05, 2.0),
    (IGNITION, -4.5),
    (STARS, 0.0),
    (LANDED, 0.0),
    (120.0, 0.0),
];

pub fn music(t: f32) -> f32 {
    db(curve(&MUSIC, t))
}

pub fn effects(t: f32) -> f32 {
    db(curve(&EFFECTS, t))
}
