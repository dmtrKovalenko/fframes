//! A moving paper boat under a procedural sky. Render a still from the workspace root.
//!
//! ```sh
//! cargo run --release -p paper-light -- --denoise frame 2s
//! ```
//!
//! `--renderer cpu` traces on the CPU and `--renderer gpu` in compute shaders. Build with the
//! `ray-query` feature and pass `--native-rays` for Metal or Vulkan ray queries. Add
//! `videotoolbox` on macOS for hardware H.264 encoding.

mod scene;

use std::process::ExitCode;
use std::sync::OnceLock;

use fframes::cli::{self, clap};
use fframes::three_d::*;
use fframes::{
    AudioMap, Duration, EncoderOptions, FFramesContext, Frame, RenderOptions, Svgr, Video,
    YuvMatrix, svgr,
};
use fframes_skia_renderer::cli::SkiaRenderers;

#[derive(Debug, clap::Args)]
struct Options {
    /// Request native Metal or Vulkan ray queries. Requires the ray-query feature.
    #[arg(long, global = true)]
    native_rays: bool,
    /// Camera paths per pixel.
    #[arg(long, global = true, default_value_t = 16)]
    samples: u32,
    /// Maximum simultaneous video frames. Each frame also uses CPU threads
    /// for individual pixels, independent of this setting.
    #[arg(long, global = true, default_value_t = 2, value_parser = clap::value_parser!(u16).range(1..))]
    frame_jobs: u16,
    /// Apply the geometry-guided spatial filter before printing.
    #[arg(long, global = true)]
    denoise: bool,
}

struct PaperLight {
    set: scene::Set,
    film: Film,
    samples: u32,
    trace_backend: Option<TraceBackend>,
    trace_error: OnceLock<TraceError>,
    denoise: bool,
}

impl Video for PaperLight {
    const FPS: usize = 24;
    const WIDTH: usize = 1280;
    const HEIGHT: usize = 720;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(6.)
    }
    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let size = &ctx.current_video_size;
        let renderer = Renderer::new(size.width as u32, size.height as u32);
        let (scene, camera) = self.set.pose(frame.seconds());
        let rays = RayScene::new(&scene);
        let tracer = renderer
            .clone()
            .ray_traced()
            .samples(self.samples)
            .bounces(4)
            .aperture(Aperture::polygon(9).vignetting(0.25));
        // An explicit GPU run must fail if tracing falls back to the CPU.
        let mut light = if let Some(backend) = self.trace_backend {
            match tracer.backend(backend).try_render_prepared(&rays, &camera) {
                Ok(frame) => frame,
                Err(error) => {
                    let _ = self.trace_error.set(error);
                    return Svgr::empty();
                }
            }
        } else {
            tracer.render_prepared(&rays, &camera)
        };
        if self.denoise {
            let guides = renderer
                .guide_pass()
                .reflect(self.set.water)
                .capture(&rays, &camera, None);
            let filter = Denoiser {
                passes: 2,
                strength: 0.7,
                ..Denoiser::default()
            };
            let _ = filter.filter(&mut light, &guides, None);
        }
        let image = self.film.print(light).into_image();
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1280 720" width={Self::WIDTH} height={Self::HEIGHT}>
                <image href={image.href()} x="0" y="0" width="1280" height="720" />
            </svg>
        )
    }
}

fn main() -> ExitCode {
    let args = cli::parse::<Options>();
    // Cargo can unify wgpu features across examples. Keep both CPU runs on the CPU.
    let trace_backend = match args.renderer {
        _ if args.app.native_rays => Some(TraceBackend::RayQuery),
        Some(cli::Renderer::Cpu | cli::Renderer::SkiaCpu) => Some(TraceBackend::Cpu),
        Some(cli::Renderer::Gpu) => Some(TraceBackend::Compute),
        None => None,
    };
    if let Some(backend @ (TraceBackend::RayQuery | TraceBackend::Compute)) = trace_backend {
        let tracer = Renderer::new(1, 1).ray_traced().backend(backend);
        match tracer.device() {
            Ok(device) => eprintln!("{} {backend:?} on {}", device.api, device.name),
            Err(error) => {
                eprintln!("{error}");
                return ExitCode::FAILURE;
            }
        }
    }
    let video = PaperLight {
        set: scene::Set::new(),
        film: Film {
            exposure: 0.,
            saturation: 0.96,
            halation: Some(Halation::default()),
            grain: 1.2,
            ..Film::default()
        },
        samples: args.app.samples,
        trace_backend,
        trace_error: OnceLock::new(),
        denoise: args.app.denoise,
    };
    // A single 4K RGBA32F buffer is 127 MiB. Keep only a couple of frames
    // in flight while denoising and encoding overlap the GPU work.
    let backend = fframes::cpu::CpuRenderingBackend {
        concurrency: usize::from(args.app.frame_jobs),
        ..Default::default()
    };
    let options = RenderOptions {
        video_encoder_options: EncoderOptions {
            #[cfg(all(target_os = "macos", feature = "videotoolbox"))]
            preferred_encoder: Some("h264_videotoolbox"),
            bitrate: Some((8_000_000. * args.scale.unwrap_or(1.).clamp(0.5, 3.).powi(2)) as i64),
            qmin: 2,
            color_matrix: YuvMatrix::Bt709,
            ..EncoderOptions::default()
        },
        ..RenderOptions::default()
    };
    let result = cli::new(&video, options)
        .backend(backend)
        .renderers(SkiaRenderers::default())
        .args(args)
        .run();
    if let Some(error) = video.trace_error.get() {
        eprintln!("{error}");
        return ExitCode::FAILURE;
    }
    result
}
