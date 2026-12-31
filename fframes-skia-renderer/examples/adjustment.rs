//! A comparison wipe inside a postcard. The sky and hills share a correction,
//! while the frame and the badge stay in color. No media files required.
//!
//! ```sh
//! cargo run -p fframes_skia_renderer --features cli --example adjustment -- frame 24 -o split
//! cargo run -p fframes_skia_renderer --features cli --example adjustment -- --amount 0.7 render -o wipe.mov
//! ```
//!
//! Use --amount 0 to bypass, --wipe 0.25 to hold the split, or --clip shot.mov
//! to try a local video. The silent demo center-crops the video and loops short
//! inputs. Load a saved mix with --params-json settings.json, for example
//! `{"amount":0.7,"wipe":0.25}`.

use std::path::Path;
use std::process::ExitCode;

use fframes::{
    AudioMap, Clip, Color, Duration, DynamicMediaProvider, EncoderOptions, FFramesContext, Frame,
    RenderOptions, SvgAdjustment, Svgr, Video,
    cli::{self, ArgExt, clap},
    ffmpeg_sys_fframes::AVPixelFormat::AV_PIX_FMT_ARGB,
    media::{FFmpegDecoder, VideoMedia},
    svgr,
};
use fframes_skia_renderer::cli::SkiaRenderers;

#[derive(clap::Args, Clone)]
struct Postcard {
    /// Center-crop a local video for the silent demo. Short inputs loop.
    #[arg(long, global = true)]
    clip: Option<std::path::PathBuf>,
    /// Strength of the correction on the left.
    #[arg(long, global = true, default_value_t = 1., slider(0.0..=1.0, 0.01))]
    amount: f32,
    /// Fixed split position. By default sweep from original to corrected in two seconds.
    #[arg(long, global = true, slider(0.0..=1.0, 0.01))]
    wipe: Option<f32>,
}

impl Video for Postcard {
    const WIDTH: usize = 640;
    const HEIGHT: usize = 360;
    const FPS: usize = 24;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(49)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let split = self.wipe.unwrap_or(frame.index as f32 / 48.) * 560.;
        // Use one image for both sides so the antialiasing is identical.
        let image = if self.clip.is_some() {
            Clip::new("input", ..).looping().image(&frame, ctx)
        } else {
            ctx.render_svgr(
                svgr!(
                    <svg xmlns="http://www.w3.org/2000/svg" width="560" height="280">
                        <defs>
                            <linearGradient id="sky" x2="0" y2="100%">
                                <stop stop-color="#dd4865"/>
                                <stop offset="1" stop-color="#ffc04a"/>
                            </linearGradient>
                        </defs>
                        <rect width="560" height="280" fill="url(#sky)"/>
                        <circle cx="345" cy="125" r="77" fill="#fff6a2"/>
                        <path d="M0 157 L145 82 L370 220 L472 157 L560 218 V280 H0Z" fill="#b34368"/>
                        <path d="M0 236 L194 171 L288 209 L425 128 L560 173 V280 H0Z" fill="#413f7a"/>
                        <path d="M0 204 Q275 319 560 190 V280 H0Z" fill="#122b4b"/>
                    </svg>
                ),
                560,
                280,
            )
        };
        let Some(image) = image else {
            return Svgr::empty();
        };
        let landscape = svgr!(<image width="560" height="280" href={image.href()} preserveAspectRatio="xMidYMid slice"/>);
        let corrected = SvgAdjustment::new(svgr!(<feColorMatrix type="saturate" values="0"/>))
            .amount(if split == 0. { 0. } else { self.amount })
            .mask(svgr!(<rect width={split} height="280"/>))
            .apply(560, 280, landscape);

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 640 360"
                width={ctx.current_video_size.width} height={ctx.current_video_size.height}>
                <rect x="20" y="20" width="600" height="320" rx="20" fill="#74dfc1" fill-opacity="0.8"/>
                <g transform="translate(40 40)">{corrected}</g>
                <circle cx="80" cy="80" r="20" fill="#fffaea"/>
                <circle cx="80" cy="80" r="12" fill="#f14538"/>
            </svg>
        )
    }
}

const OUTPUT: &str = "wipe.mov";

// Check single-file destinations before passing the local clip to the demo.
fn replaces_clip(command: Option<&cli::Command>, input: &Path) -> bool {
    use cli::{AudioCommand, Command};
    let output: &Path = match command {
        None => Path::new(OUTPUT),
        Some(Command::Render(render)) => render.output.as_deref().unwrap_or(Path::new(OUTPUT)),
        Some(Command::Strip(strip)) => &strip.output,
        Some(Command::Onion(onion)) => &onion.output,
        Some(
            Command::Svg(cli::SvgArgs {
                output: Some(output),
                ..
            })
            | Command::Audio(
                AudioCommand::Render { output, .. }
                | AudioCommand::Analyze {
                    waveform: Some(output),
                    ..
                },
            ),
        ) => output,
        _ => return false,
    };
    let name = output.to_string_lossy();
    let output = if matches!(command, Some(Command::Render(_))) {
        Path::new(name.strip_prefix("file:").unwrap_or(&name))
    } else {
        output
    };
    // The CLI creates missing directories before writing. Resolve e.g.
    // new/../shot.mov the same way, even when new doesn't exist yet.
    if let Some(parent) = output.parent()
        && parent
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        let _ = std::fs::create_dir_all(parent);
    }
    output.is_file() && same_file::is_same_file(input, output).unwrap_or(true)
}

fn main() -> ExitCode {
    let args = cli::parse::<Postcard>();
    let video = args.app.clone();
    let mut media = DynamicMediaProvider::default();
    if let Some(input) = &video.clip {
        // Use an absolute local path so FFmpeg can't interpret a filename
        // like file:shot.mov as a protocol and open another file.
        let Some(path) = std::path::absolute(input).ok().filter(|path| {
            path.is_file() && path.to_str().is_some() && FFmpegDecoder::probe_duration(path).is_ok()
        }) else {
            return cli::new(&video, RenderOptions::default())
                .args(args)
                .fail(format!(
                    "Expected a local video with a known duration at {}",
                    input.display()
                ));
        };
        if replaces_clip(args.command.as_ref(), &path) {
            return cli::new(&video, RenderOptions::default())
                .args(args)
                .fail("Choose an output file different from the input clip");
        }
        media = media.with_video(
            "input",
            VideoMedia {
                path,
                metadata: None,
            },
        );
    }
    let options = RenderOptions {
        media: Some(&media),
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("qtrle"),
            pixel_format: AV_PIX_FMT_ARGB,
            ..Default::default()
        },
        ..Default::default()
    };
    cli::new(&video, options)
        .args(args)
        .renderers(SkiaRenderers::default())
        .default_output(OUTPUT)
        .run()
}
