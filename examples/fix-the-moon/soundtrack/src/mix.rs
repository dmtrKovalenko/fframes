//! The balance of the film: how loud music and effects are in every scene. The two tables
//! are the faders to reach for when something is too loud or too soft.

use crate::action::{BREATH, RISE, TUMBLE, WAVE};
use crate::clock::{
    ALL_RISE, ASSEMBLY, BLACK, BURST, CALL, CAUGHT, CHIRP, CLICK, CLOUDS, COMPLETE, DIVE, FALL,
    FALTER, GOLD, HOME, HUSH, IGNITION, LANDED, LEVELS, LIFT, NEXT_KEYS, NEXT_PROMPT, PULL,
    REPLY_KEYS, REVEAL, SHAKE, SNAP, SPLASH, STARS, STREAM, TAKEOFF, TAUT, TOUCHES, UNFOLD,
};
use crate::dsp::{curve, db, smooth};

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

/// What is added to everything. More than this only makes the limiter work harder.
const ALL: f32 = 0.8;

/// Level of the music in dB by film time.
const MUSIC: [(f32, f32); 59] = [
    (0.0, -10.0),
    (FALL, -0.7),
    (CLOUDS, -1.8),
    (SPLASH, -3.1),
    (UNFOLD, -4.1),
    (REVEAL - 1.0, -2.6),
    (REVEAL, 2.3),
    (TAKEOFF - 0.5, 2.4),
    (TAKEOFF + 1.0, -2.6),
    (PULL, -3.7),
    (SNAP, -5.7),
    // One player, alone.
    (SNAP + 0.6, 5.0),
    (CALL - 0.3, 5.0),
    // The call belongs to the bird.
    (CALL, -1.7),
    (RISE, -3.0),
    (LEVELS[0], 4.5),
    (LEVELS[1], 5.5),
    (LEVELS[2], 1.7),
    (LEVELS[3], -0.9),
    (LEVELS[4], -4.8),
    (COMPLETE, -8.3),
    (BURST - 0.1, -10.0),
    (BURST, -10.6),
    (STREAM - 0.3, -9.1),
    (STREAM + 0.5, 1.7),
    (TAUT, 1.1),
    (LIFT - 0.3, -8.5),
    (LIFT, -13.2),
    (ALL_RISE - 0.1, -11.8),
    (ALL_RISE, -10.6),
    (FALTER - 0.1, -10.6),
    (FALTER + 0.4, -0.7),
    (CAUGHT, 1.8),
    (CAUGHT + 1.5, 1.4),
    (ASSEMBLY - 0.4, -2.2),
    (ASSEMBLY, -2.0),
    (ASSEMBLY + 0.6, 0.9),
    (HUSH - 0.5, -12.1),
    (HUSH + 0.6, -4.2),
    (GOLD, -3.4),
    (IGNITION, -9.8),
    (IGNITION + 0.3, -9.8),
    (IGNITION + 0.9, -12.0),
    (WAVE, -12.5),
    (WAVE + 0.8, -11.7),
    (STARS, -11.3),
    (STARS + 0.65, -10.2),
    (STARS + 1.1, -8.8),
    // The second verse is far softer: come closer to it.
    (STARS + 1.3, -2.5),
    (STARS + 3.0, -0.8),
    // From here on it is one piano, and it stays near.
    (STARS + 5.5, 0.8),
    (STARS + 7.5, 2.2),
    (HOME, 7.6),
    (LANDED, 7.0),
    (NEXT_PROMPT, 6.5),
    (NEXT_KEYS[0], 6.5),
    (DIVE, 6.0),
    (BLACK, 0.5),
    (120.0, -1.0),
];

