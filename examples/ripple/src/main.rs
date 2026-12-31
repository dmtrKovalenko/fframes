use std::process::ExitCode;

use fframes::{EncoderOptions, RenderOptions, StaticMediaProvider, Video, YuvMatrix, cli};
#[cfg(feature = "skia")]
use fframes_skia_renderer::cli::SkiaRenderers;

use ripple::{Ripple, RippleMedia};

fn main() -> ExitCode {
    let media = RippleMedia::prepare().expect("embedded score");
    let runner = cli::new(
        &Ripple,
        RenderOptions {
            media: Some(&media),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("crf", "17"), ("preset", "medium")]),
                color_matrix: YuvMatrix::Bt709,
                gop_size: Ripple::FPS as i32,
                ..Default::default()
            },
            audio_encoder_options: EncoderOptions {
                sample_rate: 48_000,
                bitrate: Some(256_000),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    #[cfg(feature = "skia")]
    let runner = runner
        .renderers(SkiaRenderers::default())
        .preview(fframes_native_player::cli_preview);
    runner.run()
}
