//! The clock of the film. Picture and music read the same constants: 84 beats per minute
//! and seven beats to a bar make a bar exactly five seconds long.

/// Seconds of one beat.
pub const BEAT: f32 = BAR / 7.0;
/// Seconds of one bar.
pub const BAR: f32 = 5.0;
/// Length of the film.
pub const SECONDS: f32 = 91.0;

/// The five wires, bottom to top, are the lines of a treble staff with one sharp:
/// E4 G4 B4 D5 F#5.
pub const WIRE_MIDI: [f32; 5] = [64.0, 67.0, 71.0, 74.0, 78.0];
/// The tune, as the wire of each note.
pub const TUNE: [usize; 7] = [2, 3, 4, 3, 1, 2, 0];

/// The first bird sings alone.
pub const FIRST_SONG: [f32; 2] = [BEAT, BEAT * 3.0];
/// It leaves the wire.
pub const TAKEOFF: f32 = 4.2;
/// The first thread is drawn, then one on every beat.
pub const THREADS: f32 = 3.0 * BAR;
/// The threads spread through the flock.
pub const CASCADE: f32 = 4.0 * BAR;
/// The falcon flies through the flock.
pub const STRIKES: [f32; 2] = [11.0 * BAR, 11.0 * BAR + 6.0 * BEAT];
/// The flock starts to pour into the reeds.
pub const POUR: f32 = 13.0 * BAR;
/// The birds land on the wires, one on every beat, and play the tune.
pub const LANDINGS: f32 = 15.0 * BAR;

/// The second when bird `i` of the tune lands. The last one lets the others wait.
pub fn landing(i: usize) -> f32 {
    if i < 6 {
        LANDINGS + i as f32 * BEAT
    } else {
        LANDINGS + 9.0 * BEAT
    }
}
