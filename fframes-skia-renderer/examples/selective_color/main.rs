//! Compare a selective color correction on the right to the same image on the left.
//!
//! ```sh
//! cargo run -p fframes_skia_renderer --features cli --example selective_color -- frame 24 -o compare
//! cargo run -p fframes_skia_renderer --features cli --example selective_color -- --matte --radius 0.24 frame 0 -o key
//! cargo run -p fframes_skia_renderer --features cli --example selective_color -- --stdin --shift 0 --gain 0 render -o less-red.mov < still.png
//! ```
//!
//! Supply an SDR still or use the built-in drawing. Pick a hue, inspect the
//! black-and-white selection with `--matte`, then narrow the ranges or add a
//! circular window if other objects share those colors. For a fixed mix, try
//! `--amount 1` or load `{"min-sat":0.55,"shift":0,"gain":0,"amount":1}` with
//! `--params-json`. Both panels fit the input into 480 × 320 at default scale.
//! These are HSL lightness values on sampled RGB, with no color conversion,
//! tracking or spatial blur.

use fframes::{
    AudioMap, Color, Duration, EncoderOptions, FFramesContext, Frame, RenderOptions, Shader,
    ShaderUniforms, Svgr, Video,
    cli::{self, ArgExt, Renderer, clap},
    ffmpeg_sys_fframes::AVPixelFormat::AV_PIX_FMT_ARGB,
    media::ImageData,
    svgr,
};
use fframes_skia_renderer::cli::SkiaRenderers;
use std::{io::Read, process::ExitCode};

#[derive(Clone, clap::Args)]
struct Controls {
    /// Read one encoded image from standard input instead of drawing the boats.
    #[arg(long, global = true)]
    stdin: bool,
    /// Show the selection as white on black, keeping the source alpha.
    #[arg(long, global = true)]
    matte: bool,
    /// Hue in degrees. Red wraps around zero.
    #[arg(long, global = true, default_value_t = 0., slider(0.0..=360.0, 1.0))]
    hue: f32,
    /// Fully select this many degrees on each side of the center.
    #[arg(long, global = true, default_value_t = 12., slider(0.0..=180.0, 1.0))]
    hue_width: f32,
    /// Fade to zero over this many additional degrees.
    #[arg(long, global = true, default_value_t = 12., slider(0.0..=180.0, 1.0))]
    feather: f32,
    /// Lowest fully selected HSL saturation.
    #[arg(long, global = true, default_value_t = 0.55, slider(0.0..=1.0, 0.01))]
    min_sat: f32,
    /// Highest fully selected HSL saturation.
    #[arg(long, global = true, default_value_t = 1., slider(0.0..=1.0, 0.01))]
    max_sat: f32,
    /// Lowest fully selected HSL lightness.
    #[arg(long, global = true, default_value_t = 0.15, slider(0.0..=1.0, 0.01))]
    min_light: f32,
    /// Highest fully selected HSL lightness.
    #[arg(long, global = true, default_value_t = 0.85, slider(0.0..=1.0, 0.01))]
    max_light: f32,
    /// Feather outside the saturation and lightness ranges.
    #[arg(long, global = true, default_value_t = 0.05, slider(0.0..=1.0, 0.01))]
    softness: f32,
    /// Limit the selection to a circle. Radius in fractions of the short side, zero disables.
    #[arg(long, global = true, default_value_t = 0., slider(0.0..=2.0, 0.01))]
    radius: f32,
    /// Window center from left (0) to right (1) in the image.
    #[arg(long, global = true, default_value_t = 0.5, slider(0.0..=1.0, 0.01))]
    center_x: f32,
    /// Window center from top (0) to bottom (1) in the image.
    #[arg(long, global = true, default_value_t = 0.5, slider(0.0..=1.0, 0.01))]
    center_y: f32,
    /// Fade outward from the circle by this fraction of the short side.
    #[arg(long, global = true, default_value_t = 0.08, slider(0.0..=1.0, 0.01))]
    edge: f32,
    /// Rotate the selected colors by this many degrees.
    #[arg(long, global = true, default_value_t = -115., allow_negative_numbers = true, slider(-180.0..=180.0, 1.0))]
    shift: f32,
    /// Multiply selected saturation. Use zero to remove color.
    #[arg(long, global = true, default_value_t = 1., slider(0.0..=2.0, 0.01))]
    gain: f32,
    /// Mix corrected RGB into the original. Defaults to a one-second fade in.
    #[arg(long, global = true, slider(0.0..=1.0, 0.01))]
    amount: Option<f32>,
}

struct Comparison<'a> {
    image: Option<ImageData<'a>>,
    controls: Controls,
    shader: Shader,
}

impl Comparison<'_> {
    // Pass the image from Clip::image or ctx.get_image here to use the same
    // correction on a video frame or on one still in a larger composition.
    fn adjust(
        &self,
        frame: &Frame,
        image: &ImageData<'_>,
        amount: f32,
        matte: bool,
    ) -> ImageData<'static> {
        let c = &self.controls;
        self.shader.draw(
            frame,
            ShaderUniforms::new()
                .image("source", image)
                .float2(
                    "sourceSize",
                    image.metadata.width as f32,
                    image.metadata.height as f32,
                )
                .float3("hueBand", c.hue, c.hue_width, c.feather)
                .float4("ranges", c.min_sat, c.max_sat, c.min_light, c.max_light)
                .float("softness", c.softness)
                .float4("window", c.center_x, c.center_y, c.radius, c.edge)
                .float3("correction", c.shift, c.gain, amount)
                .int("showMatte", i32::from(matte)),
        )
    }
}

