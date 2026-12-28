use std::process::ExitCode;

use fframes::{EncoderOptions, RenderOptions, StaticMediaProvider, Video, YuvMatrix, cli};
use fframes_skia_renderer::cli::SkiaRenderers;

use murmuration::{Seven, SevenMedia};

fn main() -> ExitCode {
    let media = SevenMedia::prepare().expect("embedded media");
    cli::new(
        &Seven::new(),
        RenderOptions {
            media: Some(&media),
            default_font: "IM FELL Double Pica",
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("crf", "17"), ("preset", "medium")]),
                color_matrix: YuvMatrix::Bt709,
                gop_size: Seven::FPS as i32 * 2,
                ..Default::default()
            },
            audio_encoder_options: EncoderOptions {
                sample_rate: 48_000,
                bitrate: Some(256_000),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .renderers(SkiaRenderers::default())
    .preview(fframes_native_player::cli_preview)
    .run()
}
