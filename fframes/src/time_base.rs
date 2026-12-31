//! The time base of a video, and the rule that converts seconds to frames.
//!
//! All code that converts seconds to a frame index or to a frame count calls
//! [`seconds_to_frames`]. Thus a time is the same frame in all of these: a duration,
//! the audio timeline, a clip, a scene overlap and the command line.

/// A positive, reduced number of frames per second for direct encoding.
///
/// Use the source's ratio, such as `30000/1001`, to time a sequence of frames by
/// index. This clock is independent of the integer rate of [`crate::Video`].
///
/// ```rust
/// use fframes::FrameRate;
///
/// let rate = FrameRate::new(30_000, 1_001).unwrap();
/// assert_eq!(rate.seconds_at(30_000), 1_001.0);
/// assert_eq!(rate.sample_at(30_000, 48_000), 48_048_000);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameRate {
    numerator: i32,
    denominator: i32,
}

impl FrameRate {
    /// Returns `None` if either part is zero or negative.
    pub fn new(numerator: i32, denominator: i32) -> Option<Self> {
        if numerator <= 0 || denominator <= 0 {
            return None;
        }
        let divisor = num::integer::gcd(numerator, denominator);
        Some(Self {
            numerator: numerator / divisor,
            denominator: denominator / divisor,
        })
    }

    /// Number of frames in [`Self::denominator`] seconds.
    pub fn numerator(self) -> i32 {
        self.numerator
    }

    /// Number of seconds for [`Self::numerator`] frames.
    pub fn denominator(self) -> i32 {
        self.denominator
    }

    /// The start of `frame` in seconds, computed from its absolute index.
    pub fn seconds_at(self, frame: usize) -> f64 {
        frame as f64 * f64::from(self.denominator) / f64::from(self.numerator)
    }

    /// The number of complete audio samples before `frame`, rounded down as in
    /// [`crate::AudioTimelineSamples`] and saturated at [`usize::MAX`].
    ///
    /// Use `sample_at(start, hz)..sample_at(end, hz)` for each span. At 30000/1001 fps
    /// and 48 kHz each frame spans either 1601 or 1602 samples.
    pub fn sample_at(self, frame: usize, sample_rate: usize) -> usize {
        let ticks = frame as u128 * self.denominator as u128;
        let samples = ticks.saturating_mul(sample_rate as u128) / self.numerator as u128;
        usize::try_from(samples).unwrap_or(usize::MAX)
    }
}

impl std::fmt::Display for FrameRate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.numerator)?;
        if self.denominator != 1 {
            write!(f, "/{}", self.denominator)?;
        }
        Ok(())
    }
}

/// The frame rate and the audio sample rate of a video.
#[derive(Debug, Clone, Copy)]
pub struct TimeBase {
    pub fps: usize,
    pub sample_rate: usize,
}

impl TimeBase {
    /// Returns the frame that shows `seconds`. The result is also the number of full
    /// frames in `seconds`. A time that is almost at the start of a frame gives that
    /// frame.
    pub fn seconds_to_frames(&self, seconds: f64) -> usize {
        seconds_to_frames(seconds, self.fps)
    }
}

/// The minimum tolerance of [`seconds_to_frames`], as a part of one frame.
///
/// Binary floating point has no exact value for most decimal fractions: `2.1_f32 * 30.0`
/// is `62.999996`, not 63. A time less than `FRAME_SNAP` of a frame before the start of
/// frame N is frame N.
///
/// `0.001` of a frame is 16 microseconds at 60 fps, less than one audio sample at 48 kHz.
const FRAME_SNAP: f64 = 1e-3;

/// The relative error of a time in `f32` seconds after four operations
/// (`offset + frame.seconds()`).
///
/// The absolute error of an `f32` increases with its value. Thus the tolerance in frames
/// must increase with the time.
const F32_NOISE: f64 = 4.0 * f32::EPSILON as f64;

