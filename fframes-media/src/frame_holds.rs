//! Long frames of a video file: one picture that stays on screen for many frame times.
//! Phones write them when the camera stalls, screen recorders when nothing moves.

use std::ffi::CString;
use std::path::Path;
use std::ptr;

use ffmpeg_sys_fframes::*;

use crate::FFramesMediaError;
use crate::error::Result;

/// A frame is a hold when it lasts at least this many normal frames.
const HOLD_FRAMES: f64 = 2.5;
/// And at least this long: at 60 fps and above three frame times are not visible.
const MIN_HOLD_SECONDS: f64 = 0.1;

/// One frame of a video file that stays on screen much longer than a normal frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameHold {
    /// The timestamp of the frame in seconds of the file.
    pub start_seconds: f64,
    /// The time to the next frame.
    pub seconds: f64,
}

impl FrameHold {
    pub fn end_seconds(&self) -> f64 {
        self.start_seconds + self.seconds
    }
}

/// The long frames of a video stream, see [`scan_frame_holds`].
#[derive(Debug, Clone, PartialEq)]
pub struct FrameHoldScan {
    /// The time a normal frame of the file stays on screen.
    pub nominal_seconds: f64,
    /// The number of frames in the stream.
    pub frames: usize,
    /// Ordered by `start_seconds`.
    pub holds: Vec<FrameHold>,
}

impl FrameHoldScan {
    /// The holds that are on screen at some time of `from..=to` seconds of the file.
    pub fn between(&self, from: f64, to: f64) -> impl Iterator<Item = &FrameHold> {
        self.holds
            .iter()
            .filter(move |hold| hold.start_seconds <= to && hold.end_seconds() > from)
    }
}

/// Finds the long frames among the frame timestamps `seconds` (in any order).
///
/// The normal frame time is the median distance between two frames, not the frame rate the
/// container reports. A variable frame rate file (phone footage, a screen recording) has
/// an average rate that the long frames themselves pull down, and a "real" base rate
/// (`r_frame_rate`) that is the smallest step of its clock, often 1/600 s or less. The
/// median is the step most frames have, whatever the rest of the file does.
/// `fallback_nominal` is used for a stream with fewer than three frames.
///
/// A frame is a hold when the next one comes later than 2.5 normal frames and 0.1 s. The
/// last frame is one only if `end_seconds`, the end of the stream, is known and says so.
pub fn frame_holds(
    mut seconds: Vec<f64>,
    end_seconds: Option<f64>,
    fallback_nominal: Option<f64>,
) -> FrameHoldScan {
    // Packets come in decoding order: with B-frames their timestamps go back and forth.
    seconds.sort_by(f64::total_cmp);
    seconds.dedup();

    let mut steps: Vec<f64> = seconds.windows(2).map(|pair| pair[1] - pair[0]).collect();
    steps.sort_by(f64::total_cmp);
    let nominal_seconds = if steps.len() >= 2 {
        steps[steps.len() / 2]
    } else {
        fallback_nominal
            .filter(|nominal| nominal.is_finite() && *nominal > 0.0)
            .or_else(|| steps.first().copied())
            .unwrap_or(0.0)
    };
    if nominal_seconds <= 0.0 {
        return FrameHoldScan {
            nominal_seconds: 0.0,
            frames: seconds.len(),
            holds: Vec::new(),
        };
    }

    let threshold = (nominal_seconds * HOLD_FRAMES).max(MIN_HOLD_SECONDS);
    let ends = seconds
        .iter()
        .skip(1)
        .copied()
        .map(Some)
        .chain([end_seconds]);
    let holds = seconds
        .iter()
        .zip(ends)
        .filter_map(|(&start_seconds, end)| {
            let seconds = end? - start_seconds;
            (seconds > threshold).then_some(FrameHold {
                start_seconds,
                seconds,
            })
        })
        .collect();

    FrameHoldScan {
        nominal_seconds,
        frames: seconds.len(),
        holds,
    }
}

/// Reads the timestamps of every frame of the video stream of `path` and returns its long
/// frames, see [`frame_holds`]. Nothing is decoded: the cost is reading the video packets
/// of the file once.
pub fn scan_frame_holds(path: &Path) -> Result<FrameHoldScan> {
    let error = |code: i32, message: &str| {
        FFramesMediaError::LibAVVideoDecodingError((code, message.to_owned()))
    };
    // libavformat expects UTF-8 paths on every platform.
    let path = CString::new(path.to_string_lossy().as_ref())?;

    unsafe {
        let mut fmt_ctx: *mut AVFormatContext = ptr::null_mut();
        let ret = avformat_open_input(
            &raw mut fmt_ctx,
            path.as_ptr(),
            ptr::null_mut(),
            ptr::null_mut(),
        );
        if ret < 0 {
            return Err(error(ret, "Could not open input file"));
        }
        let scan = read_frame_holds(fmt_ctx);
        avformat_close_input(&raw mut fmt_ctx);
        scan.map_err(|(code, message)| error(code, message))
    }
}

