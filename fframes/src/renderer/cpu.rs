use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use svgr::{PixmapPool, SvgrCache, tiny_skia::Color};
use usvgr::fontdb;
use uuid::Uuid;

use super::{
    EncoderFrameRenderer, EncoderInput, FrameRenderer, FrameScheduler, RgbaFrameConverter,
    SegmentWriter, VideoEncoderInfo, VideoFrame, concatenator,
    fframes_logger::FFramesLogger,
    get_thread_count,
    render_backend::FFramesRenderBackend,
    renderer_error::{FFramesRendererError, FFramesRendererResult, RenderEncodingError},
};
use crate::{
    AbortSignal, AudioTimelineSamples, Frame, RenderOptions, ResolvedRenderingTimeline, Svgr,
    SvgrImages, TextCache, Video, VideoDecodersWorker, usvgr,
};

/// Built-in CPU renderer. Each worker draws SVG with tiny-skia and converts
/// the result to the encoder's pixel format.
#[derive(Debug, Clone, Copy)]
pub struct CpuRenderingBackend {
    /// Number of rendered SVG layers per worker in the LRU cache. Defaults to 20.
    ///
    /// When nonzero, each worker keeps its last SVG and can reuse the
    /// converted pixels during a run of identical pictures. The video's
    /// `render_frame` callback still runs for every frame.
    pub cache_capacity: usize,
    /// Maximum number of rendering workers. Defaults to `FFRAMES_NUM_THREADS`
    /// when set, or `rayon::current_num_threads()`.
    pub concurrency: usize,
    /// Number of text layout results to cache per worker. Defaults to 10.
    pub text_cache_capacity: usize,
}

impl Default for CpuRenderingBackend {
    fn default() -> Self {
        Self {
            cache_capacity: 20,
            text_cache_capacity: 10,
            concurrency: get_thread_count(),
        }
    }
}

// x265 starts a pool of row workers per segment, independently of FFmpeg's
// frame threads. With many encoders this can start thousands of threads.
// Four workers preserve the automatic pool's coding decisions on long GOP
// sequences in our benchmarks. Smaller pools changed the encoded pictures.
// Leave explicit thread and x265 settings alone.
fn parallel_x265<'a>(
    codec: &str,
    segments: usize,
    params: Option<&[(&'a str, &'a str)]>,
) -> Option<Vec<(&'a str, &'a str)>> {
    if segments < 8 || codec != "libx265" {
        return None;
    }
    let params = params.or_else(|| super::stream::default_codec_options(codec))?;
    if params.iter().any(|(key, _)| *key == "threads") {
        return None;
    }
    let mut params = params.to_vec();
    match params.iter_mut().find(|(key, _)| *key == "x265-params") {
        Some((_, value)) if *value == "log-level=none" => *value = "log-level=none:pools=4",
        Some(_) => return None,
        None => params.push(("x265-params", "pools=4")),
    }
    Some(params)
}

// Only called after a successful export into a fresh, automatically named
// directory. Never recurse or remove a file outside the writer's list.
fn remove_segments(directory: &Path, files: &[PathBuf]) -> std::io::Result<()> {
    for file in files {
        std::fs::remove_file(file)?;
    }
    std::fs::remove_dir(directory)
}

/// The media and fonts are fixed for a render. Compare each worker's most
/// recent SVG before converting it again. In particular, video frames may
/// reuse an image ID with different pixels: compare the immutable allocations,
/// without scanning the bytes or relying on the ID or a subtree hash.
#[cfg(feature = "compile-time-svgtree")]
fn same_picture(a: &Svgr<'_>, b: &Svgr<'_>) -> bool {
    use usvgr::svgtree::{NestedNodeData, SvgAttributeValue};

    fn same_nodes(a: &[Option<NestedNodeData<'_>>], b: &[Option<NestedNodeData<'_>>]) -> bool {
        a.len() == b.len()
            && a.iter().zip(b).all(|(a, b)| match (a, b) {
                (None, None) => true,
                (Some(a), Some(b)) => {
                    a.static_hash == b.static_hash
                        && a.kind == b.kind
                        && a.attrs.len() == b.attrs.len()
                        && a.attrs.iter().zip(&b.attrs).all(|(a, b)| {
                            a.name == b.name
                                && match (&a.value, &b.value) {
                                    (
                                        SvgAttributeValue::ImageData(a),
                                        SvgAttributeValue::ImageData(b),
                                    ) => Arc::ptr_eq(a, b),
                                    (a, b) => a == b,
                                }
                        })
                        && same_nodes(&a.children, &b.children)
                }
                _ => false,
            })
    }

    same_nodes(&a.svg_tree.nodes, &b.svg_tree.nodes)
}