impl Video for Comparison<'_> {
    const WIDTH: usize = 960;
    const HEIGHT: usize = 368;
    const FPS: usize = 24;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(25)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let Some(image) = self.image.clone().or_else(|| boats(ctx)) else {
            return Svgr::empty();
        };
        let amount = self.controls.amount.unwrap_or(frame.index as f32 / 24.);
        // The same sampler and source on both sides, with a true bypass on the left.
        let before = self.adjust(&frame, &image, 0., false);
        let after = self.adjust(&frame, &image, amount, self.controls.matte);
        // Shader elements fill their box. Fit it to the image aspect first.
        let w = image.metadata.width as f32;
        let h = image.metadata.height as f32;
        let scale = (480. / w).min(320. / h);
        let (w, h) = (w * scale, h * scale);
        let (x, y) = ((480. - w) * 0.5, (320. - h) * 0.5);
        let label = if self.controls.matte {
            "SELECTION"
        } else {
            "CORRECTED"
        };
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="960" height="368">
                <image href={before.href()} x={x} y={y} width={w} height={h}/>
                <image href={after.href()} x={480. + x} y={y} width={w} height={h}/>
                <rect y="320" width="960" height="48" fill="#14273f"/>
                <g font-family="DejaVu Sans, Arial, sans-serif" font-size="14" font-weight="bold" fill="#f7f6e8" letter-spacing="2">
                    <text x="42" y="350">"ORIGINAL"</text>
                    <text x="522" y="350">{label}</text>
                </g>
                <circle cx="24" cy="345" r="6" fill="#f0353d"/>
                <circle cx="504" cy="345" r="6" fill="#f0353d"/>
            </svg>
        )
    }
}

fn boats(ctx: &FFramesContext) -> Option<ImageData<'static>> {
    // Two matching flags, a red sail and a muted pink sail to try narrowing the key.
    ctx.render_svgr(svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="480" height="320">
            <rect width="480" height="320" fill="#ffdbad"/>
            <circle cx="351" cy="75" r="45" fill="#fff6cf"/>
            <path fill="#fb9e62" d="M0 130 L83 90 L195 168 L347 113 L480 161 V222 H0Z"/>
            <path fill="#347590" d="M0 182 L70 159 L123 170 L307 198 L480 156 V227 H0Z"/>
            <rect y="210" width="480" height="110" fill="#55c5bd"/>
            <path fill="#278994" d="M0 247 Q110 215 229 249 T480 238 V320 H0Z"/>
            <path fill="#196078" d="M0 279 Q130 306 245 272 T480 282 V320 H0Z"/>
            <path stroke="#14273f" stroke-width="4" d="M224 32 V224 M401 117 V240"/>
            <path fill="#ef303a" d="M222 32 V50 L181 40Z M399 117 V132 L366 124Z"/>
            <path fill="#fcf6da" d="M215 66 L215 208 H81Z M393 143 V224 H335Z"/>
            <path fill="#ef303a" d="M233 54 L331 208 H233Z"/>
            <path fill="#b41533" d="M233 54 Q255 164 331 208 H233Z"/>
            <path fill="#d59596" d="M409 143 L464 224 H409Z"/>
            <path fill="#14273f" d="M63 218 H344 L310 240 H93Z M325 232 H474 L452 250 H349Z"/>
            <path stroke="#fdf1ce" stroke-width="4" d="M86 255 H187 M197 255 H233 M322 264 H423 M33 289 H121 M222 297 H276"/>
        </svg>
    ), 480, 320)
}

fn main() -> ExitCode {
    let args = cli::parse::<Controls>();
    let mut bytes = Vec::new();
    let mut video = Comparison {
        image: None,
        controls: args.app.clone(),
        shader: Shader::sksl(include_str!("selection.sksl")),
    };
    let options = RenderOptions {
        load_system_fonts: true,
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("qtrle"),
            pixel_format: AV_PIX_FMT_ARGB,
            ..Default::default()
        },
        ..Default::default()
    };
    if args.renderer == Some(Renderer::Cpu) {
        return cli::new(&video, options)
            .args(args)
            .fail("Use --renderer skia-cpu or gpu for this shader");
    }
    let c = &video.controls;
    if c.min_sat > c.max_sat || c.min_light > c.max_light {
        return cli::new(&video, options)
            .args(args)
            .fail("Minimum saturation and lightness must not exceed their maxima");
    }
    if c.stdin {
        if let Err(e) = std::io::stdin().read_to_end(&mut bytes) {
            return cli::new(&video, options).args(args).fail(e);
        }
        match ImageData::new_from_bytes("stdin", &bytes) {
            Ok(image) => video.image = Some(image),
            Err(_) => {
                return cli::new(&video, options)
                    .args(args)
                    .fail("Expected one encoded image such as a PNG on standard input");
            }
        }
    }
    cli::new(&video, options)
        .args(args)
        .renderers(SkiaRenderers {
            default: Some(Renderer::SkiaCpu),
            ..Default::default()
        })
        .default_output("selective-color.mov")
        .run()
}

#[cfg(test)]
mod tests;
