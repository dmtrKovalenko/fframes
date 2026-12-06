#![cfg(not(target_arch = "wasm32"))]

use fframes_media::scan_frame_holds;

// Requires the ffmpeg CLI with libx264, like the other video decoder tests.
#[test]
fn a_long_frame_of_a_variable_rate_file_is_found() {
    let path = std::env::temp_dir().join(format!("fframes-holds-{}.mp4", std::process::id()));
    // Two seconds of 30 fps video with B-frames. Frames 30..=44 are taken out and the
    // timestamps of the others stay: frame 29 stays from 0.967 s to frame 45 at 1.5 s.
    let arguments = "-hide_banner -loglevel error -y -f lavfi -i testsrc2=size=32x32:rate=30:duration=2 \
                     -vf select='not(between(n\\,30\\,44))' -fps_mode vfr -c:v libx264 \
                     -pix_fmt yuv420p -bf 2 -an";
    let output = std::process::Command::new("ffmpeg")
        .args(arguments.split(' '))
        .arg(&path)
        .output()
        .expect("ffmpeg with libx264 is required for video decoder tests");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let holds = scan_frame_holds(&path);
    let _ = std::fs::remove_file(&path);
    let holds = holds.unwrap();
    assert_eq!(holds.len(), 1, "{holds:?}");
    assert!((holds[0].start_seconds - 29.0 / 30.0).abs() < 1e-3);
    assert!((holds[0].seconds - 16.0 / 30.0).abs() < 1e-3);

    assert!(scan_frame_holds(std::path::Path::new("/nonexistent/video.mp4")).is_err());
}
