//! The clock that picture and sound share. Every cut, key press and falling stone reads
//! its time from here, so the two can not drift apart.
//!
//! 96 bpm in 4/4: a beat is 0.625 s and a bar is 2.5 s.

pub const BEAT: f32 = 0.625;
pub const BAR: f32 = 4.0 * BEAT;
pub const SECONDS: f32 = 48.0 * BAR; // 120 s

/// The start of a bar, counted from 0.
pub const fn bar(n: f32) -> f32 {
    n * BAR
}

// ---- 0: the prompt -------------------------------------------------------------------

/// The `>` and the block cursor appear on black.
pub const PROMPT: f32 = 0.35;
pub const REQUEST: &str = "fix the moon";
/// One key press per character of [`REQUEST`].
pub const REQUEST_KEYS: [f32; 12] = [
    1.55, 1.71, 1.84, 2.20, 2.41, 2.52, 2.66, 3.05, 3.24, 3.38, 3.61, 3.80,
];
pub const REQUEST_ENTER: f32 = bar(2.0); // 5.0
/// The cursor shivers, tears itself off the line and falls through the dark.
pub const FALL: f32 = 5.625;
/// It falls out of the bottom of a cloud layer.
pub const CLOUDS: f32 = bar(3.0); // 7.5
/// It touches a flooded, perfectly still plain. A ring of light runs over the water.
pub const SPLASH: f32 = bar(4.0); // 10.0

// ---- 1: one agent --------------------------------------------------------------------

/// The spark unfolds, feather by feather, into a small round bird with a glowing breast.
pub const UNFOLD: f32 = bar(4.5); // 11.25
/// It shakes its feathers out.
pub const SHAKE: f32 = bar(5.75); // 14.375
/// A short, questioning chirp.
pub const CHIRP: f32 = bar(6.5); // 16.25
/// Wide: the moon lies shattered across the plain, in pieces as high as cathedrals.
pub const REVEAL: f32 = bar(7.0); // 17.5
/// It flies off, low over the water.
pub const TAKEOFF: f32 = bar(9.0); // 22.5
/// Its wing tips touch the water, a ring of light each time.
pub const TOUCHES: [f32; 6] = [23.75, 24.375, 25.0, 25.625, 26.25, 26.5625];
/// It ties a thread of light to one of the pieces.
pub const TIE: f32 = bar(11.0); // 27.5
/// It pulls with everything it has, and the stone groans.
pub const PULL: f32 = bar(11.5); // 28.75
/// The thread snaps and the bird tumbles onto the water.
pub const SNAP: f32 = bar(13.0); // 32.5

// ---- 2: seven, and seven, and seven --------------------------------------------------

/// It sings seven notes, one per beat. Each note lights a new bird.
pub const CALL: f32 = bar(14.0); // 35.0
/// The bird that answers note `i` of the call, `i < 7`.
pub const fn answer(i: usize) -> f32 {
    CALL + i as f32 * BEAT
}
/// Every bird calls seven more. The threads between them grow into a tree of light:
/// 49, 343, 2,401, 16,807 and 117,649 birds, one level per bar.
pub const LEVELS: [f32; 5] = [bar(16.0), bar(17.0), bar(18.0), bar(19.0), bar(20.0)]; // 40 .. 50
/// The tree is complete. Everything holds its breath.
pub const COMPLETE: f32 = bar(21.25); // 53.125
/// 117,649 leaves take off at once.
pub const BURST: f32 = bar(22.0); // 55.0

// ---- 3: the work ---------------------------------------------------------------------

/// Inside the stream, wing to wing.
pub const STREAM: f32 = bar(24.0); // 60.0
/// All threads go taut, then the largest piece breaks out of the water.
pub const TAUT: f32 = bar(25.5); // 63.75
pub const LIFT: f32 = bar(26.0); // 65.0
/// All the others follow.
pub const ALL_RISE: f32 = bar(28.0); // 70.0
/// One bird loses its light and its thread, and its neighbours take the thread.
pub const FALTER: f32 = bar(28.5); // 71.25
pub const CAUGHT: f32 = bar(29.0); // 72.5
/// In the sky the pieces find their places. One large piece locks on every beat from
/// here, 14 of them.
pub const ASSEMBLY: f32 = bar(30.0); // 75.0
pub const fn lock(i: usize) -> f32 {
    ASSEMBLY + BEAT * (1.0 + i as f32)
}
pub const LOCKS: usize = 14; // the last at 84.375
/// One small gap is left. Silence, a heartbeat. The first bird carries the last pebble up.
pub const HUSH: f32 = bar(34.0); // 85.0
/// It fits.
pub const CLICK: f32 = bar(36.0); // 90.0

// ---- 4: the light --------------------------------------------------------------------

/// Gold runs through the cracks, from the last piece around the whole moon.
pub const GOLD: f32 = bar(36.25); // 90.625
/// The moon lights up. A wave of light runs over the plain and blows the clouds away.
pub const IGNITION: f32 = bar(37.0); // 92.5
/// The birds rise and become the stars, one by one.
pub const STARS: f32 = bar(38.5); // 96.25
/// Alone under the moon, the first bird comes down and lands on the line of text.
pub const HOME: f32 = bar(42.0); // 105.0
pub const LANDED: f32 = bar(43.0); // 107.5

pub const REPLY: &str = "done.";
pub const REPLY_KEYS: [f32; 5] = [108.15, 108.31, 108.44, 108.62, 109.05];
pub const NEXT: &str = "nice. now the sun";
/// The person answers. The bird is the cursor: it hops along with every key.
pub const NEXT_PROMPT: f32 = 110.9;
pub const NEXT_KEYS: [f32; 17] = [
    111.25, 111.40, 111.52, 111.67, 111.90, 112.45, 112.62, 112.74, 112.90, 113.02, 113.14, 113.27,
    113.38, 113.50, 113.74, 113.88, 114.02,
];
pub const NEXT_ENTER: f32 = bar(46.0); // 115.0
/// "Wait, the sun?"
pub const DOUBLE_TAKE: f32 = 115.5;
/// It sighs, and dives out of the picture.
pub const DIVE: f32 = 116.45;
/// Cut to black. One small line of text, and the last of the reverb.
pub const BLACK: f32 = bar(46.75); // 116.875
