//! Real-time native preview of an fframes [`Video`] in a desktop window, rendered by the
//! Skia backend. The GPU backends draw into the swapchain of the window (a `CAMetalLayer`
//! drawable or a Vulkan swapchain image) and no frame is read back.
//!
//! ```rust,ignore
//! fn main() {
//!     let media = MyVideoMedia::prepare().unwrap();
//!     let video = MyVideo { media: &media };
//!
//!     fframes_native_player::play(&video, &fframes_native_player::PlayerOptions {
//!         media: Some(&media),
//!         ..Default::default()
//!     })
//!     .unwrap();
//! }
//! ```
//!
//! Controls (vim keys or arrows):
//! - `Space` (or click the video): play/pause
//! - `h`/`l` or `←`/`→`: seek one second back/forward
//! - `j`/`k` or `↓`/`↑` (also `,`/`.`): step one frame back/forward, pauses
//! - `g`/`G` or `Home`/`End`: first/last frame, `0`-`9`: jump to 0-90%
//! - the control bar (shown while paused or when the pointer moves): back, play/pause,
//!   forward, a seek slider, looping and full screen, `b` hides it
//! - `r`: toggle looping, `f`: full screen, `q`/`Esc`: quit
//!
//! [`play`] must be called from the main thread and only once per process (a winit
//! requirement on macOS).

mod app;
#[cfg(feature = "audio")]
mod audio;
mod controls;
mod error;
mod icons;
mod options;
mod presenter;
mod scheduler;

pub use error::*;
pub use options::*;

use std::collections::HashMap;
use std::sync::Mutex;

use fframes::{
    FFramesContext, FFramesRendererRuntime, TimeBase, Video, VideoDecodersWorker, VideoSize, usvgr,
};
use winit::dpi::LogicalSize;
use winit::event_loop::EventLoop;

use crate::app::{App, AppConfig, FrameReady};
use crate::presenter::WorkerBackend;
use crate::scheduler::Scheduler;

/// Give all workers the same static image cache and the device of the window.
/// Offscreen Skia contexts are created lazily when a video nests an SVG.
fn render_workers(
    device: &WorkerBackend,
    count: usize,
    work: impl Fn(&fframes::SvgrImages<'_>) + Sync,
) {
    let rasterizer: Box<dyn fframes::SvgrRasterizer + '_> = match device.wait() {
        Some(gpu) => Box::new(fframes_skia_renderer::SkiaSvgrRasterizer::new(
            gpu.as_ref(),
            fframes_skia_renderer::SkiaCacheConfig::default(),
            count,
        )),
        None => Box::new(fframes::cpu::CpuSvgrRasterizer),
    };
    let images = fframes::SvgrImages::new(Some(rasterizer));
    std::thread::scope(|workers| {
        for _ in 1..count {
            workers.spawn(|| work(&images));
        }
        work(&images);
    });
}

/// Opens a window and plays `video` in real time until the window is closed.
///
/// Frames that can not be generated in time are dropped, so heavy videos play at a lower
/// frame rate but stay in sync with the clock and the audio.
pub fn play<'a, 'media: 'a, TVideo: Video + Sync>(
    video: &'a TVideo,
    options: &PlayerOptions<'a, 'media>,
) -> PlayerResult<()> {
    let event_loop = EventLoop::<FrameReady>::with_user_event().build()?;

    #[cfg(feature = "audio")]
    let audio = options
        .audio
        .then(|| {
            crate::audio::AudioOutput::new()
                .inspect_err(|err| eprintln!("fframes player: audio disabled ({err})"))
                .ok()
        })
        .flatten();
    #[cfg(feature = "audio")]
    let sample_rate = audio.as_ref().map_or(44100, |audio| audio.sample_rate);
    #[cfg(not(feature = "audio"))]
    let sample_rate = 44100;

    let scenes = video.define_scenes();
    let FFramesRendererRuntime {
        time_base,
        timeline,
        mut font_source,
    } = FFramesRendererRuntime::new(
        TimeBase {
            fps: TVideo::FPS,
            sample_rate,
        },
        video,
        &scenes,
        options.media,
    )?;

    if options.load_system_fonts {
        font_source.load_system_fonts();
    }

    let mut image_source = HashMap::new();
    if let Some(media) = options.media {
        media.populate_image_source(&mut image_source);
    }

    // The player draws with the Skia renderer, which draws `FastShape`s natively.
    let usvg_options = usvgr::Options {
        image_data: Some(&image_source),
        font_family: options.default_font.to_string(),
        fast_shapes: true,
        ..Default::default()
    };

    let ctx = FFramesContext {
        time_base,
        mode: fframes::FFramesMode::Renderer,
        media_source: options.media,
        duration_in_frames: timeline.duration_in_frames,
        scenes: timeline.scenes.as_ref(),
        font_source: Some(&font_source),
        abort_signal: None,
        current_video_size: VideoSize {
            width: TVideo::WIDTH,
            height: TVideo::HEIGHT,
        },
    };

    let worker_backend = WorkerBackend::new();
    let scheduler = Scheduler::new(
        timeline.duration_in_frames,
        options.prefetch_frames,
        options.looping,
    );
    let proxy = Mutex::new(event_loop.create_proxy());
    let notify_frame_ready = || {
        let _ = proxy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send_event(FrameReady);
    };

    let mut app = App::new(
        AppConfig {
            title: options.title,
            window_size: initial_window_size::<TVideo>(options),
            backend: options.backend,
            vsync: options.vsync,
            fps: TVideo::FPS,
            duration_in_frames: timeline.duration_in_frames,
            background: TVideo::BACKGROUND_COLOR,
            looping: options.looping,
            autoplay: options.autoplay,
            start_frame: options.start_frame,
        },
        &scheduler,
        &worker_backend,
        #[cfg(feature = "audio")]
        audio.as_ref(),
    );

    let result = std::thread::scope(|scope| {
        scope.spawn(|| {
            render_workers(&worker_backend, options.render_threads(), |svgr_images| {
                let db = font_source.as_db_ref();
                svgr_images.enter(&usvg_options, db, || {
                    scheduler.run_worker(
                        video,
                        &ctx,
                        &usvg_options,
                        db,
                        // Decoders hand out their current frame buffer, which is recycled by
                        // the next decode, so they must not be shared between threads.
                        VideoDecodersWorker::new(options.prefetch_frames.max(1) * 2),
                        &notify_frame_ready,
                    );
                });
            });
        });

        #[cfg(feature = "audio")]
        if let (Some(audio), Some(audio_map)) = (audio.as_ref(), timeline.audio_map.as_ref()) {
            scope.spawn(|| audio.run_feeder(&ctx, audio_map, options.audio_mix));
        }

        // The event loop has to run on the main thread (macOS).
        let result = event_loop.run_app(&mut app);

        scheduler.shutdown();
        // Wake the workers even if creating the window failed before `resumed`.
        let _ = worker_backend.set(None);
        #[cfg(feature = "audio")]
        if let Some(audio) = audio.as_ref() {
            audio.shutdown();
        }

        result
    });

    if let Some(err) = app.error.take() {
        return Err(err);
    }

    Ok(result?)
}

