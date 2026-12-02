#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;
use std::process::Command;

use fframes_media::scan_frame_holds;

struct VideoFixture(PathBuf);

impl VideoFixture {
    /// Two seconds of 30 fps video with B-frames. With `drop`, the frames `drop` are
    /// taken out and the timestamps of the others stay: the frame before them is held.
    // Requires the ffmpeg CLI with libx264, like the other video decoder tests.
    fn new(name: &str, drop: Option<std::ops::RangeInclusive<usize>>) -> Self {
        let dir =
            std::env::temp_dir().join(format!("fframes-frame-holds-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let fixture = Self(dir);
        let filter = drop.map_or("null".to_owned(), |drop| {
            format!(
                "select='not(between(n\\,{}\\,{}))'",
                drop.start(),
                drop.end()
            )
        });
        let output = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=32x32:rate=30:duration=2",
                "-vf",
                &filter,
                "-fps_mode",
                "vfr",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                "-g",
                "30",
                "-bf",
                "2",
                "-x264-params",
                "b-adapt=0:scenecut=0",
                "-an",
            ])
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

    fn path(&self) -> PathBuf {
        self.0.join("video.mp4")
    }
}

impl Drop for VideoFixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_constant_rate_file_has_no_holds() {
    let video = VideoFixture::new("constant", None);
    let scan = scan_frame_holds(&video.path()).unwrap();
    assert_eq!(scan.frames, 60);
    assert!((scan.nominal_seconds - 1.0 / 30.0).abs() < 1e-4);
    assert_eq!(scan.holds, []);
}

#[test]
fn a_long_frame_of_a_variable_rate_file_is_found() {
    // frames 30..=44 are gone: frame 29 stays from 0.967 s to frame 45 at 1.5 s
    let video = VideoFixture::new("hold", Some(30..=44));
    let scan = scan_frame_holds(&video.path()).unwrap();
    assert_eq!(scan.frames, 45);
    assert!(
        (scan.nominal_seconds - 1.0 / 30.0).abs() < 1e-4,
        "the long frame does not change the normal frame time: {}",
        scan.nominal_seconds
    );
    assert_eq!(scan.holds.len(), 1, "{:?}", scan.holds);
    let hold = scan.holds[0];
    assert!((hold.start_seconds - 29.0 / 30.0).abs() < 1e-3, "{hold:?}");
    assert!((hold.seconds - 16.0 / 30.0).abs() < 1e-3, "{hold:?}");
}

#[test]
fn a_missing_file_is_an_error() {
    assert!(scan_frame_holds(std::path::Path::new("/nonexistent/video.mp4")).is_err());
}
