use std::process::ExitCode;

use fframes::{
    AudioMixOptions, EncoderOptions, LimiterOptions, RenderOptions, StaticMediaProvider, Video,
    YuvMatrix, cli,
};
use fframes_skia_renderer::cli::SkiaRenderers;

use fix_the_moon::{FixTheMoon, FixTheMoonMedia};

fn main() -> ExitCode {
    // `MOON_HEIGHT=540` paints a smaller picture for a quick look.
    let height = std::env::var("MOON_HEIGHT")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(FixTheMoon::HEIGHT);
    let video = FixTheMoon::new(height);
    let media = FixTheMoonMedia::prepare().expect("the media folder");
    cli::new(
        &video,
        RenderOptions {
            media: Some(&media),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("crf", "17"), ("preset", "medium")]),
                color_matrix: YuvMatrix::Bt709,
                gop_size: FixTheMoon::FPS as i32 * 2,
                ..Default::default()
            },
            audio_encoder_options: EncoderOptions {
                sample_rate: 48_000,
                bitrate: Some(256_000),
                ..Default::default()
            },
            // About -15 LUFS, with a true peak below -1 dB.
            audio_mix: AudioMixOptions {
                master_gain_db: 2.0,
                limiter: Some(LimiterOptions {
                    ceiling_db: -1.6,
                    ..Default::default()
                }),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .renderers(SkiaRenderers::default())
    .preview(fframes_native_player::cli_preview)
    .run()
}
