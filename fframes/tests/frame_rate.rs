#![cfg(not(target_arch = "wasm32"))]

use fframes::ffmpeg_sys_fframes::{
    avformat_close_input, avformat_find_stream_info, avformat_open_input,
};
use fframes::{
    Encoder, EncoderFrame, EncoderOptions, EncoderOutput, FFramesLoggerVariant, FrameRate,
    RenderEncodingResult, RenderOptions, make_logger,
};

const FRAMES: i64 = 30;

fn encode(
    path: &std::path::Path,
    encoder: &str,
    codec_params: Option<&[(&str, &str)]>,
) -> RenderEncodingResult<()> {
    let options = RenderOptions {
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some(encoder),
            codec_params,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let encoder = Encoder::new_with_frame_rate(
            EncoderOutput::Final { with_audio: false },
            64,
            64,
            FrameRate::new(30_000, 1001).unwrap(),
            path,
            &options,
            &make_logger(FFramesLoggerVariant::Silent),
        )?;
        let mut frame = EncoderFrame::new(&encoder.video_stream)?;
        for pts in 0..FRAMES {
            frame.fill_from_rgba_pixmap(&[128; 64 * 64 * 4]);
            frame.set_pts(pts);
            encoder.send_frame(&encoder.video_stream, &frame)?;
        }
        encoder.flush_stream(&encoder.video_stream)
    }
}

#[test]
fn direct_encoder_keeps_a_fractional_rate() {
    let path = std::env::temp_dir().join(format!("fframes-rate-{}.mp4", uuid::Uuid::new_v4()));
    encode(&path, "mpeg4", Some(&[])).unwrap();

    let filename = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    let mut input = std::ptr::null_mut();
    unsafe {
        let status = avformat_open_input(
            &raw mut input,
            filename.as_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
        );
        assert_eq!(status, 0);
        assert!(avformat_find_stream_info(input, std::ptr::null_mut()) >= 0);
        let stream = &**(*input).streams;
        let (rate, base) = (stream.avg_frame_rate, stream.time_base);
        assert_eq!((rate.num, rate.den), (30_000, 1001));
        // exactly 30 * 1001 / 30000 seconds
        assert_eq!(
            stream.duration * i64::from(base.num) * 30_000,
            FRAMES * 1001 * i64::from(base.den)
        );
        avformat_close_input(&raw mut input);
    }
    std::fs::remove_file(path).unwrap();
}

#[test]
fn conflicting_time_base_does_not_open_the_output() {
    let path = std::env::temp_dir().join(format!("fframes-rate-{}.mp4", uuid::Uuid::new_v4()));
    assert!(encode(&path, "mpeg4", Some(&[("time_base", "1/60")])).is_err());
    assert!(!path.exists());
}

#[cfg(feature = "h265")]
#[test]
fn x265_keyframes_have_no_leading_pictures() {
    let path = std::env::temp_dir().join(format!("fframes-gop-{}.mp4", uuid::Uuid::new_v4()));
    encode(&path, "libx265", None).unwrap();
    let probe = std::process::Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", "packet=pts,flags"])
        .args(["-of", "csv=p=0"])
        .arg(&path)
        .output()
        .unwrap();
    std::fs::remove_file(path).unwrap();
    assert!(probe.status.success(), "{probe:?}");

    // A reader starting at a keyframe must not skip earlier pictures stored after it.
    let mut key_pts = 0;
    for packet in String::from_utf8(probe.stdout).unwrap().lines() {
        let (pts, flags) = packet.split_once(',').unwrap();
        let pts = pts.parse::<i64>().unwrap();
        if flags.contains('K') {
            key_pts = pts;
        }
        assert!(pts >= key_pts, "PTS {pts} precedes keyframe {key_pts}");
    }
    assert!(key_pts > 0, "expected a second GOP");
}
