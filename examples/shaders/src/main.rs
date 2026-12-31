use fframes::cli::{self, clap};
use fframes::{EncoderOptions, RenderOptions, StaticMediaProvider};
use fframes_skia_renderer::{SkiaPipelineConfig, cli::SkiaRenderers};
use shaders_example::{ShaderArgs, ShadersMedia, ShadersVideo};
use std::process::ExitCode;

#[derive(Debug, clap::Args)]
struct Args {
    #[command(flatten)]
    shader: ShaderArgs,
    #[arg(long, default_value = "libx264", global = true)]
    video_codec: String,
}

fn main() -> ExitCode {
    let args = cli::parse::<Args>();
    let media = ShadersMedia::prepare().unwrap();
    let video = ShadersVideo::new(&media, args.app.shader.clone());
    let video_codec = args.app.video_codec.clone();
    // `crf` and `preset` are options of x264 and x265. Other encoders keep their defaults.
    let codec_params: &[(&str, &str)] = if matches!(video_codec.as_str(), "libx264" | "libx265") {
        &[("crf", "20"), ("preset", "slow")]
    } else {
        &[]
    };

    // Shaders run on the Skia backend's own GPU surface; the tiny-skia CPU
    // backend (`--renderer cpu`) draws nothing in their place.
    cli::new(
        &video,
        RenderOptions {
            media: Some(&media),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some(&video_codec),
                codec_params: Some(codec_params),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .args(args)
    .preview(fframes_native_player::cli_preview)
    .renderers(SkiaRenderers::gpu(SkiaPipelineConfig::default()))
    .run()
}
