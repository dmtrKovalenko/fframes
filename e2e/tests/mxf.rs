//! Import a camera-style MXF with a 10-bit 4:2:2 picture and embedded PCM.

use std::{fs, path::PathBuf, process::Command};

use fframes::{MediaDirectory, MediaProcessingOptions, MediaProvider, media::FFmpegDecoder};

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn imports_mxf_with_optional_audio() {
    let folder = std::env::temp_dir().join(format!("fframes-mxf-{}", std::process::id()));
    fs::create_dir(&folder).unwrap();
    let fixture = Fixture(folder);
    let name = "Camera.MXF";
    let path = fixture.0.join(name);
    // Five neutral frames from limited-range black (64) to white (940).
    let output = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-f", "lavfi", "-i"])
        .arg("nullsrc=s=320x192:r=25:d=0.2,format=yuv422p10le,geq=lum=64+219*N:cb=512:cr=512")
        .args(["-f", "lavfi", "-i", "sine=r=48000:d=0.2"])
        .args(["-c:v", "dnxhd", "-profile:v", "dnxhr_hqx"])
        .args(["-threads:v", "1"])
        .args(["-c:a", "pcm_s24le", "-ac", "2", "-f", "mxf"])
        .arg(&path)
        .output()
        .expect("ffmpeg is required for the MXF fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let (directory, report) = MediaDirectory::read_folder_with_report(&fixture.0).unwrap();
    assert_eq!(report.accepted, std::slice::from_ref(&path));
    assert!(report.skipped.is_empty());
    let media = directory.process_media_source().unwrap();
    let video = media.resolve_video(name).unwrap();
    assert_eq!(video.path, path);
    assert!(video.metadata.is_none());
    let audio = media.resolve_audio(name).unwrap();
    assert_eq!(audio.sample_rate(), 48_000);
    assert_eq!(audio.duration_in_samples(), 9_600);
    assert!(
        audio
            .get_range(0..100)
            .unwrap()
            .iter()
            .any(|s| s.abs() > 0.01)
    );

    let silent = directory
        .process_media_source_with_options(MediaProcessingOptions {
            decode_video_audio: false,
        })
        .unwrap();
    assert!(silent.resolve_audio(name).is_none());
    let source = &silent.resolve_video(name).unwrap().path;
    assert!((FFmpegDecoder::probe_duration(source).unwrap() - 0.2).abs() < 1e-6);
    unsafe {
        let mut decoder = FFmpegDecoder::new(source, 25, 1).unwrap();
        for (index, gray) in [0, 64, 128, 191, 255].into_iter().enumerate() {
            assert!(decoder.decode_up_to(index as i64).unwrap());
            let image = decoder
                .get_raw_frame()
                .convert_last_decoded_frame_into_svg_image(None)
                .unwrap();
            assert_eq!((image.width, image.height), (320, 192));
            let pixel = &image.data[..4];
            assert!(
                pixel[..3].iter().all(|v| v.abs_diff(gray) <= 3),
                "{index}: {pixel:?}"
            );
            assert_eq!(pixel[3], 255);
        }
        assert!(!decoder.decode_up_to(5).unwrap());
    }
}
