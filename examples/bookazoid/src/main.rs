use std::process::ExitCode;

use bookazoid::{Bookazoid, BookazoidMedia};
use fframes::{EncoderOptions, RenderOptions, StaticMediaProvider, cli};
use fframes_skia_renderer::cli::SkiaRenderers;

fn main() -> ExitCode {
    let media = BookazoidMedia::prepare().expect("embedded fonts");
    cli::new(
        &Bookazoid,
        RenderOptions {
            media: Some(&media),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("crf", "16"), ("preset", "medium"), ("tune", "animation")]),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .preview(fframes_native_player::cli_preview)
    .renderers(SkiaRenderers::default())
    .run()
}
