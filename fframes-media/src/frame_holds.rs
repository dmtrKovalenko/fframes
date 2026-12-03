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

/// Finds the long frames among the frame timestamps `seconds` (in any order).
///
/// The normal frame time is the median distance between two frames, not the frame rate the
/// container reports. A variable frame rate file (phone footage, a screen recording) has
/// an average rate that the long frames themselves pull down, and a "real" base rate
/// (`r_frame_rate`) that is the smallest step of its clock, often 1/600 s or less. The
/// median is the step most frames have, whatever the rest of the file does.
///
/// A frame is a hold when the next one comes later than 2.5 normal frames and 0.1 s.
pub fn frame_holds(mut seconds: Vec<f64>) -> Vec<FrameHold> {
    // Packets come in decoding order: with B-frames their timestamps go back and forth.
    seconds.sort_by(f64::total_cmp);
    seconds.dedup();

    let mut steps: Vec<f64> = seconds.windows(2).map(|pair| pair[1] - pair[0]).collect();
    steps.sort_by(f64::total_cmp);
    let Some(nominal) = steps.get(steps.len() / 2) else {
        return Vec::new();
    };
    let threshold = (nominal * HOLD_FRAMES).max(MIN_HOLD_SECONDS);
    seconds
        .windows(2)
        .filter(|pair| pair[1] - pair[0] > threshold)
        .map(|pair| FrameHold {
            start_seconds: pair[0],
            seconds: pair[1] - pair[0],
        })
        .collect()
}

/// Reads the timestamps of every frame of the video stream of `path` and returns its long
/// frames, see [`frame_holds`]. Nothing is decoded: the cost is reading the video packets
/// of the file once.
pub fn scan_frame_holds(path: &Path) -> Result<Vec<FrameHold>> {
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
        let seconds = read_frame_seconds(fmt_ctx);
        avformat_close_input(&raw mut fmt_ctx);
        Ok(frame_holds(seconds.map_err(|code| {
            error(code, "Could not read the video packets")
        })?))
    }
}

/// The timestamp of every shown video packet, or the libav error.
unsafe fn read_frame_seconds(fmt_ctx: *mut AVFormatContext) -> std::result::Result<Vec<f64>, i32> {
    unsafe {
        let ret = avformat_find_stream_info(fmt_ctx, ptr::null_mut());
        if ret < 0 {
            return Err(ret);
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
            return Err(video);
        }
        let time_base = av_q2d((**(*fmt_ctx).streams.offset(video as isize)).time_base);

        let mut packet = av_packet_alloc();
        if packet.is_null() {
            return Err(AVERROR(ENOMEM));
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
        if read == AVERROR_EOF {
            Ok(seconds)
        } else {
            Err(read)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid(frames: usize, fps: f64) -> Vec<f64> {
        (0..frames).map(|frame| frame as f64 / fps).collect()
    }

    #[test]
    fn a_long_frame_is_found_in_decoding_order() {
        assert_eq!(frame_holds(grid(300, 30.0)), []);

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
        let holds = frame_holds(seconds);
        assert_eq!(holds.len(), 1);
        assert!((holds[0].start_seconds - 4.0).abs() < 1e-9);
        assert!((holds[0].seconds - 17.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn jitter_and_short_gaps_are_not_holds() {
        // a phone at about 30 fps with one dropped frame: two frame times
        let mut seconds = grid(90, 30.0);
        seconds.remove(40);
        for (index, second) in seconds.iter_mut().enumerate() {
            *second += if index % 2 == 0 { 0.002 } else { -0.002 };
        }
        assert_eq!(frame_holds(seconds), []);

        // three frame times at 120 fps are 25 ms, nobody sees them
        let mut seconds = grid(240, 120.0);
        seconds.drain(100..102);
        assert_eq!(frame_holds(seconds), []);
    }
}
