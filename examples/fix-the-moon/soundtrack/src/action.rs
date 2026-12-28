//! Small moments of the picture that lie between the cues of the clock and have a sound.
//! They are the numbers of the shots; when a shot changes, change them here.

use crate::clock::{
    BEAT, BURST, CAUGHT, CHIRP, COMPLETE, FALTER, IGNITION, SNAP, TAKEOFF, TOUCHES,
};

/// The beak opens a second time.
pub const CHIRP_AGAIN: f32 = CHIRP + 0.27;
/// One foot, and the other, while the bird looks around for the first time.
pub const STEPS: [f32; 4] = [13.66, 13.93, 15.15, 15.62];
/// The cut to the bird over the water. Its wings are down whenever it touches the water, and
/// beat three times from touch to touch.
pub const LOW: f32 = TAKEOFF + 0.95;
pub const LOW_PACE: f32 = 3.0 / BEAT;
/// The middle of a downstroke of that flight.
pub const LOW_STROKE: f32 = TOUCHES[0] - 0.25 / LOW_PACE;
/// Wing beats per second while it pulls.
pub const PULL_PACE: f32 = 7.3;
/// The bird falls onto the water, below the picture. Then we see it close, and it shakes itself.
pub const TUMBLE: f32 = SNAP + 0.83;
pub const SHAKEN: f32 = 33.95;
/// It has an idea.
pub const IDEA: f32 = 34.66;
/// The light that a note of the call sends out lands this much later.
pub const LANDS: f32 = 0.55;
/// The picture cuts to the tree while the seven leave the water, one after the other.
pub const RISE: f32 = 39.375;
pub const fn lift(i: usize) -> f32 {
    RISE - 0.12 + 0.035 * i as f32
}
/// The dice of the picture.
fn dice(seed: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x = (x ^ (x >> 15)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    ((x ^ (x >> 16)) >> 8) as f32 / 16_777_216.0
}
/// Every bird calls its seven one after the other. This long after the beat of their level
/// they leave it. `parent` is its number in the level before.
pub fn births(parent: usize) -> [f32; 7] {
    let late = 0.35 * dice(parent as u32 ^ 0x4243);
    let mut all: [f32; 7] =
        std::array::from_fn(|i| late + 0.55 * dice((7 * parent + i) as u32 ^ 0x4242));
    all.sort_by(f32::total_cmp);
    all
}
/// The wave of light that has started at the root when the tree was complete is at the
/// highest twig. Then the tree holds its breath.
pub const TOP: f32 = COMPLETE + 1.075;
pub const BREATH: (f32, f32) = (BURST - 0.75, BURST - 0.05);
/// The swarm shows the plan: the pieces light up one after the other.
pub const PLAN: (f32, f32) = (57.9, 59.6);
/// The others come to the thread, and the first bird can not believe it.
pub const HELP: (f32, f32) = (62.92, 63.67);
pub const DISBELIEF: [f32; 2] = [63.05, 63.4];
/// The wings of the lost bird give up.
pub const SLIP: f32 = FALTER + 0.24;
/// Three threads reach it.
pub const THREADS: [f32; 3] = [CAUGHT - 0.13, CAUGHT - 0.065, CAUGHT];
/// The tired bird stops for a moment on its way up with the last pebble.
pub const REST: (f32, f32) = (87.22, 87.53);
/// Light leaks out of the last gap from here on, until the pebble closes it.
pub const LEAK: f32 = 81.6;
/// The pebble touches the edge, turns, and slides in.
pub const TURNS: (f32, f32) = (89.58, 89.72);
pub const SLIDES: (f32, f32) = (89.72, 89.965);
/// The wave of the ignition reaches the listener.
pub const WAVE: f32 = IGNITION + 1.7;
/// On its way home the bird glides for a moment.
pub const GLIDES: (f32, f32) = (105.75, 106.15);
/// It is pleased with its answer, and then flutters back to the start of the line.
pub const HAPPY: f32 = 110.35;
pub const BACK: (f32, f32) = (110.92, 111.2);
/// The missing note comes this much after the click, so that nothing covers the click.
pub const AFTER: f32 = 0.085;
