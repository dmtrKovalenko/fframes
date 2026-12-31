#![cfg(all(not(target_arch = "wasm32"), not(feature = "tracing")))]

use fframes_media::{DecodeMode, FFmpegDecoder};
use std::process::Command;
use std::sync::Mutex;

struct Warnings(Mutex<Vec<String>>);
static WARNINGS: Warnings = Warnings(Mutex::new(Vec::new()));

impl log::Log for Warnings {
    fn enabled(&self, _: &log::Metadata) -> bool {
        true
    }
    fn log(&self, record: &log::Record) {
        if record.level() == log::Level::Warn && record.target().starts_with("fframes_media") {
            self.0.lock().unwrap().push(record.args().to_string());
        }
    }
    fn flush(&self) {}
}

#[test]
fn tagged_hdr_and_wide_gamut_videos_warn_once() {
    log::set_logger(&WARNINGS).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    for (transfer, primaries, expected) in [
        ("smpte2084", "bt2020", Some("PQ HDR")),
        // A reserved code.
        ("smpte2084", "13", Some("PQ HDR")),
        ("bt709", "smpte432", Some("P3-D65 primaries")),
        ("bt709", "bt709", None),
    ] {
        let path = std::env::temp_dir().join(format!(
            "fframes-color-{}-{transfer}-{primaries}.mkv",
            std::process::id()
        ));
        let source = format!(
            "testsrc2=size=32x32:rate=30,format=yuv420p10le,\
             setparams=range=limited:color_primaries={primaries}:color_trc={transfer}:colorspace=bt709"
        );
        let output = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                &source,
                "-frames:v",
                "3",
                "-c:v",
                "ffv1",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );

        let mut decoder =
            unsafe { FFmpegDecoder::new_with_mode(&path, 30, 1, DecodeMode::Software) }.unwrap();
        for index in 0..3 {
            assert!(unsafe { decoder.decode_up_to(index) }.unwrap());
            let info = decoder.retained_frame().unwrap().get_source_color();
            assert_eq!(info.transfer, Some(transfer));
            assert_eq!(info.primaries, (primaries != "13").then_some(primaries));
            assert_eq!(info.matrix, Some("bt709"));
            assert_eq!(info.range, Some("tv"));
        }
        drop(decoder);
        std::fs::remove_file(&path).unwrap();
        let messages = std::mem::take(&mut *WARNINGS.0.lock().unwrap());
        assert_eq!(
            messages.len(),
            usize::from(expected.is_some()),
            "{messages:?}"
        );
        if let Some(tag) = expected {
            assert!(messages[0].contains(tag), "{messages:?}");
        }
    }
}