/// Returns the frame that shows `seconds` at `fps`, which is also the number of full
/// frames in `seconds`.
///
/// Frame `i` shows the times from `i / fps` to `(i + 1) / fps`. The function rounds
/// down, with a tolerance ([`FRAME_SNAP`], [`F32_NOISE`]) for a time that is almost at
/// the start of the next frame.
///
/// `round` is not applicable: at 30 fps it gives frame 31 for `1.02` seconds, which
/// frame 30 shows. It also adds a frame to a duration that stops in the second half of
/// a frame.
///
/// A negative or NaN time gives 0. An infinite time gives `usize::MAX`.
pub(crate) fn seconds_to_frames(seconds: f64, fps: usize) -> usize {
    let frames = seconds * fps as f64;
    if frames.is_nan() || frames <= 0.0 {
        return 0;
    }

    let tolerance = FRAME_SNAP.max(frames * F32_NOISE);
    // The sum is positive, so the cast rounds down like `floor` and stops at
    // `usize::MAX`.
    (frames + tolerance) as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame_to_second(frame: usize, fps: usize) -> f32 {
        frame as f32 / fps as f32
    }

    #[test]
    fn frame_timestamps_round_trip() {
        for fps in [24, 25, 30, 50, 60, 120] {
            for frame in 0..200_000 {
                let seconds = frame_to_second(frame, fps);
                assert_eq!(
                    seconds_to_frames(f64::from(seconds), fps),
                    frame,
                    "fps={fps}, frame={frame}, seconds={seconds}"
                );
            }
        }
    }

    #[test]
    fn offset_frame_timestamps_round_trip() {
        // `source_start + frame.seconds()` in f32, as a video seek computes it.
        for fps in [24, 25, 30, 60] {
            for offset in [2.0_f32, 10.0, 120.0, 3600.0] {
                for frame in 0..600 {
                    let seconds = offset + frame_to_second(frame, fps);
                    assert_eq!(
                        seconds_to_frames(f64::from(seconds), fps),
                        offset as usize * fps + frame,
                        "fps={fps}, offset={offset}, frame={frame}"
                    );
                }
            }
        }
    }

    #[test]
    fn decimal_seconds_are_the_frame_they_name() {
        assert_eq!(seconds_to_frames(f64::from(2.1_f32), 30), 63);
        assert_eq!(seconds_to_frames(f64::from(4.2_f32), 30), 126);
        assert_eq!(seconds_to_frames(f64::from(8.4_f32), 30), 252);
        assert_eq!(seconds_to_frames(f64::from(2.1_f32), 60), 126);
        assert_eq!(seconds_to_frames(0.29, 100), 29);
        assert_eq!(seconds_to_frames(4.35, 100), 435);
    }

    #[test]
    fn a_time_inside_a_frame_is_that_frame() {
        // Frame 30 of a 30 fps video shows 1.0 s up to 1.0333 s.
        assert_eq!(seconds_to_frames(1.02, 30), 30);
        assert_eq!(seconds_to_frames(1.0332, 30), 30);
        assert_eq!(seconds_to_frames(1.0334, 30), 31);
        assert_eq!(seconds_to_frames(0.998, 1), 0);
        assert_eq!(seconds_to_frames(0.9995, 1), 1);
    }

    #[test]
    fn times_without_a_frame() {
        assert_eq!(seconds_to_frames(-0.5, 30), 0);
        assert_eq!(seconds_to_frames(f64::NAN, 30), 0);
        assert_eq!(seconds_to_frames(0.0, 30), 0);
        assert_eq!(seconds_to_frames(f64::INFINITY, 30), usize::MAX);
        assert_eq!(seconds_to_frames(10.0, 0), 0);
    }

    #[test]
    fn rates_are_positive_and_reduced() {
        for (num, den) in [(0, 1), (1, 0), (-1, 1), (1, -1), (i32::MIN, -1)] {
            assert!(FrameRate::new(num, den).is_none());
        }
        assert_eq!(FrameRate::new(60_000, 2_002), FrameRate::new(30_000, 1_001));
        let rate = FrameRate::new(60, 2).unwrap();
        assert_eq!((rate.numerator(), rate.denominator()), (30, 1));
        assert_eq!(rate.sample_at(30, 44_100), 44_100);
        assert_eq!(rate.sample_at(usize::MAX, usize::MAX), usize::MAX);
    }

    #[test]
    fn sample_boundaries_do_not_accumulate_rounding() {
        let rate = FrameRate::new(30_000, 1_001).unwrap();
        assert_eq!(
            [0, 1, 2, 3, 4, 5].map(|i| rate.sample_at(i, 48_000)),
            [0, 1601, 3203, 4804, 6406, 8008]
        );
        for frames in [24_000, 30_000, 60_000] {
            let rate = FrameRate::new(frames, 1_001).unwrap();
            assert_eq!(rate.seconds_at(frames as usize), 1_001.);
            assert_eq!(rate.sample_at(frames as usize, 48_000), 48_048_000);
        }
    }
}
