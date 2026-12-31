use super::{
    EncoderFrameRenderer, EncoderInput, FrameRenderer, FrameScheduler, RgbaFrameConverter,
    SegmentWriter, VideoEncoderInfo, VideoFrame, get_thread_count,
    render_backend::FFramesRenderBackend,
    renderer_error::RenderEncodingError,
};
use crate::{
    AbortSignal, AudioTimelineSamples, Frame, RenderOptions, ResolvedRenderingTimeline, SvgrImages,
    TextCache, Video, VideoDecodersWorker, usvgr,
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use svgr::{PixmapPool, SvgrCache, tiny_skia::Color};
use usvgr::fontdb;
use uuid::Uuid;

use super::{
    concatenator,
    fframes_logger::FFramesLogger,
    renderer_error::{FFramesRendererError, FFramesRendererResult},
};

/// Default rendering backend for fframes that uses pure rust SVG rendering engine and extremely
/// portable. It does not use GPU acceleration at all but still very competitive because of
/// layer caching and SIMD optimizations.
#[derive(Debug, Clone, Copy)]
pub struct CpuRenderingBackend {
    /// The number of **individual svg elements or groups** to cache. Pure CPU rendering is very slow
    /// for mostly any filter, shadows, or gradients so it is important to cache unchanged elements.
    /// At the same time do not set this to the unreasonably large values as it will consume a lot
    /// of memory and will decrease cache efficiently.
    ///
    /// The optimal size = general number of static (not animating) elements in your video.
    ///
    /// @default `20`
    pub cache_capacity: usize,
    /// The number of threads to use for rendering. By default it will use the number of logical cores on your machine.
    /// There is no reason to set this to a value greater than the number of logical cores because each thread will render its own video which after will be concatenated.
    ///
    /// @default `rayon::current_num_threads()`
    pub concurrency: usize,
    /// The number of `frame.text_break_lines` results to be cached.
    /// Text rendering and wrapping is very expensive especially on CPU as it involves a lot of text shaping and layout along with font resolution.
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

/// The CPU rasterizer as an [`EncoderFrameRenderer`]: tiny-skia draws premultiplied RGBA
/// that is converted into the encoder's pixel format with [`RgbaFrameConverter`].
pub struct CpuEncoderFrameRenderer {
    pixmap: svgr::tiny_skia::Pixmap,
    cache: SvgrCache,
    pixmap_pool: PixmapPool,
    context: svgr::Context,
    converter: RgbaFrameConverter,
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
            pixmap,
            cache: SvgrCache::new(cache_capacity),
            pixmap_pool: PixmapPool::new(),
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
        self.pixmap.fill(Color::from_rgba8(
            background.r,
            background.g,
            background.b,
            background.a,
        ));

        svgr::render(
            tree,
            super::fit_transform(tree, self.pixmap.width(), self.pixmap.height()),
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
        if !directory.exists() {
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
                let rtree = svg.into_svg_tree(usvg_options, &mut converter_cache, font_db)?;

                let frame = renderer.render_tree(&rtree, TVideo::BACKGROUND_COLOR)?;

                writer
                    .submit_frame(claim, frame)
                    .map_err(|err| FFramesRendererError::RenderChunkError(worker, err))?;
                logger.log_frame(rendered_frames, worker);
                rendered_frames += 1;
            }

            Ok(())
        };

        std::thread::scope(|scope| {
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

            workers
                .into_iter()
                .map(|worker| {
                    worker.join().map_err(|_| {
                        FFramesRendererError::Internal("Rendering thread panicked".to_owned())
                    })?
                })
                .collect::<FFramesRendererResult<Vec<_>>>()
        })?;

        let files = writer
            .finish()
            .map_err(|err| FFramesRendererError::RenderChunkError(0, err))?;

        unsafe {
            concatenator::concat_video_files_with_audio(
                files.as_slice(),
                output,
                timeline.audio_map.as_ref(),
                render_options,
                ctx,
                &logger,
            )
            .map_err(FFramesRendererError::ConcatChunkError)?;
        }

        logger.success(output, Some(directory));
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
}