unsafe fn read_frame_holds(
    fmt_ctx: *mut AVFormatContext,
) -> std::result::Result<FrameHoldScan, (i32, &'static str)> {
    unsafe {
        let ret = avformat_find_stream_info(fmt_ctx, ptr::null_mut());
        if ret < 0 {
            return Err((ret, "Could not find stream information"));
        }
        let video = av_find_best_stream(
            fmt_ctx,
            AVMediaType::AVMEDIA_TYPE_VIDEO,
            -1,
            -1,
            ptr::null_mut(),
            0,
        );
        if video < 0 {
            return Err((video, "Could not find video stream info"));
        }
        // The demuxer skips the packets of the other streams without reading them.
        for index in 0..(*fmt_ctx).nb_streams as isize {
            let stream = *(*fmt_ctx).streams.offset(index);
            if (*stream).index != video {
                (*stream).discard = AVDiscard::AVDISCARD_ALL;
            }
        }
        let stream = *(*fmt_ctx).streams.offset(video as isize);
        let time_base = av_q2d((*stream).time_base);

        let mut packet = av_packet_alloc();
        if packet.is_null() {
            return Err((AVERROR(ENOMEM), "Could not allocate a packet"));
        }
        let mut seconds = Vec::new();
        let read = loop {
            let ret = av_read_frame(fmt_ctx, packet);
            if ret < 0 {
                break ret;
            }
            // Packets before the start of an edit list are decoded but never shown.
            let shown = (*packet).flags & AV_PKT_FLAG_DISCARD == 0;
            let timestamp = if (*packet).pts == AV_NOPTS_VALUE {
                (*packet).dts
            } else {
                (*packet).pts
            };
            if (*packet).stream_index == video && shown && timestamp != AV_NOPTS_VALUE {
                seconds.push(timestamp as f64 * time_base);
            }
            av_packet_unref(packet);
        };
        av_packet_free(&raw mut packet);
        if read != AVERROR_EOF {
            return Err((read, "Error reading video packet"));
        }

        // Only the stream's own duration: the container's also covers a longer audio track.
        let first = seconds.iter().copied().min_by(f64::total_cmp);
        let end_seconds = ((*stream).duration > 0)
            .then(|| {
                let start = if (*stream).start_time == AV_NOPTS_VALUE {
                    first?
                } else {
                    (*stream).start_time as f64 * time_base
                };
                Some(start + (*stream).duration as f64 * time_base)
            })
            .flatten();
        let rate = (*stream).avg_frame_rate;
        let fallback_nominal =
            (rate.num > 0 && rate.den > 0).then(|| f64::from(rate.den) / f64::from(rate.num));

        Ok(frame_holds(seconds, end_seconds, fallback_nominal))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(frames: usize, fps: f64) -> Vec<f64> {
        (0..frames).map(|frame| frame as f64 / fps).collect()
    }

    #[test]
    fn a_constant_rate_has_no_holds() {
        let scan = frame_holds(grid(300, 30.0), Some(10.0), None);
        assert_eq!(scan.holds, []);
        assert_eq!(scan.frames, 300);
        assert!((scan.nominal_seconds - 1.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn a_long_frame_is_found_in_decoding_order() {
        // frames 121..137 are missing: frame 120 (4.0 s) stays for 17 frame times
        let mut seconds: Vec<f64> = grid(300, 30.0)
            .into_iter()
            .enumerate()
            .filter(|(frame, _)| !(121..137).contains(frame))
            .map(|(_, seconds)| seconds)
            .collect();
        // B-frames: every packet pair is swapped
        for pair in seconds.as_chunks_mut::<2>().0 {
            pair.swap(0, 1);
        }
        let scan = frame_holds(seconds, None, None);
        assert_eq!(scan.holds.len(), 1);
        assert!((scan.holds[0].start_seconds - 4.0).abs() < 1e-9);
        assert!((scan.holds[0].seconds - 17.0 / 30.0).abs() < 1e-9);
        assert!((scan.nominal_seconds - 1.0 / 30.0).abs() < 1e-9);

        assert_eq!(scan.between(0.0, 3.9).count(), 0);
        assert_eq!(scan.between(3.9, 4.0).count(), 1);
        assert_eq!(scan.between(4.3, 4.31).count(), 1);
        assert_eq!(scan.between(4.0 + 17.0 / 30.0, 9.0).count(), 0);
    }

    #[test]
    fn jitter_and_short_gaps_are_not_holds() {
        // a phone at about 30 fps with one dropped frame: two frame times
        let mut seconds = grid(90, 30.0);
        seconds.remove(40);
        for (index, second) in seconds.iter_mut().enumerate() {
            *second += if index % 2 == 0 { 0.002 } else { -0.002 };
        }
        assert_eq!(frame_holds(seconds, None, None).holds, []);

        // three frame times at 120 fps are 25 ms, nobody sees them
        let mut seconds = grid(240, 120.0);
        seconds.drain(100..102);
        assert_eq!(frame_holds(seconds, None, None).holds, []);
    }

    #[test]
    fn the_last_frame_is_a_hold_only_when_the_stream_says_so() {
        assert_eq!(frame_holds(grid(30, 30.0), None, None).holds, []);
        assert_eq!(frame_holds(grid(30, 30.0), Some(1.0), None).holds, []);
        let scan = frame_holds(grid(30, 30.0), Some(2.0), None);
        assert_eq!(scan.holds.len(), 1);
        assert!((scan.holds[0].start_seconds - 29.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn few_frames_use_the_rate_of_the_stream() {
        let scan = frame_holds(vec![0.0, 1.0], None, Some(1.0 / 30.0));
        assert_eq!(scan.holds.len(), 1);
        assert_eq!(frame_holds(vec![0.0, 1.0], None, None).holds, []);
        assert_eq!(frame_holds(Vec::new(), Some(1.0), None).holds, []);
    }
}