/// The `preview` command of `fframes::cli`: plays the video with the media, fonts and audio
/// mix of the render options.
///
/// ```rust,ignore
/// fframes::cli::run_with_preview(cli, &video, options, make_backend, &mut frame_renderer,
///     fframes_native_player::cli_preview)
/// ```
pub fn cli_preview<'a, 'media: 'a, TVideo: Video + Sync>(
    video: &'a TVideo,
    options: &fframes::RenderOptions<'a, 'media>,
    request: &fframes::PreviewRequest,
) -> Result<(), String> {
    let backend = match request.backend.as_str() {
        "auto" => PlayerBackend::Auto,
        "cpu" => PlayerBackend::Cpu,
        #[cfg(feature = "metal")]
        "metal" => PlayerBackend::Metal,
        #[cfg(feature = "vulkan")]
        "vulkan" => PlayerBackend::Vulkan,
        other => {
            let mut available = vec!["auto"];
            #[cfg(feature = "metal")]
            available.push("metal");
            #[cfg(feature = "vulkan")]
            available.push("vulkan");
            available.push("cpu");
            return Err(format!(
                "backend \"{other}\" is not available in this build, use one of: {}",
                available.join(", ")
            ));
        }
    };

    let title = std::env::args()
        .next()
        .and_then(|program| {
            std::path::Path::new(&program)
                .file_stem()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "fframes".to_owned());

    play(
        video,
        &PlayerOptions {
            media: options.media,
            load_system_fonts: options.load_system_fonts,
            default_font: options.default_font,
            title: &title,
            backend,
            autoplay: request.autoplay,
            looping: request.looping,
            start_frame: request.start_frame,
            audio: request.audio,
            audio_mix: options.audio_mix,
            ..Default::default()
        },
    )
    .map_err(|err| err.to_string())
}

fn initial_window_size<TVideo: Video>(options: &PlayerOptions) -> LogicalSize<u32> {
    if let Some((width, height)) = options.window_size {
        return LogicalSize::new(width, height);
    }

    let (width, height) = (TVideo::WIDTH as f64, TVideo::HEIGHT as f64);
    let scale = (1280. / width).min(720. / height).min(1.);
    LogicalSize::new((width * scale) as u32, (height * scale) as u32)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use fframes_skia_renderer::SkiaBackend;

    use super::*;

    fn check_worker_images(backend: Option<Arc<dyn SkiaBackend>>) {
        let shared = backend
            .as_ref()
            .is_some_and(|gpu| gpu.shared_gpu_id().is_some());
        let device = WorkerBackend::new();
        let count = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| render_workers(&device, 3, |images| {
                let ctx = FFramesContext {
                    time_base: TimeBase { fps: 30, sample_rate: 48_000 },
                    current_video_size: VideoSize { width: 16, height: 16 },
                    duration_in_frames: 1,
                    mode: fframes::FFramesMode::Renderer,
                    scenes: None,
                    media_source: None,
                    font_source: None,
                    abort_signal: None,
                };
                let image = images.enter(&usvgr::Options::default(), &usvgr::fontdb::Database::new(), || {
                    ctx.render_svgr(fframes::svgr!(
                        <svg width="16" height="16"><rect width="16" height="16" fill="#ff0000" /></svg>
                    ), 16, 16)
                }).unwrap();
                let pixels = fframes::media::image_pixels(&image.image).unwrap();
                assert_eq!(&pixels.data[..4], &[255, 0, 0, 255]);
                // A GPU image yields a distinct allocation on readback.
                assert_eq!(!Arc::ptr_eq(&image.image, &pixels), shared);
                count.fetch_add(1, Ordering::Relaxed);
            }));
            assert!(device.set(backend).is_ok());
        });
        assert_eq!(count.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn workers_render_nested_images_on_the_selected_backend() {
        check_worker_images(None);
        #[cfg(feature = "metal")]
        if let Ok(device) = fframes_skia_renderer::metal::SkiaMetalCtx::new(16, 16) {
            check_worker_images(Some(Arc::new(device)));
        }
        #[cfg(feature = "vulkan")]
        if let Ok(device) = fframes_skia_renderer::vulkan::SkiaVulkanCtx::new(16, 16) {
            check_worker_images(Some(Arc::new(device)));
        }
    }
}
