//! Real-time native preview of an fframes [`Video`] in a desktop window, rendered by the
//! Skia backend. The GPU backends draw into the swapchain of the window (a `CAMetalLayer`
//! drawable or a Vulkan swapchain image). Only sending an annotated review reads pixels back.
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
//! With the comment panel closed, press `?` or `F1` to see common shortcuts.
//! Press `Tab` to switch pages and `Esc` to close the sheet.
//!
//! Controls (vim keys or arrows):
//! - `Space` (or click the video): play/pause
//! - `h`/`l` or `←`/`→`: seek one second back/forward
//! - `j`/`k` or `↓`/`↑` (also `,`/`.`): step one frame back/forward, pauses
//! - `g`/`G` or `Home`/`End`: first/last frame, `0`-`9`: jump to 0-90%
//! - the studio under the video: playback controls, the time ruler, scenes, a film strip
//!   and the audio lanes. In windowed mode, `Shift+T` shows the video
//!   alone with a floating dock while paused or on pointer activity; `b` hides the dock.
//! - hover the ruler to inspect a frame, click a scene to jump to its start, or drag to scrub
//! - drag the top edge of the bottom timeline to resize it, double-click to restore automatic sizing
//! - the buttons beside play step by one frame in wide windows. The curved arrows seek one second
//! - `[` / `]`: previous/next scene start, `t`: restore the timeline
//! - With the comment panel closed, `C` pauses and opens a comment at the picture center.
//!   `Shift+C` opens the latest sent comment. Use the left and right arrows to browse
//!   comments in submission order and the up and down arrows to scroll within a comment.
//! - Right-click to comment or right-drag to draw. Shift-drag selects a rectangle.
//!   Left-drag to draw. Cmd/Ctrl+Z undoes text and marks, Cmd/Ctrl+Shift+Z redoes them.
//!   Click away to discard a blank draft. Option+Delete and Ctrl+W delete a word.
//! - Enter sends, Shift+Enter or Option+Enter adds a line, Esc closes and discards an unsent draft.
//!   A terminal displays each review as a note. Piping stdout or passing `--json`
//!   flushes one `fframes.review` JSON line per submission. Copy all above the
//!   timeline or Cmd/Ctrl+Shift+C copies every sent JSON line in submission order.
//!   Drawings and selections include an `image_path` to the annotated PNG in the
//!   temporary review directory by default. Set `FFRAMES_REVIEW_DIR` to a new folder
//!   to keep submitted notes in `review.jsonl` with relative links to the PNGs beside it.
//!   Stdout and Copy all always use absolute paths.
//!   Comments and marks fade within five seconds of their
//!   frame, limited to the scene. Click a card or timeline marker to read the full
//!   comment and seek to its frame. Space resumes playback from a sent comment.
//! - scroll the audio lanes to browse overlapping clips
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
mod motion;
mod options;
mod presenter;
mod review;
mod scheduler;
mod studio;

pub use error::*;
pub use options::*;

use std::collections::HashMap;
use std::sync::Mutex;

use fframes::{FFramesContext, FFramesRendererRuntime, TimeBase, Video, VideoSize, usvgr};
use winit::dpi::LogicalSize;
use winit::event_loop::EventLoop;

use crate::app::{App, AppConfig, FrameReady};
use crate::presenter::WorkerBackend;
use crate::scheduler::{Scheduler, WorkerKind};

