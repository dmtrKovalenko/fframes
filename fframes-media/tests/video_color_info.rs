#![cfg(all(not(target_arch = "wasm32"), not(feature = "tracing")))]

use fframes_media::{DecodeMode, FFmpegDecoder};
use std::process::Command;
use std::sync::Mutex;

// A custom logger sees every warning, even ones the default logger deduplicates.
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
fn ten_bit_video_warns_once_for_tagged_hdr_or_wide_gamut_only() {
    log::set_logger(&WARNINGS).unwrap();
    log::set_max_level(log::LevelFilter::Warn);
    for (transfer, primaries, expected) in [
        ("smpte2084", "bt2020", Some("PQ HDR")),
        // Matroska can carry a reserved primaries ID alongside valid PQ.
        ("smpte2084", "13", Some("PQ HDR")),
        ("arib-std-b67", "bt2020", Some("HLG HDR")),
        ("bt709", "bt2020", Some("BT.2020 primaries")),
        ("bt709", "smpte432", Some("P3-D65 primaries")),
        ("bt709", "bt709", None),
    ] {
        let file = format!(
            "fframes-color-{}-{transfer}-{primaries}.mkv",
            std::process::id()
        );
        let path = std::env::temp_dir().join(&file);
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
        assert!(WARNINGS.0.lock().unwrap().is_empty());
        for index in [0, 2, 0] {
            if index == 0 {
                unsafe { decoder.seek_to_offset(0) }.unwrap();
            }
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
            let (_, diagnostic) = messages[0].rsplit_once(&file).unwrap();
            assert!(diagnostic.contains(tag));
            assert_eq!(diagnostic.contains("HDR"), tag.contains("HDR"));
        }
    }
}