/// Level of the effects in dB by film time.
const EFFECTS: [(f32, f32); 52] = [
    (0.0, 3.0),
    (FALL - 0.3, 3.2),
    (FALL, -0.7),
    (CLOUDS, 1.2),
    (SPLASH - 0.05, -2.1),
    (UNFOLD, -1.9),
    (UNFOLD + 1.0, 3.6),
    (REVEAL, 2.9),
    (TAKEOFF, 3.9),
    (PULL - 0.5, 3.8),
    (PULL + 0.5, 1.3),
    (SNAP - 0.02, 1.2),
    (SNAP, -2.0),
    (SNAP + 0.6, 1.2),
    (CALL - 0.5, 0.6),
    (CALL, -1.4),
    (RISE, -1.5),
    (LEVELS[0] - 0.02, -1.0),
    (LEVELS[0], -0.5),
    (LEVELS[1], -0.5),
    (LEVELS[2] - 0.1, -0.9),
    (LEVELS[2], -2.3),
    (LEVELS[4], -1.1),
    (COMPLETE, -4.8),
    (BURST - 0.05, -5.0),
    (BURST, -4.5),
    (STREAM, 2.8),
    (LIFT - 0.1, 2.2),
    (LIFT, -11.3),
    (ALL_RISE - 0.1, -11.2),
    (ALL_RISE, -10.2),
    (FALTER - 0.1, -10.2),
    (FALTER + 0.2, -0.7),
    (CAUGHT, 3.3),
    (ASSEMBLY, 2.3),
    (HUSH, -5.2),
    (HUSH + 0.6, -2.2),
    (CLICK, 0.0),
    (GOLD, 5.6),
    (IGNITION - 0.05, 2.6),
    (IGNITION, -9.6),
    (STARS, -2.9),
    (HOME - 0.1, 2.9),
    (HOME + 0.3, 14.0),
    (LANDED - 0.9, 13.0),
    (LANDED - 0.3, 9.0),
    (LANDED, 10.0),
    (NEXT_PROMPT + 0.1, 10.0),
    (NEXT_PROMPT + 0.3, 5.5),
    (DIVE, 4.0),
    (BLACK, 0.0),
    (120.0, 0.0),
];

/// Small sounds that carry the story. The music makes room for them: from when, to when,
/// and by how many dB.
const ROOM: [(f32, f32, f32); 10] = [
    (SHAKE, SHAKE + 0.7, -4.0),
    (CHIRP, CHIRP + 0.95, -8.0),
    (TAKEOFF, TAKEOFF + 0.8, -5.0),
    (TOUCHES[0], TOUCHES[5], -2.0),
    (RISE, LEVELS[0] - 0.1, -4.0),
    (LEVELS[1], LEVELS[1] + 2.2, -2.5),
    (CAUGHT + 0.3, CAUGHT + 1.65, -2.5),
    (HOME, LANDED + 0.3, -2.0),
    (REPLY_KEYS[0], REPLY_KEYS[4], -3.0),
    (NEXT_KEYS[0], DIVE, -4.5),
];

/// The tree holds its breath before all birds take off: the sound is drawn inwards, with all
/// its echoes, and for a moment nothing is left. The moon does the same, for a blink, before
/// it lights up, and so do the strings before the thread snaps.
pub fn breath(t: f32) -> f32 {
    let held = |end: f32, points: &[(f32, f32)]| {
        let deep = points.last().map_or(0.0, |p| p.1);
        if t < end - 0.012 {
            curve(points, t)
        } else {
            deep * smooth(end, end - 0.012, t)
        }
    };
    let tree = [
        (BREATH.0 - 0.05, 0.0),
        (BREATH.0 + 0.2, -7.0),
        (BREATH.0 + 0.45, -24.0),
        (BREATH.1 - 0.05, -46.0),
    ];
    let moon = [
        (IGNITION - 0.24, 0.0),
        (IGNITION - 0.14, -8.0),
        (IGNITION - 0.05, -26.0),
    ];
    let thread = [(SNAP - 0.18, 0.0), (SNAP - 0.05, -11.0)];
    db(held(BURST, &tree) + held(IGNITION, &moon) + held(SNAP, &thread))
}

/// After the snap nothing is left, not even an echo, until something falls onto the water.
pub fn hole(t: f32) -> f32 {
    db(-20.0 * smooth(SNAP + 0.1, SNAP + 0.42, t) * smooth(TUMBLE - 0.004, TUMBLE - 0.03, t))
}

/// The last echo goes out before the film does.
pub fn curtain(t: f32) -> f32 {
    smooth(119.95, 118.0, t)
}

pub fn music(t: f32) -> f32 {
    let room = ROOM
        .iter()
        .map(|(from, to, depth)| depth * smooth(from - 0.2, *from, t) * smooth(to + 0.6, *to, t));
    db(ALL + curve(&MUSIC, t) + room.sum::<f32>())
}

pub fn effects(t: f32) -> f32 {
    db(ALL + curve(&EFFECTS, t))
}
