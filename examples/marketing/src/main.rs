use fframes::{EncoderOptions, RenderOptions, StaticMediaProvider, cli};
#[cfg(feature = "skia")]
use fframes_skia_renderer::cli::SkiaRenderers;
use marketing_example::{MarketingMedia, MarketingVideo};
use std::process::ExitCode;

fn main() -> ExitCode {
    let media = MarketingMedia::prepare().unwrap();

    let video = MarketingVideo {
        audio_track: "marketing.mp3",
        media: &media,
    };
    let runner = cli::new(
        &video,
        RenderOptions {
            media: Some(&media),
            load_system_fonts: true,
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx265"),
                sample_rate: 44100,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .backend(fframes::cpu::CpuRenderingBackend {
        cache_capacity: 30,
        ..Default::default()
    });
    #[cfg(feature = "skia")]
    let runner = runner
        .preview(fframes_native_player::cli_preview)
        .renderers(SkiaRenderers::default());
    runner.run()
}
