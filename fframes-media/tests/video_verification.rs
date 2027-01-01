#![cfg(not(target_arch = "wasm32"))]

use std::{fs, path::PathBuf, process::Command};

use fframes_media::FFmpegDecoder;

const SIZE: (usize, usize) = (96, 54);

struct Clip(PathBuf);

impl Clip {
    // As in video_decoder_eof, the ffmpeg CLI is only needed to make the fixtures.
    fn new(name: &str, args: &[&str]) -> Self {
        let clip = Self(
            std::env::temp_dir().join(format!("fframes-verify-{}-{name}", std::process::id())),
        );
        let result = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=96x54:rate=30",
            ])
            .args(args)
            .args(["-threads", "1", "-t", "1"])
            .arg(&clip.0)
            .output()
            .expect("ffmpeg is required to generate verification fixtures");
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        clip
    }
}

impl Drop for Clip {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

#[test]
fn counts_delayed_frames_and_rejects_a_short_payload() {
    let clip = Clip::new(
        "bframes.mp4",
        &[
            "-c:v",
            "libx264",
            "-bf",
            "3",
            "-x264-params",
            "b-adapt=0:scenecut=0",
            "-movflags",
            "+faststart",
        ],
    );
    let verify = |count, size, fps| FFmpegDecoder::verify_video(&clip.0, count, size, fps);
    let report = verify(30, SIZE, 30).unwrap();
    assert_eq!(report.decoded_frames, 30);
    assert_eq!(report.checked_fps, Some(30));
    for count in [29, 31] {
        let error = verify(count, SIZE, 30).unwrap_err();
        assert!(format!("{error:?}").contains("decoded 30"), "{error:?}");
    }
    assert!(verify(30, (64, 54), 30).is_err());
    assert!(verify(30, SIZE, 24).is_err());

    // Fast-start MP4 keeps the full sample table even with half the media missing.
    let bytes = fs::read(&clip.0).unwrap();
    let payload = bytes.windows(4).position(|w| w == b"mdat").unwrap() + 4;
    fs::write(&clip.0, &bytes[..usize::midpoint(payload, bytes.len())]).unwrap();
    assert_eq!(FFmpegDecoder::probe_duration(&clip.0).unwrap(), 1.0);
    assert!(verify(30, SIZE, 30).is_err());
}

#[test]
fn rejects_a_concealed_slice_even_if_the_decoder_returns_all_frames() {
    // With no Matroska index or container checksum, the last byte is part of
    // the last FFV1 slice CRC. A one-bit error leaves the frame count intact.
    let clip = Clip::new(
        "crc.mkv",
        &[
            "-frames:v",
            "3",
            "-c:v",
            "ffv1",
            "-level",
            "3",
            "-slicecrc",
            "1",
            "-write_crc32",
            "0",
            "-live",
            "1",
        ],
    );
    FFmpegDecoder::verify_video(&clip.0, 3, SIZE, 30).unwrap();
    let mut bytes = fs::read(&clip.0).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    fs::write(&clip.0, bytes).unwrap();
    assert!(FFmpegDecoder::verify_video(&clip.0, 3, SIZE, 30).is_err());
}

#[test]
fn accepts_shifted_millisecond_timestamps_and_interleaved_audio() {
    let clip = Clip::new(
        "shifted.mkv",
        &[
            "-f",
            "lavfi",
            "-i",
            "sine=sample_rate=48000",
            "-c:v",
            "libx264",
            "-c:a",
            "libopus",
            "-output_ts_offset",
            "1.4",
        ],
    );
    let report = FFmpegDecoder::verify_video(&clip.0, 30, SIZE, 30).unwrap();
    assert_eq!(report.checked_fps, Some(30));
}

#[test]
fn checks_known_timestamps_across_gaps() {
    // One large MPEG packet holds several pictures. The second timestamp
    // comes after a gap, so giving up at the first missing PTS would pass 24 fps.
    let clip = Clip::new(
        "sparse.mpg",
        &["-c:v", "mpeg2video", "-bf", "0", "-packetsize", "8192"],
    );
    let report = FFmpegDecoder::verify_video(&clip.0, 30, SIZE, 30).unwrap();
    assert_eq!(report.checked_fps, None);
    assert!(FFmpegDecoder::verify_video(&clip.0, 30, SIZE, 24).is_err());
}

#[test]
fn coarse_timestamps_can_disprove_a_rate_without_confirming_it() {
    // At 1200 fps two frames can share a Matroska millisecond. The clock
    // is still precise enough to tell that 45 frames took more than 20 ms.
    let clip = Clip::new(
        "coarse.mkv",
        &["-vf", "fps=1200", "-frames:v", "45", "-c:v", "ffv1"],
    );
    let report = FFmpegDecoder::verify_video(&clip.0, 45, SIZE, 1200).unwrap();
    assert_eq!(report.checked_fps, None);
    assert!(FFmpegDecoder::verify_video(&clip.0, 45, SIZE, 2400).is_err());
}

#[test]
fn a_single_frame_cannot_prove_the_frame_rate() {
    let clip = Clip::new("single.mp4", &["-frames:v", "1", "-c:v", "libx264"]);
    let report = FFmpegDecoder::verify_video(&clip.0, 1, SIZE, 30).unwrap();
    assert_eq!(report.decoded_frames, 1);
    assert_eq!(report.checked_fps, None);
}
