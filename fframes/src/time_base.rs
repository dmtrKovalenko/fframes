//! The time base of a video, and the rule that converts seconds to frames.
//!
//! All code that converts seconds to a frame index or to a frame count calls
//! [`seconds_to_frames`]. Thus a time is the same frame in all of these: a duration,
//! the audio timeline, a clip, a scene overlap and the command line.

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

/// Returns the frame that shows `seconds` at `fps`, which is also the number of full
/// frames in `seconds`.
///
/// Frame `i` shows the times from `i / fps` to `(i + 1) / fps`. The function rounds
/// down, allowing for [`FRAME_SNAP`] and rounding in `offset + frame.seconds()`.
/// An exact midpoint belongs to the earlier frame.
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

    if frames.fract() > 0.5 {
        let next = frames.ceil();
        // Each frame / fps division can round down by half an f32 epsilon
        // relative to its value. Bound their combined error, then round once
        // to f32 as the addition does. Compare in f64 to keep clock times ordered.
        let tolerance = (next * 0.5 * f64::from(f32::EPSILON)).min(0.5);
        let mut earliest = ((next - tolerance) / fps as f64) as f32;
        // At long durations even rounding the bound can cross the midpoint.
        if next - f64::from(earliest) * fps as f64 >= 0.5 {
            earliest = earliest.next_up();
        }
        if seconds >= f64::from(earliest) {
            return next as usize;
        }
    }
    (frames + FRAME_SNAP) as usize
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
    fn long_times_stay_in_their_frame() {
        for (seconds, fps) in [(14_400., 120), (36_000., 60), (86_400., 60)] {
            let frame = seconds as usize * fps;
            for part in [0., 0.25, 0.5, 0.75] {
                let time = seconds + part / fps as f64;
                assert_eq!(seconds_to_frames(time, fps), frame, "{time} s at {fps} fps");
            }
        }
    }

    #[test]
    fn adding_frame_offsets_preserves_the_boundary() {
        for (offset, frame) in [(120, 15_245), (76_107, 45_890), (2_160_000, 2)] {
            let seconds = frame_to_second(offset, 60) + frame_to_second(frame, 60);
            assert_eq!(seconds_to_frames(f64::from(seconds), 60), offset + frame);
        }
    }

    #[test]
    fn clock_times_stay_ordered_across_a_rounded_boundary() {
        let start = f64::from(frame_to_second(2_160_001, 60));
        assert_eq!(seconds_to_frames(start.next_down(), 60), 2_160_000);
        assert_eq!(seconds_to_frames(start, 60), 2_160_001);
        assert_eq!(seconds_to_frames(start.next_up(), 60), 2_160_001);
        assert_eq!(seconds_to_frames(86_400.125, 60), 5_184_007);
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
}
