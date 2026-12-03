#![cfg(not(target_arch = "wasm32"))]
//! A frame of a video file is on screen from its timestamp until the next frame starts.
//! The decoder returns the frame on screen at the requested time, not the one after it.

use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use fframes_media::{DecodeMode, FFmpegDecoder};

struct VideoFixture(PathBuf);

impl VideoFixture {
    /// `frames` frames of `rate` fps video with B-frames, changed by the video `filter`.
    // Requires the ffmpeg CLI with libx264, like the other video decoder tests.
    fn new(rate: usize, frames: usize, filter: &str) -> Self {
        Self::with_timescale(rate, frames, filter, 0)
    }

    fn with_timescale(rate: usize, frames: usize, filter: &str, timescale: usize) -> Self {
        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fframes-held-frame-{}-{}",
            std::process::id(),
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = Self(dir);
        let output = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
            ])
            .arg(format!("testsrc2=size=32x32:rate={rate}"))
            .args(["-frames:v", &frames.to_string(), "-vf", filter])
            .args(["-fps_mode", "vfr", "-c:v", "libx264", "-pix_fmt", "yuv420p"])
            .args([
                "-g",
                "30",
                "-bf",
                "2",
                "-x264-params",
                "b-adapt=0:scenecut=0",
                "-an",
            ])
            .args(["-video_track_timescale", &timescale.to_string()])
            .arg(fixture.path())
            .output()
            .expect("ffmpeg with libx264 is required for video decoder tests");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        fixture
    }

    /// Two seconds of 30 fps video without the frames 30 to 44: the frame at 0.967 s
    /// (frame 29) stays on screen until the frame at 1.5 s (frame 45).
    fn with_hold() -> Self {
        Self::new(30, 60, "select='not(between(n\\,30\\,44))'")
    }

    fn path(&self) -> PathBuf {
        self.0.join("video.mp4")
    }

    fn decoder(&self, fps: usize, mode: DecodeMode) -> FFmpegDecoder {
        unsafe { FFmpegDecoder::new_with_mode(&self.path(), fps, 1, mode) }.unwrap()
    }
}

impl Drop for VideoFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The frame of a 30 fps stream the decoder shows now.
fn shown(decoder: &FFmpegDecoder) -> i64 {
    (unsafe { decoder.get_raw_frame().timestamp_seconds() } * 30.).round() as i64
}

fn at_offset(decoder: &mut FFmpegDecoder, offset: i64) -> i64 {
    assert!(
        unsafe { decoder.decode_up_to(offset) }.unwrap(),
        "offset {offset}"
    );
    shown(decoder)
}

fn at_seconds(decoder: &mut FFmpegDecoder, seconds: f64) -> i64 {
    assert!(
        unsafe { decoder.decode_at_seconds(seconds) }.unwrap(),
        "{seconds} s"
    );
    shown(decoder)
}

/// The frame on screen at frame time `offset` of the file with the hold.
fn held(offset: i64) -> i64 {
    if (30..45).contains(&offset) {
        29
    } else {
        offset
    }
}

#[test]
fn a_held_frame_is_shown_until_the_next_frame_starts() {
    let video = VideoFixture::with_hold();

    // Played in order, as a render does: every frame time of the hold shows the frame
    // that is held, the next frame appears at its own timestamp.
    for mode in [DecodeMode::Configured, DecodeMode::Preview] {
        let mut decoder = video.decoder(30, mode);
        for offset in 0..60 {
            assert_eq!(
                at_offset(&mut decoder, offset),
                held(offset),
                "offset {offset}"
            );
        }
        assert_eq!(decoder.seeks(), 0, "playing in order does not seek");
    }

    // By the seconds of the file, as a `Clip` asks.
    let mut decoder = video.decoder(30, DecodeMode::Configured);
    for (seconds, frame) in [(0.9, 27), (29. / 30., 29), (1.0, 29), (1.2, 29), (1.45, 29)] {
        assert_eq!(at_seconds(&mut decoder, seconds), frame, "{seconds} s");
    }
    assert_eq!(at_seconds(&mut decoder, 1.499), 29);
    assert_eq!(at_seconds(&mut decoder, 1.5), 45);
    assert_eq!(at_seconds(&mut decoder, 1.52), 45);
    assert_eq!(at_seconds(&mut decoder, 46. / 30.), 46);
    assert_eq!(decoder.seeks(), 0);
    // Back inside the hold: the frames after it are decoded already, so this seeks.
    assert_eq!(at_seconds(&mut decoder, 1.3), 29);
    let seeks = decoder.seeks();
    assert!(seeks > 0);
    // Earlier and later times of the same frame need no other frame.
    assert_eq!(at_seconds(&mut decoder, 1.1), 29);
    assert_eq!(at_seconds(&mut decoder, 1.4), 29);
    assert_eq!(decoder.seeks(), seeks);
}

