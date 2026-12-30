//! A moving paper boat under a procedural sky. Render a still from the workspace root.
//!
//! ```sh
//! cargo run --release -p fframes --example paper_light --features cli,compile-time-svgtree,ray-query -- --native-rays frame 2s
//! ```
//!
//! Use `3d` instead of `ray-query` and omit `--native-rays` to run on the CPU.

mod scene;

use std::process::ExitCode;

use fframes::cli::{self, clap};
use fframes::three_d::*;
use fframes::{
    AudioMap, Duration, FFramesContext, Frame, RenderOptions, Svgr, Video, lazy_static, svgr, usvgr,
};

#[derive(Debug, clap::Args)]
struct Options {
    /// Request native Metal or Vulkan ray queries. Requires the ray-query feature.
    #[arg(long, global = true)]
    native_rays: bool,
    /// Camera paths per pixel.
    #[arg(long, global = true, default_value_t = 16)]
    samples: u32,
    /// Apply the geometry-guided spatial filter before printing.
    #[arg(long, global = true)]
    denoise: bool,
}

struct PaperLight {
    set: scene::Set,
    film: Film,
    samples: u32,
    native_rays: bool,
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
        let mut tracer = renderer
            .clone()
            .ray_traced()
            .samples(self.samples)
            .bounces(4)
            .aperture(Aperture::polygon(9).vignetting(0.25));
        if self.native_rays {
            tracer = tracer.backend(TraceBackend::RayQuery);
        }
        let mut light = tracer.render_prepared(&rays, &camera);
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
    if args.app.native_rays {
        let tracer = Renderer::new(1, 1)
            .ray_traced()
            .backend(TraceBackend::RayQuery);
        match tracer.device() {
            Ok(device) => eprintln!("{} ray queries on {}", device.api, device.name),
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
        native_rays: args.app.native_rays,
        denoise: args.app.denoise,
    };
    cli::new(&video, RenderOptions::default()).args(args).run()
}
