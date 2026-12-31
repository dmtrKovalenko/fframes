#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::process::Command;

use fframes_media::{FFmpegDecoder, PreloadedAudioData};

// Requires the ffmpeg CLI with libx264, like the video decoder tests.
struct Fixtures(PathBuf);

impl Fixtures {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("fframes-audio-start-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Two seconds of video and a tone, each starting at its second of the file.
    fn clip(&self, name: &str, video_start: &str, audio_start: &str, codec: &[&str]) -> PathBuf {
        let path = self.0.join(name);
        ffmpeg(
            &[
                &["-itsoffset", video_start][..],
                &["-f", "lavfi", "-i", "testsrc2=size=32x32:rate=30"],
                &["-itsoffset", audio_start],
                &["-f", "lavfi", "-i", "sine=sample_rate=48000"],
                &["-map", "0:v", "-map", "1:a", "-t", "2"],
                &["-c:v", "libx264", "-pix_fmt", "yuv420p"],
                codec,
            ]
            .concat(),
            &path,
        );
        path
    }
}

impl Drop for Fixtures {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ffmpeg(args: &[&str], output: &Path) {
    let result = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .arg(output)
        .output()
        .expect("ffmpeg with libx264 is required for audio start tests");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[track_caller]
fn assert_tone_starts_at(path: &PathBuf, seconds: f32) {
    // The file's own rate and a resampled one
    for sample_rate in [None, Some(44_100)] {
        let audio = PreloadedAudioData::decode_raw_file(sample_rate, path).unwrap();
        let first = audio.samples.iter().position(|s| s.abs() > 0.01).unwrap();
        let start = first as f32 / audio.sample_rate as f32;
        assert!(
            (start - seconds).abs() < 0.003,
            "{} at {sample_rate:?}: the tone starts at {start} s, not at {seconds} s",
            path.display()
        );
    }
}

#[test]
fn audio_that_starts_after_the_video_keeps_its_delay() {
    let fixtures = Fixtures::new("late");
    let pcm = ["-c:a", "pcm_s16le"];
    let mkv = fixtures.clip("late.mkv", "0", "0.5", &pcm);
    assert_tone_starts_at(&mkv, 0.5);
    assert_tone_starts_at(
        &fixtures.clip("late.mp4", "0", "0.5", &["-c:a", "aac"]),
        0.5,
    );

    // Opus skips its first samples, which the start of the stream does not count.
    let opus = fixtures.clip("opus.mkv", "0", "0.5", &["-c:a", "libopus"]);
    assert_tone_starts_at(&opus, 0.5);

    let stereo = PreloadedAudioData::decode_raw_file_stereo(None, &mkv).unwrap();
    assert!((stereo.duration_in_seconds() - 2.).abs() < 0.05);
}

#[test]
fn audio_that_starts_with_or_before_the_video_has_no_silence() {
    let fixtures = Fixtures::new("early");
    let pcm = ["-c:a", "pcm_s16le"];
    assert_tone_starts_at(&fixtures.clip("same.mkv", "0", "0", &pcm), 0.);
    assert_tone_starts_at(&fixtures.clip("early.mkv", "0.5", "0", &pcm), 0.);
    // The file starts at 1.4 s, both streams together.
    let shifted = [&pcm[..], &["-output_ts_offset", "1.4"]].concat();
    assert_tone_starts_at(&fixtures.clip("shifted.mkv", "0", "0", &shifted), 0.);
}

#[test]
fn silence_is_measured_from_the_video_that_is_shown() {
    // Two programs. The video decoder picks the video with more frames, which starts with the
    // audio. The other video, in the program of the audio, starts half a second earlier.
    let fixtures = Fixtures::new("programs");
    let path = fixtures.0.join("programs.ts");
    ffmpeg(
        &[
            &["-itsoffset", "0.5"][..],
            &["-f", "lavfi", "-i", "testsrc2=size=320x240:rate=30"],
            &["-f", "lavfi", "-i", "testsrc2=size=32x32:rate=5"],
            &["-itsoffset", "0.5"],
            &["-f", "lavfi", "-i", "sine=sample_rate=48000"],
            &["-map", "0:v", "-map", "1:v", "-map", "2:a", "-t", "2"],
            &["-c:v", "libx264", "-pix_fmt", "yuv420p", "-bf", "0"],
            &["-c:a", "mp2"],
            &["-program", "st=0", "-program", "st=1:st=2"],
        ]
        .concat(),
        &path,
    );
    let shown = unsafe { FFmpegDecoder::new(&path, 30, 1) }.unwrap();
    assert_eq!(shown.get_raw_frame().get_stream_width(), 320);
    // The MP2 encoder puts 10 ms before the sound.
    assert_tone_starts_at(&path, 0.01);
}

#[test]
fn chapter_thumbnails_do_not_replace_the_video_or_shift_its_audio() {
    let fixtures = Fixtures::new("thumbnails");
    let path = fixtures.0.join("chapters.mov");
    // A blue MJPEG thumbnail track marked default starts with the tone, half
    // a second after the red video. Both pictures have the same dimensions.
    ffmpeg(
        &[
            &["-itsoffset", "0.5"][..],
            &["-f", "lavfi", "-i", "color=blue:size=32x32:r=2:d=1"],
            &["-f", "lavfi", "-i", "color=red:size=32x32:r=12:d=2"],
            &["-itsoffset", "0.5"],
            &["-f", "lavfi", "-i", "sine=sample_rate=48000:duration=1"],
            &["-map", "0:v", "-map", "1:v", "-map", "2:a"],
            &["-c:v:0", "mjpeg", "-fps_mode:v:0", "passthrough"],
            &["-c:v:1", "libx264", "-bf:v:1", "0", "-c:a", "pcm_s16le"],
            &["-disposition:v:0", "default", "-disposition:v:1", "0"],
            &["-metadata:s:v:1", "timecode=00:00:00:00"],
        ]
        .concat(),
        &path,
    );
    // The MOV muxer can write a timecode reference but not a chapter image
    // reference. Give the same-sized track reference to the MJPEG track (ID 1).
    let mut mov = std::fs::read(&path).unwrap();
    let timecode = b"tref\0\0\0\x0ctmcd\0\0\0\x04";
    let start = mov
        .windows(timecode.len())
        .position(|bytes| bytes == timecode)
        .expect("timecode track reference");
    mov[start..start + timecode.len()].copy_from_slice(b"tref\0\0\0\x0cchap\0\0\0\x01");
    std::fs::write(&path, mov).unwrap();

    assert_eq!(FFmpegDecoder::probe_duration(&path).unwrap(), 2.0);
    unsafe {
        let mut decoder = FFmpegDecoder::new(&path, 12, 1).unwrap();
        for index in [0, 23] {
            assert!(decoder.decode_up_to(index).unwrap());
            let image = decoder
                .get_raw_frame()
                .convert_last_decoded_frame_into_svg_image(None)
                .unwrap();
            assert!(image.data[0] > 240 && image.data[2] < 10);
        }
    }
    assert_tone_starts_at(&path, 0.5);
}

#[test]
fn a_cover_image_adds_no_silence_to_a_music_file() {
    let fixtures = Fixtures::new("cover");
    let cover = fixtures.0.join("cover.png");
    ffmpeg(
        &["-f", "lavfi", "-i", "color=size=32x32", "-frames:v", "1"],
        &cover,
    );
    // The cover is a video stream of the file.
    for (name, codec) in [("cover.mp3", "libmp3lame"), ("cover.m4a", "aac")] {
        let path = fixtures.0.join(name);
        ffmpeg(
            &[
                &["-f", "lavfi", "-i", "sine=sample_rate=48000"][..],
                &["-i", cover.to_str().unwrap()],
                &["-map", "0:a", "-map", "1:v", "-t", "2", "-c:a", codec],
                &["-c:v", "copy", "-disposition:v:0", "attached_pic"],
            ]
            .concat(),
            &path,
        );
        assert_tone_starts_at(&path, 0.);
        // With no moving video, the cover remains the only video track.
        assert!(FFmpegDecoder::probe_duration(&path).unwrap() > 1.);
    }
}