#[test]
fn a_seek_into_a_hold_finds_the_held_frame() {
    let video = VideoFixture::with_hold();
    for mode in [DecodeMode::Configured, DecodeMode::Preview] {
        // A new decoder for every time: nothing is decoded before the request.
        for (offset, frame) in [(40, 29), (44, 29), (45, 45), (29, 29), (59, 59), (0, 0)] {
            let mut decoder = video.decoder(30, mode);
            unsafe { decoder.seek_to_offset(offset) }.unwrap();
            assert_eq!(at_offset(&mut decoder, offset), frame, "offset {offset}");
        }
    }
}

#[test]
fn the_preview_serves_frames_around_a_hold_out_of_order() {
    let video = VideoFixture::with_hold();
    let mut decoder = video.decoder(30, DecodeMode::Preview);
    // Parallel workers reach the decoder out of order within a few frames.
    for offset in [27, 29, 28, 31, 30, 44, 46, 45, 43, 47, 29, 46] {
        assert_eq!(
            at_offset(&mut decoder, offset),
            held(offset),
            "offset {offset}"
        );
    }
    assert_eq!(decoder.seeks(), 0, "the recent frames cover every request");
}

#[test]
fn a_source_with_a_lower_frame_rate_repeats_the_frame_on_screen() {
    // 24 fps footage in a 30 fps video: frame time `n` is at `n / 30` s, where the frame
    // `floor(n * 24 / 30)` of the file is on screen.
    let video = VideoFixture::new(24, 48, "null");
    let mut decoder = video.decoder(30, DecodeMode::Configured);
    let frames: Vec<i64> = (0..11)
        .map(|offset| {
            assert!(unsafe { decoder.decode_up_to(offset) }.unwrap());
            (unsafe { decoder.get_raw_frame().timestamp_seconds() } * 24.).round() as i64
        })
        .collect();
    assert_eq!(frames, [0, 0, 1, 2, 3, 4, 4, 5, 6, 7, 8]);
    assert_eq!(decoder.seeks(), 0);
}

#[test]
fn a_coarse_time_base_does_not_advance_to_the_next_frame_early() {
    // One tick per source frame. Output frame 1 is at tick 0.8, still in frame 0.
    let video = VideoFixture::with_timescale(24, 24, "null", 24);
    let mut decoder = video.decoder(30, DecodeMode::Configured);
    for offset in 0..30 {
        assert!(unsafe { decoder.decode_up_to(offset) }.unwrap());
        assert_eq!(
            unsafe { decoder.get_raw_frame().get_pts() },
            offset * 24 / 30
        );
    }
}

#[test]
fn a_source_with_the_frame_rate_of_the_video_shows_every_frame_once() {
    let video = VideoFixture::new(30, 60, "null");
    for mode in [DecodeMode::Configured, DecodeMode::Preview] {
        let mut decoder = video.decoder(30, mode);
        for offset in 0..60 {
            assert_eq!(at_offset(&mut decoder, offset), offset);
            // The seconds of a frame time are not exact in binary: still that frame.
            assert_eq!(at_seconds(&mut decoder, offset as f64 / 30.), offset);
        }
        assert_eq!(decoder.seeks(), 0);
        // Played backwards, as a reversed clip does.
        for offset in (0..60).rev() {
            assert_eq!(at_seconds(&mut decoder, offset as f64 / 30.), offset);
        }
    }
}

#[test]
fn the_first_frame_is_shown_before_it_starts() {
    // The stream starts half a second into the file.
    let video = VideoFixture::new(30, 30, "setpts=PTS+0.5/TB");
    let mut decoder = video.decoder(30, DecodeMode::Configured);
    assert_eq!(at_seconds(&mut decoder, 0.0), 15);
    assert_eq!(at_seconds(&mut decoder, 0.2), 15);
    assert_eq!(at_seconds(&mut decoder, 0.5), 15);
    assert_eq!(at_seconds(&mut decoder, 0.52), 15);
    assert_eq!(at_seconds(&mut decoder, 16. / 30.), 16);
    assert_eq!(decoder.seeks(), 0);
}

#[test]
fn a_seek_to_any_frame_finds_that_frame() {
    // The keyframes are the frames 0 and 30. The index of the file is in decoding order,
    // where a keyframe comes before the two B-frames that are shown in front of it.
    let video = VideoFixture::new(30, 60, "null");
    for offset in 0..60 {
        let mut decoder = video.decoder(30, DecodeMode::Configured);
        unsafe { decoder.seek_to_offset(offset) }.unwrap();
        assert_eq!(at_offset(&mut decoder, offset), offset);
    }
}