#[cfg(not(feature = "compile-time-svgtree"))]
fn same_picture(a: &Svgr<'_>, b: &Svgr<'_>) -> bool {
    a.value == b.value
}

#[derive(Default)]
struct PictureCache<'a> {
    previous: Option<Svgr<'a>>,
    pixels: Option<VideoFrame>,
}

impl<'a> PictureCache<'a> {
    fn render(
        &mut self,
        svg: Svgr<'a>,
        draw: impl FnOnce(&Svgr<'a>) -> FFramesRendererResult<VideoFrame>,
    ) -> FFramesRendererResult<VideoFrame> {
        let unchanged = self
            .previous
            .as_ref()
            .is_some_and(|last| same_picture(last, &svg));
        if unchanged && let Some(frame) = self.pixels.as_ref().and_then(VideoFrame::share_pixels) {
            return Ok(frame);
        }

        // Give the old buffer back to the pool before drawing. A translucent
        // layer can round differently the first time svgr puts it in its
        // cache. Save the second rendering, when those layers are warm.
        // This also avoids cloning an AVFrame for every changing picture.
        self.pixels = None;
        let frame = draw(&svg)?;
        if unchanged {
            self.pixels = frame.share_pixels();
        }
        self.previous = Some(svg);
        Ok(frame)
    }
}

/// The CPU rasterizer as an [`EncoderFrameRenderer`]: tiny-skia draws premultiplied RGBA
/// that is converted into the encoder's pixel format with [`RgbaFrameConverter`].
pub struct CpuEncoderFrameRenderer {
    pixmap: svgr::tiny_skia::Pixmap,
    cache: SvgrCache,
    pixmap_pool: PixmapPool,
    context: svgr::Context,
    converter: RgbaFrameConverter,
}

// Large animated layers churn through a 64 MiB pool at 4K. Allow four
// frame-sized buffers up to 96 MiB (three UHD buffers), allocated on demand.
fn idle_pixmap_budget(frame_bytes: usize) -> usize {
    const MIB: usize = 1024 * 1024;
    frame_bytes.saturating_mul(4).clamp(64 * MIB, 96 * MIB)
}

impl CpuEncoderFrameRenderer {
    /// `cache_capacity` is the number of static subtrees kept rasterized between frames.
    pub fn new(
        cache_capacity: usize,
        input: &EncoderInput,
        width: u32,
        height: u32,
    ) -> Result<Self, RenderEncodingError> {
        let pixmap = svgr::tiny_skia::Pixmap::new(width, height)
            .ok_or_else(|| RenderEncodingError::CantAllocate("pixmap".to_owned()))?;

        Ok(Self {
            context: svgr::Context::new_from_pixmap_unsafe(&pixmap),
            pixmap_pool: PixmapPool::with_max_idle_bytes(idle_pixmap_budget(pixmap.data().len())),
            pixmap,
            cache: SvgrCache::new(cache_capacity),
            converter: RgbaFrameConverter::for_input(input, width as i32, height as i32)?,
        })
    }
}

impl EncoderFrameRenderer for CpuEncoderFrameRenderer {
    fn render_tree(
        &mut self,
        tree: &usvgr::Tree,
        background: crate::Color,
    ) -> FFramesRendererResult<VideoFrame> {
        let (width, height) = (self.pixmap.width(), self.pixmap.height());
        let fit = super::fit_transform(tree, width, height);
        if !overwrites_canvas(tree, fit, width, height) {
            self.pixmap.fill(Color::from_rgba8(
                background.r,
                background.g,
                background.b,
                background.a,
            ));
        }

        svgr::render(
            tree,
            fit,
            &mut self.pixmap.as_mut(),
            &mut self.cache,
            &self.pixmap_pool,
            &self.context,
        );

        self.converter
            .convert(self.pixmap.data())
            .map_err(|err| FFramesRendererError::from_chunk(0, err))
    }
}

/// A full-screen solid background already overwrites the previous frame.
/// Check the path itself, since even a path with full-screen bounds may
/// have holes. Ignore groups, paint servers and transformed geometry.
pub(super) fn overwrites_canvas(
    tree: &usvgr::Tree,
    fit: usvgr::Transform,
    width: u32,
    height: u32,
) -> bool {
    use usvgr::tiny_skia_path::{PathVerb, Point};

    let Some(usvgr::Node::Path(path)) = tree.root().children().first() else {
        return false;
    };
    let (w, h) = (width as f32, height as f32);
    width.max(height) < 8192
        && path.visibility() == usvgr::Visibility::Visible
        && path.fill().is_some_and(|fill| {
            fill.opacity() == usvgr::Opacity::ONE && matches!(fill.paint(), usvgr::Paint::Color(_))
        })
        && path.data().verbs()
            == [
                PathVerb::Move,
                PathVerb::Line,
                PathVerb::Line,
                PathVerb::Line,
                PathVerb::Close,
            ]
        && path.data().points()
            == [
                Point::from_xy(0.0, 0.0),
                Point::from_xy(w, 0.0),
                Point::from_xy(w, h),
                Point::from_xy(0.0, h),
            ]
        && fit
            .pre_concat(tree.view_box().to_transform(tree.size()))
            .is_identity()
}

/// Renders the trees of `FFramesContext::render_svgr` with tiny-skia, the rasterizer of the
/// CPU backend. The default [`FFramesRenderBackend::svgr_rasterizer`].
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuSvgrRasterizer;

impl crate::SvgrRasterizer for CpuSvgrRasterizer {
    fn rasterize(
        &self,
        tree: &usvgr::Tree,
        width: u32,
        height: u32,
    ) -> Option<crate::media::ImageData<'static>> {
        let mut pixmap = svgr::tiny_skia::Pixmap::new(width, height)?;
        let context = svgr::Context::new_from_pixmap_unsafe(&pixmap);
        svgr::render(
            tree,
            super::fit_transform(tree, width, height),
            &mut pixmap.as_mut(),
            &mut SvgrCache::new(0),
            &PixmapPool::new(),
            &context,
        );
        Some(crate::rendered_image(width, height, pixmap.take()))
    }
}

