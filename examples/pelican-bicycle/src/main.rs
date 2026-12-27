use std::process::ExitCode;

use fframes::{EncoderOptions, RenderOptions, StaticMediaProvider, YuvMatrix, cli};
use fframes_skia_renderer::cli::SkiaRenderers;

use pelican_bicycle::{Pelican, PelicanMedia};

fn main() -> ExitCode {
    let media = PelicanMedia::prepare().expect("embedded sounds");
    let video = Pelican::new();
    cli::new(
        &video,
        RenderOptions {
            media: Some(&media),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("crf", "18"), ("preset", "medium")]),
                color_matrix: YuvMatrix::Bt709,
                ..Default::default()
            },
            audio_encoder_options: EncoderOptions {
                sample_rate: 48_000,
                bitrate: Some(192_000),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .renderers(SkiaRenderers::default())
    .preview(fframes_native_player::cli_preview)
    .run()
}
