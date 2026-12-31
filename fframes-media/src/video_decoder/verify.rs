use std::path::Path;

use ffmpeg_sys_fframes::{AV_FRAME_FLAG_CORRUPT, AV_NOPTS_VALUE, AVERROR_INVALIDDATA};

use super::{DecodeMode, FFmpegDecoder};
use crate::{FFramesMediaError, Result};

/// What was checked by decoding the video stream of a finished export.
#[derive(Debug, serde::Serialize)]
#[non_exhaustive]
pub struct VideoVerification {
    /// Frames returned by the decoder, including delayed frames at EOF.
    pub decoded_frames: usize,
    /// Pixel width of every decoded frame.
    pub width: usize,
    /// Pixel height of every decoded frame.
    pub height: usize,
    /// Expected rate confirmed by presentation timestamps. `None` for a single
    /// frame or when timestamps are missing or too coarse.
    pub checked_fps: Option<usize>,
}

fn invalid(reason: impl Into<String>) -> FFramesMediaError {
    FFramesMediaError::LibAVVideoDecodingError((AVERROR_INVALIDDATA, reason.into()))
}

// Some shared decoder paths historically report video failures as audio errors.
// Keep that behavior for playback while reporting the right stream here.
fn video_error(error: FFramesMediaError) -> FFramesMediaError {
    match error {
        FFramesMediaError::LibAVAudioDecodingError(detail) => {
            FFramesMediaError::LibAVVideoDecodingError(detail)
        }
        other => other,
    }
}

impl FFmpegDecoder {
    /// Decode a local export through EOF and check the selected video stream
    /// against an expected frame count, pixel size and constant frame rate.
    /// Does not sample by time, use the container duration, or check audio.
    ///
    /// ```no_run
    /// use fframes_media::FFmpegDecoder;
    ///
    /// let report = FFmpegDecoder::verify_video("out.mp4".as_ref(), 60, (1920, 1080), 30)?;
    /// assert_eq!(report.decoded_frames, 60);
    /// # Ok::<(), fframes_media::FFramesMediaError>(())
    /// ```
    pub fn verify_video(
        path: &Path,
        expected_frames: usize,
        (width, height): (usize, usize),
        fps: usize,
    ) -> Result<VideoVerification> {
        if expected_frames == 0 || fps == 0 || fps > i32::MAX as usize {
            return Err(invalid("Invalid expected frame count or frame rate"));
        }
        // A file name containing ':' should not select a libav protocol.
        let path = std::path::absolute(path).map_err(|e| invalid(e.to_string()))?;
        if path.to_str().is_none() {
            return Err(invalid("The video path must be valid UTF-8"));
        }
        if !path.is_file() {
            return Err(invalid("Expected a regular video file"));
        }

        // SAFETY: the local decoder owns the packet, frame and codec through
        // the entire scan. No frame reference outlives the next receive.
        let mut decoder = unsafe { Self::open(&path, fps, 1, DecodeMode::Software, true) }
            .map_err(video_error)?;
        let base = decoder.video_stream_info.time_base;
        let tick = i128::from(base.num) * fps as i128;
        let usable_clock = tick > 0 && tick <= i128::from(base.den);
        let mut complete = usable_clock;
        let mut first = None;
        let mut last_pts = AV_NOPTS_VALUE;
        let mut bad_time = None;
        let mut decoded = 0;
        // Some codecs (e.g. FFV1 with a bad slice CRC) log an error and
        // return a concealed frame without setting decode_error_flags. Start
        // after stream discovery, which may also have probed unrelated audio.
        crate::libav_log::clear_last_error();
        while let Some(frame) = unsafe { decoder.receive_frame() }.map_err(video_error)? {
            if frame.flags & AV_FRAME_FLAG_CORRUPT != 0 || frame.decode_error_flags != 0 {
                return Err(invalid(format!("Damaged video frame {decoded}")));
            }
            if (frame.width as usize, frame.height as usize) != (width, height) {
                return Err(invalid(format!(
                    "Expected {width}x{height}, decoded {}x{} at frame {decoded}",
                    frame.width, frame.height
                )));
            }

            // Compare relative PTS to the absolute frame clock. Two rounded
            // timestamps (e.g. milliseconds in WebM) can differ from the exact
            // interval by less than one tick. Keep the index of the first
            // known PTS so missing timestamps do not hide a later mismatch.
            if frame.pts == AV_NOPTS_VALUE {
                complete = false;
            } else if usable_clock && bad_time.is_none() {
                let (start, first_pts) = *first.get_or_insert((decoded, frame.pts));
                let elapsed = (i128::from(frame.pts) - i128::from(first_pts)) * tick;
                let expected = (decoded - start) as i128 * i128::from(base.den);
                if frame.pts <= last_pts || (elapsed - expected).abs() >= tick {
                    bad_time = Some(decoded);
                }
                last_pts = frame.pts;
            }
            decoded += 1;
        }
        if decoded != expected_frames {
            return Err(invalid(format!(
                "Expected {expected_frames} video frames, decoded {decoded}"
            )));
        }
        if let Some(error) = crate::libav_log::take_last_error() {
            return Err(invalid(error));
        }
        if let Some(index) = bad_time {
            return Err(invalid(format!(
                "Video frame {index} has a timestamp inconsistent with {fps} fps"
            )));
        }
        Ok(VideoVerification {
            decoded_frames: decoded,
            width,
            height,
            checked_fps: (complete && decoded > 1).then_some(fps),
        })
    }
}