impl FFramesRenderBackend for CpuRenderingBackend {
    #[cfg(feature = "cli")]
    fn cpu_backend(&self) -> Self {
        *self
    }

    fn frame_renderer(&self) -> Option<impl FrameRenderer + '_> {
        Some(super::CpuFrameRenderer::new(self.cache_capacity))
    }

    fn encoder_frame_renderer(
        &self,
        input: &EncoderInput,
        width: u32,
        height: u32,
    ) -> FFramesRendererResult<impl EncoderFrameRenderer + '_> {
        CpuEncoderFrameRenderer::new(self.cache_capacity, input, width, height)
            .map_err(|err| FFramesRendererError::from_chunk(0, err))
    }

    fn render<'a, 'media: 'a, TVideo: Video + Sync + Sized>(
        self,
        output: impl AsRef<Path>,
        video: &'a TVideo,
        logger: Arc<dyn FFramesLogger>,
        usvg_options: &'a usvgr::Options,
        render_options: &RenderOptions<'a, 'media>,
        font_db: &'a fontdb::Database,
        timeline: &'a ResolvedRenderingTimeline<AudioTimelineSamples>,
        ctx: &'a crate::FFramesContext<'a, 'media>,
    ) -> FFramesRendererResult<()> {
        let output = output.as_ref();
        let extension = output
            .extension()
            .ok_or(FFramesRendererError::InvalidOutput)?;

        let session = Uuid::new_v4();
        let tmp_path = std::env::temp_dir().join(format!("fframes-{session}"));
        let directory = render_options.tmp_files_directory.unwrap_or(&tmp_path);
        if render_options.tmp_files_directory.is_none() {
            // Fail on an existing path, even in the unlikely event of a
            // collision. Only our own private directory may be cleaned up.
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                std::fs::DirBuilder::new().mode(0o700).create(directory)?;
            }
            #[cfg(not(unix))]
            std::fs::create_dir(directory)?;
        } else if !directory.exists() {
            std::fs::create_dir(directory)?;
        }

        // The scheduler and segments work in output frames; `frame_offset` maps them back to
        // video frames when only a range is rendered.
        let frame_range = render_options.output_frame_range(ctx.duration_in_frames);
        let frame_offset = frame_range.start;

        let video_size = &ctx.current_video_size;
        let scheduler = FrameScheduler::new(
            frame_range.len(),
            self.concurrency.min(frame_range.len()),
            render_options
                .video_encoder_options
                .min_segment_frames(ctx.time_base.fps),
        );
        let size = (
            video_size.width as i32,
            video_size.height as i32,
            ctx.time_base.fps as i32,
        );
        let encoder =
            VideoEncoderInfo::for_output(output, size, &render_options.video_encoder_options)
                .map_err(|err| FFramesRendererError::RenderChunkError(0, err))?;
        let encoder_input = self
            .negotiate_encoder_input(&encoder)
            .map_err(|err| FFramesRendererError::RenderChunkError(0, err))?;
        let params = parallel_x265(
            encoder.name(),
            scheduler.initial_runs(),
            encoder.options.codec_params,
        );
        let mut segment_options = render_options.clone();
        if let Some(params) = &params {
            segment_options.video_encoder_options.codec_params = Some(params);
        }
        let writer = SegmentWriter::new(
            directory,
            extension.to_string_lossy().as_ref(),
            size,
            &segment_options,
            &logger,
        )
        .with_encoder_input(encoder_input);
        let failed = AtomicBool::new(false);
        let svgr_images = SvgrImages::new(self.svgr_rasterizer());
        // When there are more workers than segments, let helpers share a segment's
        // decoders. Otherwise each worker can decode its own run sequentially.
        let shared_decoders = if scheduler.initial_runs() < scheduler.workers()
            && ctx
                .media_source
                .is_some_and(crate::MediaProvider::has_video_sources)
        {
            (0..scheduler.initial_runs())
                .map(|_| Mutex::new(VideoDecodersWorker::default()))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };

        let render_worker = |worker: usize| -> FFramesRendererResult<()> {
            let slot = if shared_decoders.is_empty() {
                worker
            } else {
                worker % shared_decoders.len()
            };
            let worker_local_decoders = VideoDecodersWorker::default();
            let break_lines_cache = TextCache::new(self.text_cache_capacity);
            let mut converter_cache = usvgr::Cache::new_with_text_cache(self.text_cache_capacity);
            let mut renderer = self.encoder_frame_renderer(
                writer.encoder_input(),
                video_size.width as u32,
                video_size.height as u32,
            )?;

            let mut pictures = PictureCache::default();
            let mut rendered_frames = 0;
            loop {
                // Claim under the same lock as generation so a helper cannot advance
                // the decoder before the preceding frame has captured its pixels.
                let shared = shared_decoders.get(slot).map(|d| d.lock().unwrap());
                let Some(claim) = scheduler.claim(slot) else {
                    break;
                };
                // blocks while the device has no session for the encoder of the segment
                writer
                    .ensure_encoder(claim, &failed)
                    .map_err(|err| FFramesRendererError::RenderChunkError(worker, err))?;
                if failed.load(Ordering::Relaxed) {
                    return Ok(());
                }
                if ctx.abort_signal.is_some_and(AbortSignal::is_aborted) {
                    return Err(FFramesRendererError::Aborted);
                }

                let video_frame = claim.frame + frame_offset;
                let svg = super::render_frame_guarded(
                    video,
                    Frame::__internal_make_for_renderer(
                        video_frame,
                        video_frame,
                        ctx.time_base.fps,
                        break_lines_cache.clone(),
                        shared.as_deref().unwrap_or(&worker_local_decoders).clone(),
                    ),
                    ctx,
                )?;

                // The SVG owns its images. Drawing and encoding can run in parallel.
                drop(shared);
                let mut draw = |svg: &Svgr<'_>| {
                    let tree = svg.to_svg_tree(usvg_options, &mut converter_cache, font_db)?;
                    renderer.render_tree(&tree, TVideo::BACKGROUND_COLOR)
                };
                let frame = if self.cache_capacity != 0 {
                    pictures.render(svg, draw)?
                } else {
                    draw(&svg)?
                };

                writer
                    .submit_frame(claim, frame)
                    .map_err(|err| FFramesRendererError::RenderChunkError(worker, err))?;
                logger.log_frame(rendered_frames, worker);
                rendered_frames += 1;
            }

            Ok(())
        };

        let audio = std::thread::scope(|scope| {
            let workers: Vec<_> = (0..scheduler.workers())
                .map(|worker| {
                    let (render_worker, failed, svgr_images) =
                        (&render_worker, &failed, &svgr_images);
                    scope.spawn(move || {
                        let result =
                            svgr_images.enter(usvg_options, font_db, || render_worker(worker));
                        if result.is_err() {
                            failed.store(true, Ordering::Relaxed);
                        }
                        result
                    })
                })
                .collect();

            // Use the calling thread while it would otherwise wait for the
            // drawing workers. Respect single-worker renders and keep the
            // video error if an audio prefetch was interrupted by one.
            let audio = timeline
                .audio_map
                .as_ref()
                .filter(|_| scheduler.workers() > 1)
                .map(|map| {
                    concatenator::PreparedAudio::prepare(
                        output,
                        map,
                        render_options,
                        ctx,
                        logger.as_ref(),
                        &failed,
                        concatenator::PreparedAudio::PACKET_BUDGET,
                    )
                })
                .transpose();
            for worker in workers {
                worker.join().map_err(|_| {
                    FFramesRendererError::Internal("Rendering thread panicked".to_owned())
                })??;
            }
            audio.map_err(|err| match err {
                RenderEncodingError::Aborted => FFramesRendererError::Aborted,
                err => FFramesRendererError::ConcatChunkError(err),
            })
        })?;

        let files = writer
            .finish()
            .map_err(|err| FFramesRendererError::RenderChunkError(0, err))?;

        if let Some(audio) = audio {
            audio.finish(&files, output, ctx.time_base.fps as i32, logger.as_ref())
        } else {
            unsafe {
                concatenator::concat_video_files_with_audio(
                    &files,
                    output,
                    timeline.audio_map.as_ref(),
                    render_options,
                    ctx,
                    &logger,
                )
            }
        }
        .map_err(FFramesRendererError::ConcatChunkError)?;

        let mut retained = render_options.tmp_files_directory;
        if retained.is_none()
            && let Err(err) = remove_segments(directory, &files)
        {
            logger.warn(&format!(
                "could not clean up segments in {}: {err}",
                directory.display()
            ));
            retained = Some(directory);
        }
        logger.success(output, retained);
        Ok(())
    }

    fn render_frame<'a, 'media: 'a, TVideo: Video + Sync + Sized>(
        self,
        frame: crate::Frame,
        video: &'a TVideo,
        usvg_options: &usvgr::Options,
        font_db: &usvgr::fontdb::Database,
        ctx: crate::FFramesContext<'a, 'media>,
    ) -> FFramesRendererResult<Vec<u8>> {
        let mut converter_cache = usvgr::Cache::default();
        let svgr_images = SvgrImages::new(self.svgr_rasterizer());
        let svgr = svgr_images.enter(usvg_options, font_db, || {
            super::render_frame_guarded(video, frame, &ctx)
        })?;
        let rtree = svgr.into_svg_tree(usvg_options, &mut converter_cache, font_db)?;

        let frame = super::CpuFrameRenderer::new(0).render_tree(
            &rtree,
            TVideo::BACKGROUND_COLOR,
            ctx.current_video_size.width as u32,
            ctx.current_video_size.height as u32,
        )?;

        Ok(frame.pixels)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::ffmpeg_sys_fframes::AVPixelFormat;

    #[test]
    fn idle_pool_grows_only_for_large_frames_and_stays_bounded() {
        const MIB: usize = 1024 * 1024;
        assert_eq!(idle_pixmap_budget(1920 * 1080 * 4), 64 * MIB);
        assert_eq!(idle_pixmap_budget(20 * MIB), 80 * MIB);
        assert_eq!(idle_pixmap_budget(3840 * 2160 * 4), 96 * MIB);
        assert_eq!(idle_pixmap_budget(usize::MAX), 96 * MIB);
    }

    #[test]
    fn parallel_x265_respects_the_preset_and_explicit_thread_settings() {
        assert!(parallel_x265("libx264", 8, None).is_none());
        assert!(parallel_x265("libx265", 7, None).is_none());
        let defaults = parallel_x265("libx265", 8, None).unwrap();
        assert!(defaults.contains(&("x265-params", "log-level=none:pools=4")));
        assert!(defaults.contains(&("crf", "23")));
        assert_eq!(
            parallel_x265("libx265", 8, Some(&[("preset", "slow")])).unwrap(),
            [("preset", "slow"), ("x265-params", "pools=4")]
        );
        for explicit in [("x265-params", "pools=none"), ("threads", "0")] {
            assert!(parallel_x265("libx265", 8, Some(&[explicit])).is_none());
        }
    }

    #[test]
    fn cleanup_only_removes_known_segments() {
        let dir = std::env::temp_dir().join(format!("fframes-cleanup-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let segment = dir.join("0000000000.mp4");
        let other = dir.join("other");
        std::fs::write(&segment, b"temporary").unwrap();
        std::fs::write(&other, b"keep").unwrap();
        assert!(remove_segments(&dir, std::slice::from_ref(&segment)).is_err());
        assert!(!segment.exists());
        assert_eq!(std::fs::read(&other).unwrap(), b"keep");
        std::fs::remove_file(other).unwrap();
        remove_segments(&dir, &[]).unwrap();
        assert!(!dir.exists());
    }

    #[cfg(feature = "cli")]
    #[test]
    fn explicit_cpu_selection_keeps_worker_and_cache_settings() {
        let backend = CpuRenderingBackend {
            cache_capacity: 0,
            concurrency: 3,
            text_cache_capacity: 7,
        };
        let selected = backend.cpu_backend();
        assert_eq!(selected.cache_capacity, 0);
        assert_eq!(selected.concurrency, 3);
        assert_eq!(selected.text_cache_capacity, 7);
    }

    #[test]
    fn only_a_solid_canvas_sized_background_can_replace_the_clear() {
        let covers = |markup| {
            let svg = format!(
                r#"<svg width="64" height="48" xmlns="http://www.w3.org/2000/svg">{markup}</svg>"#
            );
            let tree = usvgr::Tree::from_str(
                &svg,
                &usvgr::Options::default(),
                &usvgr::fontdb::Database::new(),
            )
            .unwrap();
            overwrites_canvas(&tree, usvgr::Transform::identity(), 64, 48)
        };
        assert!(covers(r#"<rect width="64" height="48" fill="blue"/>"#));
        assert!(!covers(
            r#"<rect width="64" height="48" fill-opacity="0.5"/>"#
        ));
        assert!(!covers(r#"<rect width="64" height="48" rx="4"/>"#));
        assert!(!covers(r#"<rect width="64" height="48" x="0.1"/>"#));
        assert!(!covers(
            r#"<rect width="64" height="48" visibility="hidden"/>"#
        ));
        assert!(!covers(r#"<path d="M0 0H64V48H0Z M1 1V47H63V1Z"/>"#));
    }

    #[test]
    fn a_hold_reuses_the_warmed_picture_even_when_the_scene_changes() {
        let mut cache = PictureCache::default();
        let mut converter =
            RgbaFrameConverter::new(AVPixelFormat::AV_PIX_FMT_YUV420P, 64, 2).unwrap();
        for x in [0, 1] {
            let mut draws = 0;
            for expected in [16, 235, 235, 235] {
                let svg = crate::svgr!(<svg width="64" height="2"><rect x={x} /></svg>);
                let frame = cache
                    .render(svg, |_| {
                        draws += 1;
                        let value = if draws == 1 { 0 } else { 255 };
                        Ok(converter.convert(&[value; 64 * 2 * 4]).unwrap())
                    })
                    .unwrap();
                assert_eq!(frame.copy_plane(0, 64, 2), [expected; 64 * 2]);
            }
            assert_eq!(draws, 2);
        }
    }

    #[test]
    fn held_frames_share_pixels_but_not_timestamps() {
        let mut converter =
            RgbaFrameConverter::new(AVPixelFormat::AV_PIX_FMT_YUV420P, 64, 2).unwrap();
        let white = converter.convert(&[255; 64 * 2 * 4]).unwrap();
        let held = white.share_pixels().unwrap();
        assert_ne!(held.as_ptr(), white.as_ptr());
        assert_eq!(held.plane(0), white.plane(0));
        unsafe {
            (*white.as_ptr()).pts = 1;
            (*held.as_ptr()).pts = 2;
            assert_eq!((*white.as_ptr()).pts, 1);
        }
        drop(white);
        let black = converter.convert(&[0; 64 * 2 * 4]).unwrap();
        assert_eq!(held.copy_plane(0, 64, 2), [235; 64 * 2]);
        assert_eq!(black.copy_plane(0, 64, 2), [16; 64 * 2]);
    }

    #[cfg(feature = "compile-time-svgtree")]
    #[test]
    fn a_new_image_with_the_same_id_invalidates_a_hold() {
        let image = |red| {
            Arc::new(usvgr::PreloadedImageData::new(
                "frame".into(),
                1,
                1,
                &[red, 0, 0, 255],
            ))
        };
        let picture = |pixels: Arc<usvgr::PreloadedImageData>, x: i32| crate::svgr!(<svg width="20" height="20"><g><image x={x} href={pixels} /></g></svg>);
        let a = image(25);
        let first = picture(a.clone(), 3);
        assert!(same_picture(&first, &picture(a.clone(), 3)));
        assert!(!same_picture(&first, &picture(a, 4)));
        assert!(!same_picture(&first, &picture(image(255), 3)));
    }
}
