//! Reveal daylight over a night scene. Use a grayscale still or the built-in
//! moving gradient. Export the selection alone as white with varying alpha.
//!
//! ```sh
//! cargo run -p fframes_skia_renderer --features cli --example luma_matte -- render -o dawn.mov
//! cargo run -p fframes_skia_renderer --features cli --example luma_matte -- --stdin --invert frame 0 -o preview < pass.png
//! cargo run -p fframes_skia_renderer --features cli --example luma_matte -- --stdin --coverage frame 0 -o mask < pass.png
//! ```

use fframes::{
    AudioMap, Color, Duration, EncoderOptions, FFramesContext, Frame, LumaMatte, RenderOptions,
    Svgr, Video,
    cli::{self, clap},
    ffmpeg_sys_fframes::AVPixelFormat::AV_PIX_FMT_ARGB,
    media::ImageData,
    svgr,
};
use fframes_skia_renderer::cli::SkiaRenderers;
use std::{io::Read, process::ExitCode};

#[derive(Clone, clap::Args)]
struct Options {
    /// Fit an image from standard input as a single-frame luminance matte.
    #[arg(long, global = true)]
    stdin: bool,
    /// Select dark areas. Transparent pixels and padding reveal no daylight.
    #[arg(long, global = true)]
    invert: bool,
    /// Output only the selection, as white with the selected alpha.
    #[arg(long, global = true)]
    coverage: bool,
}

struct Dawn<'a> {
    pass: Option<ImageData<'a>>,
    options: Options,
}

impl Video for Dawn<'_> {
    const WIDTH: usize = 640;
    const HEIGHT: usize = 360;
    const FPS: usize = 24;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(if self.pass.is_some() { 1 } else { 25 })
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame(&self, frame: Frame, _: &FFramesContext) -> Svgr<'_> {
        let drawing = if let Some(image) = &self.pass {
            // For a moving matte, use the same element with the current
            // image from Clip::image(&frame, ctx).
            svgr!(<image href={image.href()} width="640" height="360" preserveAspectRatio="xMidYMid meet"/>)
        } else {
            let center = frame.index as f32 * 32. - 64.;
            svgr!(
                <defs>
                    <linearGradient id="sweep" gradientUnits="userSpaceOnUse"
                        x1={center - 64.} x2={center + 64.} y1="0" y2="0">
                        <stop offset="0" stop-color="white"/>
                        <stop offset="1" stop-color="black"/>
                    </linearGradient>
                </defs>
                <rect width="640" height="360" fill="url(#sweep)"/>
            )
        };
        let mut matte = LumaMatte::new(drawing);
        if self.options.invert {
            matte = matte.inverted();
        }
        let scene = if self.options.coverage {
            matte.coverage(640, 360)
        } else {
            let night = landscape(false);
            let day = matte.reveal(640, 360, landscape(true));
            svgr!(
                {night}{day}
                <rect x="18" y="18" width="604" height="324" rx="8" fill="none" stroke="white" stroke-width="2"/>
            )
        };
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="640" height="360">
                {scene}
            </svg>
        )
    }
}

fn landscape(day: bool) -> Svgr<'static> {
    let [sky, distant, hills, lake, shore] = if day {
        ["#ffd596", "#e88760", "#93445f", "#e56057", "#452849"]
    } else {
        ["#182749", "#393f70", "#2a3357", "#405282", "#121932"]
    };
    let sky_detail = if day {
        svgr!(<circle cx="204" cy="144" r="77" fill="#fff4c9"/>)
    } else {
        svgr!(
            <circle cx="480" cy="90" r="37" fill="#efeddd"/>
            <circle cx="464" cy="76" r="34" fill={sky}/>
            <path d="M100 68h3 M256 108h3 M372 65h3 M564 138h3 M310 40h3" stroke="white" stroke-width="3"/>
        )
    };
    svgr!(
        <rect width="640" height="360" fill={sky}/>
        {sky_detail}
        <path d="M0 146 L124 210 L238 182 L420 98 L640 206 V260 H0Z" fill={distant}/>
        <path d="M0 190 L82 145 L242 227 L322 181 L419 225 L536 158 L640 210 V260 H0Z" fill={hills}/>
        <rect y="229" width="640" height="131" fill={lake}/>
        <path d="M0 256 Q108 240 340 360 H0Z M640 230 Q493 241 361 291 Q531 276 640 312Z" fill={shore}/>
        <path d="M134 249h90 M246 249h45 M211 267h163 M316 284h28 M284 307h53 M365 325h128" stroke="white" stroke-opacity="0.6" stroke-width="3"/>
    )
}

fn main() -> ExitCode {
    let args = cli::parse::<Options>();
    let mut bytes = Vec::new();
    let mut video = Dawn {
        pass: None,
        options: args.app.clone(),
    };
    let options = RenderOptions {
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("qtrle"),
            pixel_format: AV_PIX_FMT_ARGB,
            ..Default::default()
        },
        ..Default::default()
    };
    if args.app.stdin {
        if let Err(error) = std::io::stdin().read_to_end(&mut bytes) {
            return cli::new(&video, options).args(args).fail(error);
        }
        let Ok(image) = ImageData::new_from_bytes("pass", &bytes) else {
            return cli::new(&video, options)
                .args(args)
                .fail("Expected an encoded image such as a PNG on standard input");
        };
        video.pass = Some(image);
    }
    cli::new(&video, options)
        .args(args)
        .renderers(SkiaRenderers::default())
        .default_output("dawn.mov")
        .run()
}