/// Give all workers the same static image cache and the device of the window.
/// Offscreen Skia contexts are created lazily when a video nests an SVG.
fn render_workers(
    device: &WorkerBackend,
    count: usize,
    work: impl Fn(&fframes::SvgrImages<'_>, WorkerKind<'_>) + Sync,
) {
    let backend = device.wait().as_deref();
    let rasterizer: Box<dyn fframes::SvgrRasterizer + '_> = match backend {
        Some(gpu) => Box::new(fframes_skia_renderer::SkiaSvgrRasterizer::new(
            gpu,
            fframes_skia_renderer::SkiaCacheConfig::default(),
            count,
        )),
        None => Box::new(fframes::cpu::CpuSvgrRasterizer),
    };
    let images = fframes::SvgrImages::new(Some(rasterizer));
    std::thread::scope(|workers| {
        workers.spawn(|| work(&images, WorkerKind::Thumbnails(backend)));
        for _ in 1..count {
            workers.spawn(|| work(&images, WorkerKind::Playback));
        }
        work(&images, WorkerKind::Playback);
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
    play_with_output(video, options, review::OutputFormat::stdout(false))
}

fn play_with_output<'a, 'media: 'a, TVideo: Video + Sync>(
    video: &'a TVideo,
    options: &PlayerOptions<'a, 'media>,
    review_output: review::OutputFormat,
) -> PlayerResult<()> {
    // Warnings on stderr, unless `fframes::log::init` or the application set the log up.
    fframes::log::ensure_init();
    let event_loop = EventLoop::<FrameReady>::with_user_event().build()?;

    #[cfg(feature = "audio")]
    let mut audio = None;
    let audio_sample_rate = || {
        #[cfg(feature = "audio")]
        if options.audio {
            audio = crate::audio::AudioOutput::new()
                .inspect_err(|err| fframes::log::warn!("audio disabled ({err})"))
                .ok();
            if let Some(output) = &audio {
                return output.sample_rate;
            }
        }
        44100
    };
    let scenes = video.define_scenes();
    let FFramesRendererRuntime {
        time_base,
        timeline,
        mut font_source,
    } = FFramesRendererRuntime::with_audio_sample_rate(
        TimeBase {
            fps: TVideo::FPS,
            sample_rate: 44100,
        },
        video,
        &scenes,
        options.media,
        audio_sample_rate,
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

    let window_size = initial_window_size::<TVideo>(options);
    let aspect = TVideo::WIDTH as f32 / TVideo::HEIGHT.max(1) as f32;
    let tiles = if aspect < 1. {
        window_size.height as f32 / 60.
    } else {
        window_size.width as f32 / (60. * aspect)
    };
    let thumbnail_count = (tiles.ceil() as usize)
        .clamp(1, 32)
        .min(timeline.duration_in_frames);
    let scheduler = Scheduler::new(
        timeline.duration_in_frames,
        options.lookahead(),
        options.looping,
        thumbnail_count,
        options.software_decode,
    );
    let proxy = Mutex::new(event_loop.create_proxy());
    let notify_frame_ready = |event| {
        let _ = proxy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .send_event(event);
    };

    let mut app = App::new(
        AppConfig {
            review_output,
            title: options.title,
            video_size: (TVideo::WIDTH as u32, TVideo::HEIGHT as u32),
            window_size,
            fit_to_screen: options.window_size.is_none(),
            backend: options.backend,
            vsync: options.vsync,
            studio: studio::Studio::new(
                time_base,
                &timeline,
                options.media,
                thumbnail_count,
                aspect,
            ),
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
            render_workers(&worker_backend, options.render_threads(), |images, kind| {
                let db = font_source.as_db_ref();
                images.enter(&usvg_options, db, || {
                    scheduler.run_worker(video, &ctx, &usvg_options, db, kind, &notify_frame_ready);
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

    play_with_output(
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
            software_decode: request.software_decode,
            audio_mix: options.audio_mix,
            ..Default::default()
        },
        review::OutputFormat::stdout(matches!(
            options.logger,
            fframes::FFramesLoggerVariant::Json
        )),
    )
    .map_err(|err| err.to_string())
}

fn initial_window_size<TVideo: Video>(options: &PlayerOptions) -> LogicalSize<u32> {
    if let Some((width, height)) = options.window_size {
        return LogicalSize::new(width, height);
    }

    let (width, height) = (TVideo::WIDTH as f64, TVideo::HEIGHT as f64);
    let max_height = if width < height { 960. } else { 720. };
    let scale = (1280. / width).min(max_height / height).min(1.);
    let sidebar = if width < height {
        studio::PORTRAIT_SIDEBAR_WIDTH
    } else {
        0.
    };
    LogicalSize::new(
        (width * scale + f64::from(sidebar)) as u32,
        (height * scale) as u32,
    )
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
        let thumbnails = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            scope.spawn(|| render_workers(&device, 3, |images, kind| {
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
                match kind {
                    WorkerKind::Playback => &count,
                    WorkerKind::Thumbnails(backend) => {
                        assert_eq!(backend.and_then(SkiaBackend::shared_gpu_id).is_some(), shared);
                        &thumbnails
                    }
                }.fetch_add(1, Ordering::Relaxed);
            }));
            assert!(device.set(backend).is_ok());
        });
        assert_eq!(count.load(Ordering::Relaxed), 3);
        assert_eq!(thumbnails.load(Ordering::Relaxed), 1);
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
