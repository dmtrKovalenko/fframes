//! Check the muxed clock independently of the encoder's in-memory time base.
#![cfg(not(target_arch = "wasm32"))]

use std::ffi::CString;

use fframes::concatenator::AvPacketAutoFree;
use fframes::ffmpeg_sys_fframes::{
    AV_PKT_FLAG_DISCARD, av_packet_unref, av_read_frame, avformat_close_input,
    avformat_find_stream_info, avformat_open_input,
};
use fframes::{
    Encoder, EncoderFrame, EncoderOptions, EncoderOutput, FFramesLoggerVariant, FrameRate,
    RenderEncodingError, RenderOptions, make_logger,
};

const VIDEO_ENCODER: &str = if cfg!(feature = "h264") {
    "libx264"
} else {
    "mpeg4"
};

#[test]
fn direct_encoder_keeps_fractional_frame_and_audio_boundaries() {
    let directory = std::env::temp_dir().join(format!("fframes-rate-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let logger = make_logger(FFramesLoggerVariant::Silent);
    let options = RenderOptions {
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some(VIDEO_ENCODER),
            codec_params: Some(&[("bf", "2"), ("threads", "1")]),
            ..Default::default()
        },
        audio_encoder_options: EncoderOptions {
            preferred_encoder: Some("pcm_s16le"),
            sample_rate: 48_000,
            ..Default::default()
        },
        ..Default::default()
    };
    for (frames, file, with_audio) in [(24, "out.mp4", false), (30, "out.mov", true)] {
        let rate = FrameRate::new(frames * 1000, 1001).unwrap();
        let path = directory.join(file);
        unsafe {
            {
                let encoder = Encoder::new_with_frame_rate(
                    EncoderOutput::Final { with_audio },
                    64,
                    64,
                    rate,
                    &path,
                    &options,
                    &logger,
                )
                .unwrap();
                let mut frame = EncoderFrame::new(&encoder.video_stream).unwrap();
                for pts in 0..frames {
                    frame.fill_from_rgba_pixmap(&[128; 64 * 64 * 4]);
                    frame.set_pts(pts);
                    encoder.send_frame(&encoder.video_stream, &frame).unwrap();
                }
                encoder.flush_stream(&encoder.video_stream).unwrap();
                if let Some(audio) = &encoder.audio_stream {
                    let mut block = EncoderFrame::new(audio).unwrap();
                    let total = rate.sample_at(frames as usize, 48_000);
                    for start in (0..total).step_by(1024) {
                        let samples = &[0.25; 1024][..(total - start).min(1024)];
                        block
                            .fill_from_stereo(start as i64, samples, samples)
                            .unwrap();
                        encoder.send_frame(audio, &block).unwrap();
                    }
                    encoder.flush_stream(audio).unwrap();
                }
            }
            let filename = CString::new(path.to_str().unwrap()).unwrap();
            let mut input = std::ptr::null_mut();
            assert_eq!(
                avformat_open_input(
                    &raw mut input,
                    filename.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                0
            );
            assert!(avformat_find_stream_info(input, std::ptr::null_mut()) >= 0);
            assert_eq!((*input).nb_streams, 1 + u32::from(with_audio));
            let video = &**(*input).streams;
            let avg = video.avg_frame_rate;
            assert_eq!(FrameRate::new(avg.num, avg.den), Some(rate));
            // The muxer may change the time base. Compare exact times even for
            // the last frame, without rounding a packet back to a frame index.
            let time_base = video.time_base;
            let ticks = |pts: i64| pts * i64::from(time_base.num) * i64::from(rate.numerator());
            let interval = i64::from(time_base.den) * i64::from(rate.denominator());
            assert_eq!(ticks(video.duration), i64::from(frames) * interval);
            if with_audio {
                let audio = &**(*input).streams.add(1);
                assert_eq!(audio.time_base.num, 1);
                assert_eq!(audio.time_base.den, 48_000);
                assert_eq!(audio.duration, 48_048);
            }
            let mut pts = Vec::new();
            let mut audio_end = 0;
            let mut packet = AvPacketAutoFree::new();
            while av_read_frame(input, packet.get()) >= 0 {
                let raw = packet.get_mut();
                assert_eq!(raw.flags & AV_PKT_FLAG_DISCARD, 0);
                if raw.stream_index == 0 {
                    assert_eq!(ticks(raw.duration), interval);
                    pts.push(ticks(raw.pts));
                } else {
                    assert_eq!(raw.stream_index, 1);
                    assert_eq!(raw.pts, audio_end);
                    assert!(raw.duration > 0);
                    audio_end += raw.duration;
                }
                av_packet_unref(packet.get());
            }
            avformat_close_input(&raw mut input);
            assert_eq!(audio_end, if with_audio { 48_048 } else { 0 });
            pts.sort_unstable(); // B-frames can arrive out of presentation order.
            assert_eq!(
                pts,
                (0..i64::from(frames))
                    .map(|i| i * interval)
                    .collect::<Vec<_>>()
            );
        }
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn conflicting_time_base_does_not_open_the_output() {
    let path = std::env::temp_dir().join(format!("fframes-rate-{}.mp4", uuid::Uuid::new_v4()));
    let options = RenderOptions {
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some(VIDEO_ENCODER),
            codec_params: Some(&[("time_base", "1/60")]),
            ..Default::default()
        },
        ..Default::default()
    };
    for (num, den) in [(30_000, 1001), (60, 2)] {
        let result = unsafe {
            Encoder::new_with_frame_rate(
                EncoderOutput::Final { with_audio: false },
                64,
                64,
                FrameRate::new(num, den).unwrap(),
                &path,
                &options,
                &make_logger(FFramesLoggerVariant::Silent),
            )
        };
        assert!(matches!(
            result,
            Err(RenderEncodingError::InvalidArgument(_))
        ));
        assert!(!path.exists());
    }
}
