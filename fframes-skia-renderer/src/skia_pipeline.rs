use crate::frame_export::Rendered;
use crate::{SkiaBackend, SkiaCacheConfig, SkiaEncoderFrameRenderer, SkiaFrameExport};
use fframes::get_thread_count;
use fframes::{
    AudioTimelineSamples, FFramesContext, FrameClaim, FrameScheduler, RenderOptions,
    ResolvedRenderingTimeline, SegmentWriter, TextCache, Video, VideoDecodersWorker, usvgr,
};
use fframes::{FFramesLogger, FFramesRendererError, FFramesRendererResult, concatenator};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
#[cfg(feature = "debug")]
use std::time::Instant;

#[derive(Debug, Clone, Copy)]
pub enum SkiaPipelineConcurrencyPolicy {
    /// Renders on as many GPU contexts as a third of the available threads. Every
    /// context records and submits its frames in parallel, which keeps the GPU busy while
    /// other contexts wait for their frames.
    MaxPerformance,
    /// Render on the given number of GPU contexts.
    /// Make sure to always measure the performance on the final hardware to find the best value.
    Concurrency(usize),
    /// Render on a single GPU context.
    OnePipeline,
}

/// Pipeline configuration
#[derive(Debug, Clone, Copy)]
pub struct SkiaPipelineConfig {
    /// How many frames can wait between the pipeline stages.
    pub buffer_queue_size: usize,
    /// The number of threads that build frame trees and encode the rendered frames.
    pub encoder_threads: usize,
    pub concurrency_policy: SkiaPipelineConcurrencyPolicy,
    /// Per-worker SVG text and Skia geometry cache limits.
    pub cache: SkiaCacheConfig,
}

impl Default for SkiaPipelineConfig {
    fn default() -> Self {
        Self {
            buffer_queue_size: 10,
            encoder_threads: get_thread_count(),
            concurrency_policy: SkiaPipelineConcurrencyPolicy::OnePipeline,
            cache: SkiaCacheConfig::default(),
        }
    }
}

impl SkiaPipelineConfig {
    pub(crate) fn gpu_contexts(&self) -> usize {
        match self.concurrency_policy {
            SkiaPipelineConcurrencyPolicy::MaxPerformance => get_thread_count() / 3,
            SkiaPipelineConcurrencyPolicy::Concurrency(contexts) => contexts,
            SkiaPipelineConcurrencyPolicy::OnePipeline => 1,
        }
        .max(1)
    }
}

/// Memory budget for the software encoders running at once.
const SOFTWARE_ENCODERS_MEMORY: usize = 8 << 30;

/// x264 ultrafast has no rate-control lookahead. Budgeting for medium's
/// buffered frames leaves cores idle at 4K. Only lower the estimate for
/// known settings since custom codec options can turn buffering back on.
fn software_encoder_bytes_per_pixel(name: &str, params: Option<&[(&str, &str)]>) -> usize {
    // With no codec options fframes opens libx264 with the ultrafast preset.
    let ultrafast = name == "libx264"
        && params.is_none_or(|params| {
            params.contains(&("preset", "ultrafast"))
                && params.iter().all(|&(key, value)| {
                    matches!(key, "crf" | "profile" | "tune")
                        || (key, value) == ("preset", "ultrafast")
                })
        });
    if ultrafast {
        56 // ~443 MiB per 4K encoder, including headroom for queued frames
    } else {
        150 // x264 medium holds ~290 MiB at 1080p
    }
}

pub(crate) struct Pipeline<'p, 'a, 'media, TVideo: Video + Sync + Send, TBackend: SkiaBackend> {
    pub(crate) ctx: &'a FFramesContext<'a, 'media>,
    pub(crate) render_options: &'a RenderOptions<'a, 'media>,
    pub(crate) font_db: &'a usvgr::fontdb::Database,
    pub(crate) logger: Arc<dyn FFramesLogger>,
    pub(crate) output: &'p Path,
    pub(crate) pipeline_config: SkiaPipelineConfig,
    pub(crate) frame_export: SkiaFrameExport,
    pub(crate) gpu_video_frames: bool,
    pub(crate) skia: &'p TBackend,
    pub(crate) timeline: &'a ResolvedRenderingTimeline<'a, AudioTimelineSamples>,
    pub(crate) usvg_options: &'a usvgr::Options<'a>,
    pub(crate) video: &'a TVideo,
    pub(crate) background_color: skia_safe::Color,
}

struct RenderedFrame {
    claim: FrameClaim,
    rendered: Rendered,
    tree: usvgr::Tree,
}

/// Recycled RGBA buffers for frames that are converted on the CPU, a 1080p frame is 8MB and
/// allocating it every frame is not free.
#[derive(Default)]
struct BufferPool(Mutex<Vec<Vec<u8>>>);

impl BufferPool {
    fn take(&self, size: usize) -> Vec<u8> {
        self.0
            .lock()
            .unwrap()
            .pop()
            .filter(|buffer| buffer.len() == size)
            .unwrap_or_else(|| vec![0; size])
    }

    fn give_back(&self, buffers: impl IntoIterator<Item = Vec<u8>>) {
        self.0.lock().unwrap().extend(buffers);
    }
}

/// Renders a video through three pools of threads connected by bounded queues:
///
/// ```text
/// generators (Video::render_frame + usvgr tree) ──► GPU contexts (draw + export)
///                                                        │
///       segment files ◄── SegmentWriter ◄── encoders ◄───┘
/// ```
///
/// What leaves a GPU context depends on the negotiated encoder input:
/// hardware frames the encoder reads on the GPU, YUV planes converted on the GPU, or RGBA
/// the encoder threads convert.
///
/// The [`FrameScheduler`] gives every generator a contiguous range of frames that is
/// encoded as a separate segment, the segments are concatenated with the audio at the end.
pub(crate) fn render<'p, 'a, 'media: 'a, TVideo: Video + Sync + Send, TBackend: SkiaBackend>(
    Pipeline {
        ctx,
        render_options,
        font_db,
        logger,
        output,
        pipeline_config,
        frame_export,
        gpu_video_frames,
        skia,
        timeline,
        usvg_options,
        video,
        background_color,
    }: Pipeline<'p, 'a, 'media, TVideo, TBackend>,
) -> FFramesRendererResult<()> {
    let workers = pipeline_config.encoder_threads.max(1);
    let gpu_contexts = pipeline_config.gpu_contexts();
    let queue_size = pipeline_config.buffer_queue_size.max(1);

    let extension = output
        .extension()
        .ok_or(FFramesRendererError::InvalidOutput)?
        .to_string_lossy()
        .into_owned();
    let tmp_path = std::env::temp_dir().join(format!("fframes-skia-{}", uuid::Uuid::new_v4()));
    let directory = render_options.tmp_files_directory.unwrap_or(&tmp_path);
    // A private directory must start empty. Only supplied directories may be reused.
    if render_options.tmp_files_directory.is_none() || !directory.exists() {
        std::fs::create_dir(directory)?;
    }

    let writer = SegmentWriter::new(
        directory,
        &extension,
        (
            ctx.current_video_size.width as i32,
            ctx.current_video_size.height as i32,
            ctx.time_base.fps as i32,
        ),
        render_options,
        &logger,
    );
    let (encoder_input, bytes_per_pixel) = writer
        .encoder_info()
        .and_then(|encoder| {
            crate::frame_export::negotiate(skia, frame_export, &encoder).map(|input| {
                let bytes =
                    software_encoder_bytes_per_pixel(encoder.name(), encoder.options.codec_params);
                (input, bytes)
            })
        })
        .map_err(|err| FFramesRendererError::RenderChunkError(0, err))?;
    let hardware_encoder = writer.is_hardware_encoder();

    // Generators own the segments, so their count also caps how many segments encode at
    // once. Half of the threads keeps the GPU fed and is enough for hardware encoders: they
    // encode on the device, and every one is a session of which the device allows only so
    // many (`SegmentWriter::ensure_encoder` makes the segments above that number wait). A
    // software encoder runs each segment on one thread and uses almost all the CPU of a
    // render, so we start more segments than threads: while some encoders wait for a frame,
    // the rest keep the cores busy. With 1.5x the threads, the 1080p60 x264 fframes-intro
    // renders twice as fast as with half. Account for buffered frames before
    // increasing the count above half of the threads.
    let generators = (workers / 2).max(1);
    let generators = if hardware_encoder {
        generators
    } else {
        let frame_bytes = ctx
            .current_video_size
            .width
            .saturating_mul(ctx.current_video_size.height)
            .saturating_mul(bytes_per_pixel);
        (workers + workers / 2)
            .min(SOFTWARE_ENCODERS_MEMORY / frame_bytes.max(1))
            .max(generators)
    };
    // The scheduler and segments work in output frames; `frame_offset` maps them back to
    // video frames when only a range is rendered.
    let frame_range = render_options.output_frame_range(ctx.duration_in_frames);
    let frame_offset = frame_range.start;
    // Each VideoToolbox session holds a pool of full-size IOSurfaces. Keep
    // a few runs in flight while all generators build trees in parallel.
    let max_runs = if encoder_input.pixel_format
        == fframes::ffmpeg_sys_fframes::AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX
    {
        4
    } else {
        generators
    };
    let scheduler = FrameScheduler::with_max_runs(
        frame_range.len(),
        generators,
        render_options
            .video_encoder_options
            .min_segment_frames(ctx.time_base.fps),
        max_runs,
    );
    // Each generator has its own decoders. Stealing a single frame can require
    // decoding a whole source GOP again. The GPU contexts still draw in parallel.
    let scheduler = if ctx
        .media_source
        .is_some_and(fframes::MediaProvider::has_video_sources)
    {
        scheduler.keep_segments_together()
    } else {
        scheduler
    };
    let gpu_video_frames = gpu_video_frames && skia.shares_device_with_decoders(&encoder_input);
    let writer = writer
        .with_encoder_input(encoder_input)
        .with_scheduler(&scheduler);
    writer.check_video_sources(&scheduler, output)?;

    #[cfg(feature = "debug")]
    let metrics = crate::metrics::PipelineMetrics::new(
        scheduler.workers(),
        gpu_contexts,
        scheduler.workers(),
    );

    let failed = AtomicBool::new(false);
    let buffers = BufferPool::default();
    // The generators share the images of `FFramesContext::render_svgr`.
    let svgr_images = fframes::SvgrImages::new(Some(Box::new(crate::SkiaSvgrRasterizer::new(
        skia,
        pipeline_config.cache,
        gpu_contexts.max(2),
    ))));
    let (tree_sender, tree_receiver) = mpsc::sync_channel::<(FrameClaim, usvgr::Tree)>(queue_size);
    let (frame_sender, frame_receiver) = mpsc::sync_channel::<RenderedFrame>(queue_size);
    // Every stage owns its end of the queues, so a stage that stops (all of its threads
    // failed or are done) closes them and the stages before and after it stop too instead
    // of waiting on a queue nobody serves.
    let tree_receiver = Arc::new(Mutex::new(tree_receiver));
    let frame_receiver = Arc::new(Mutex::new(frame_receiver));

    let results = thread::scope(|scope| {
        let mark_failed = |result: FFramesRendererResult<()>| {
            if result.is_err() {
                failed.store(true, Ordering::Relaxed);
            }
            result
        };

        let mut handles = Vec::new();
        for worker in 0..scheduler.workers() {
            let tree_sender = tree_sender.clone();
            let (scheduler, failed, svgr_images) = (&scheduler, &failed, &svgr_images);
            let writer = &writer;
            #[cfg(feature = "debug")]
            let metrics = metrics.generator_metrics.clone();
            handles.push(scope.spawn(move || {
                mark_failed(svgr_images.enter(usvg_options, font_db, || {
                    generate_frames(
                        worker,
                        video,
                        scheduler,
                        writer,
                        frame_offset,
                        usvg_options,
                        font_db,
                        tree_sender,
                        // A decoder can fill the tree queue while each GPU context
                        // draws a frame and the generator prepares the next one.
                        gpu_video_frames.then_some(queue_size + gpu_contexts + 1),
                        pipeline_config.cache.text_capacity,
                        ctx,
                        failed,
                        #[cfg(feature = "debug")]
                        metrics,
                    )
                }))
            }));
        }
        drop(tree_sender);

        for _ in 0..gpu_contexts {
            let frame_sender = frame_sender.clone();
            let tree_receiver = Arc::clone(&tree_receiver);
            let (buffers, failed, logger, writer) = (&buffers, &failed, &logger, &writer);
            #[cfg(feature = "debug")]
            let metrics = metrics.renderer_metrics.clone();
            handles.push(scope.spawn(move || {
                mark_failed(render_frames(
                    skia,
                    frame_export,
                    writer.encoder_input(),
                    logger,
                    &tree_receiver,
                    frame_sender,
                    buffers,
                    ctx,
                    failed,
                    background_color,
                    pipeline_config,
                    #[cfg(feature = "debug")]
                    metrics,
                ))
            }));
        }
        drop(frame_sender);
        drop(tree_receiver);

        for _ in 0..scheduler.workers() {
            let frame_receiver = Arc::clone(&frame_receiver);
            let (buffers, failed, writer) = (&buffers, &failed, &writer);
            #[cfg(feature = "debug")]
            let metrics = metrics.encoder_metrics.clone();
            handles.push(scope.spawn(move || {
                mark_failed(encode_frames(
                    &frame_receiver,
                    writer,
                    buffers,
                    failed,
                    #[cfg(feature = "debug")]
                    metrics,
                ))
            }));
        }

        drop(frame_receiver);

        handles
            .into_iter()
            .map(|handle| {
                handle.join().map_err(|e| {
                    FFramesRendererError::Internal(format!("Rendering thread panicked: {e:?}"))
                })?
            })
            .collect::<Vec<_>>()
    });

    if gpu_video_frames {
        fframes::media::release_unused_gpu_frames();
    }

    // report the error that stopped the pipeline rather than the ones it caused
    if let Some(err) = results.into_iter().filter_map(Result::err).min_by_key(
        |err| matches!(err, FFramesRendererError::Custom(message) if message.contains("closed")),
    ) {
        return Err(err);
    }

    #[cfg(feature = "debug")]
    metrics.print_stats();

    // Retry only the short segments, one at a time after the parallel
    // sessions have closed. No frames have to be retained for a possible
    // retry. If the encoder drops another frame, finish() reports the error.
    let incomplete = writer.incomplete_segments();
    if !incomplete.is_empty() {
        use fframes::EncoderFrameRenderer;
        let mut renderer = SkiaEncoderFrameRenderer::new(
            skia,
            frame_export,
            writer.encoder_input(),
            ctx.current_video_size.width as u32,
            ctx.current_video_size.height as u32,
        )?
        .with_cache_config(pipeline_config.cache);
        let mut generator = FrameGenerator::new(pipeline_config.cache.text_capacity, None);
        for range in incomplete {
            for frame in range.clone() {
                let claim = FrameClaim {
                    segment: range.start,
                    frame,
                    last_in_segment: frame + 1 == range.end,
                };
                writer
                    .ensure_encoder(claim, &failed)
                    .map_err(|err| FFramesRendererError::from_chunk(range.start, err))?;
                let tree = svgr_images.enter(usvg_options, font_db, || {
                    generator.tree(video, ctx, frame + frame_offset, usvg_options, font_db)
                })?;
                let rendered = renderer.render_tree(&tree, TVideo::BACKGROUND_COLOR)?;
                writer
                    .submit_frame(claim, rendered)
                    .map_err(|err| FFramesRendererError::from_chunk(range.start, err))?;
            }
        }
    }

    let files = writer
        .finish()
        .map_err(|err| FFramesRendererError::RenderChunkError(0, err))?;

    unsafe {
        concatenator::concat_rendered_segments(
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

struct FrameGenerator {
    text: Option<TextCache>,
    cache: usvgr::Cache,
    decoders: VideoDecodersWorker,
}

impl FrameGenerator {
    fn new(text_capacity: usize, gpu_frame_limit: Option<usize>) -> Self {
        // Trees in flight own their pixels. Only shared GPU video frames
        // need a larger decode pool.
        let mut decoders = VideoDecodersWorker::default();
        if let Some(limit) = gpu_frame_limit {
            decoders = decoders.with_gpu_frames(limit);
        }
        Self {
            text: TextCache::new(10),
            cache: usvgr::Cache::new_with_text_cache(text_capacity),
            decoders,
        }
    }

    fn tree<'a, 'media: 'a, TVideo: Video>(
        &mut self,
        video: &'a TVideo,
        ctx: &'a FFramesContext<'a, 'media>,
        index: usize,
        options: &'a usvgr::Options<'a>,
        fonts: &'a usvgr::fontdb::Database,
    ) -> FFramesRendererResult<usvgr::Tree> {
        if ctx
            .abort_signal
            .is_some_and(fframes::AbortSignal::is_aborted)
        {
            return Err(FFramesRendererError::Aborted);
        }
        let frame = fframes::Frame::__internal_make_for_renderer(
            index,
            index,
            ctx.time_base.fps,
            self.text.clone(),
            self.decoders.clone(),
        );
        Ok(
            fframes::render_frame_guarded(video, frame, ctx)?.into_svg_tree(
                options,
                &mut self.cache,
                fonts,
            )?,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn generate_frames<'a, 'media: 'a, TVideo: Video + Sync + Send>(
    worker: usize,
    video: &'a TVideo,
    scheduler: &FrameScheduler,
    writer: &SegmentWriter,
    frame_offset: usize,
    usvg_options: &'a usvgr::Options<'a>,
    font_db: &'a usvgr::fontdb::Database,
    tree_sender: SyncSender<(FrameClaim, usvgr::Tree)>,
    gpu_frame_limit: Option<usize>,
    text_cache_capacity: usize,
    ctx: &'a FFramesContext<'a, 'media>,
    failed: &AtomicBool,
    #[cfg(feature = "debug")] metrics: Arc<crate::metrics::ThreadMetrics>,
) -> FFramesRendererResult<()> {
    let mut generator = FrameGenerator::new(text_cache_capacity, gpu_frame_limit);

    while let Some(claim) = scheduler.claim(worker) {
        // blocks while the device has no session for the encoder of the segment
        writer
            .ensure_encoder(claim, failed)
            .map_err(|err| FFramesRendererError::RenderChunkError(claim.segment, err))?;

        #[cfg(feature = "debug")]
        let start = Instant::now();

        if failed.load(Ordering::Relaxed) {
            return Ok(());
        }
        let tree = generator.tree(
            video,
            ctx,
            claim.frame + frame_offset,
            usvg_options,
            font_db,
        )?;

        #[cfg(feature = "debug")]
        {
            metrics
                .total_time
                .fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
            metrics.items_processed.fetch_add(1, Ordering::Relaxed);
        }

        tree_sender.send((claim, tree)).map_err(|_| {
            FFramesRendererError::Custom("Frame generator channel closed".to_string())
        })?;
    }

    Ok(())
}

fn receive<T>(receiver: &Mutex<Receiver<T>>) -> Option<T> {
    receiver.lock().unwrap().recv().ok()
}

#[allow(clippy::too_many_arguments)]
fn render_frames<TBackend: SkiaBackend>(
    backend: &TBackend,
    frame_export: SkiaFrameExport,
    encoder_input: &fframes::EncoderInput,
    logger: &Arc<dyn FFramesLogger>,
    tree_receiver: &Mutex<Receiver<(FrameClaim, usvgr::Tree)>>,
    frame_sender: SyncSender<RenderedFrame>,
    buffers: &BufferPool,
    ctx: &FFramesContext,
    failed: &AtomicBool,
    background_color: skia_safe::Color,
    config: SkiaPipelineConfig,
    #[cfg(feature = "debug")] metrics: Arc<crate::metrics::ThreadMetrics>,
) -> FFramesRendererResult<()> {
    // Keeps the surfaces, the GPU context and the render cache (static paths and images are
    // converted only once) across frames.
    let mut renderer = SkiaEncoderFrameRenderer::new(
        backend,
        frame_export,
        encoder_input,
        ctx.current_video_size.width as u32,
        ctx.current_video_size.height as u32,
    )?
    .with_cache_config(config.cache);
    // Parallel contexts already overlap GPU work. With a single context,
    // record the next frame while the encoder waits for the previous one.
    let asynchronous = config.gpu_contexts() == 1;

    while let Some((claim, tree)) = {
        #[cfg(feature = "debug")]
        let wait_start = Instant::now();
        let request = receive(tree_receiver);
        #[cfg(feature = "debug")]
        metrics
            .channel_wait_time
            .fetch_add(wait_start.elapsed().as_micros() as u64, Ordering::Relaxed);
        request
    } {
        if failed.load(Ordering::Relaxed) {
            return Ok(());
        }
        if ctx
            .abort_signal
            .is_some_and(fframes::AbortSignal::is_aborted)
        {
            return Err(FFramesRendererError::Aborted);
        }

        #[cfg(feature = "debug")]
        let start = Instant::now();

        let rendered = renderer.render(&tree, background_color, asynchronous, |size| {
            buffers.take(size)
        })?;

        logger.log_frame(claim.frame, 0);

        #[cfg(feature = "debug")]
        {
            metrics
                .total_time
                .fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
            metrics.items_processed.fetch_add(1, Ordering::Relaxed);
        }

        frame_sender
            .send(RenderedFrame {
                claim,
                rendered,
                tree,
            })
            .map_err(|_| FFramesRendererError::Custom("Renderer channel closed".to_string()))?;
    }

    Ok(())
}

fn encode_frames(
    frame_receiver: &Mutex<Receiver<RenderedFrame>>,
    writer: &SegmentWriter,
    buffers: &BufferPool,
    failed: &AtomicBool,
    #[cfg(feature = "debug")] metrics: Arc<crate::metrics::ThreadMetrics>,
) -> FFramesRendererResult<()> {
    while let Some(job) = {
        #[cfg(feature = "debug")]
        let wait_start = Instant::now();
        let request = receive(frame_receiver);
        #[cfg(feature = "debug")]
        metrics
            .channel_wait_time
            .fetch_add(wait_start.elapsed().as_micros() as u64, Ordering::Relaxed);
        request
    } {
        if failed.load(Ordering::Relaxed) {
            return Ok(());
        }

        #[cfg(feature = "debug")]
        let start = Instant::now();

        // Video-frame pixels must outlive the GPU flush in `render`. Reclaim the
        // tree here afterwards: large trees contain many allocations, and dropping
        // them on the GPU worker delays recording its next frame.
        let claim = job.claim;
        match job.rendered {
            Rendered::Frame(frame) => {
                let frame = frame.wait()?;
                drop(job.tree);
                writer.submit_frame(claim, frame)
            }
            Rendered::Rgba(pixels) => {
                drop(job.tree);
                writer
                    .submit_owned(claim, pixels)
                    .map(|released| buffers.give_back(released))
            }
        }
        .map_err(|err| FFramesRendererError::RenderChunkError(claim.segment, err))?;

        #[cfg(feature = "debug")]
        {
            metrics
                .total_time
                .fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
            metrics.items_processed.fetch_add(1, Ordering::Relaxed);
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::software_encoder_bytes_per_pixel;

    #[test]
    fn a_later_segment_cannot_replace_an_unused_source() {
        use std::fs;

        use crate::{SkiaCpuCtx, SkiaFFramesRenderer, SkiaPipelineConfig};
        use fframes::{
            AudioMap, Duration, DynamicMediaProvider, EncoderOptions, FFramesContext, Frame,
            RenderOptions, Svgr, Video, media::VideoMedia,
        };

        struct NeverDrawn;
        impl Video for NeverDrawn {
            const FPS: usize = 10;
            const WIDTH: usize = 32;
            const HEIGHT: usize = 32;

            fn duration(&self) -> Duration<'_> {
                Duration::Frames(30)
            }

            fn audio(&self) -> AudioMap<'_> {
                AudioMap::none()
            }

            fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
                panic!("all segment paths must be checked before drawing")
            }
        }

        let dir =
            std::env::temp_dir().join(format!("fframes-skia-source-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        // Segment numbers start at zero even though we start at frame 5.
        let first = dir.join("0000000000.mp4");
        let second = dir.join("0000000010.mp4");
        let output = dir.join("result.mp4");
        fs::write(&first, b"previous segment").unwrap();
        fs::write(&second, b"source video").unwrap();
        fs::write(&output, b"previous export").unwrap();
        let media = DynamicMediaProvider::default().with_video(
            "clip",
            VideoMedia {
                path: second.clone(),
                metadata: None,
            },
        );
        let ctx = SkiaCpuCtx::new(NeverDrawn::WIDTH, NeverDrawn::HEIGHT);
        let message = fframes::render(
            &output,
            &NeverDrawn,
            SkiaFFramesRenderer::new(SkiaPipelineConfig::default(), &ctx),
            &RenderOptions {
                frame_range: Some(5..25),
                media: Some(&media),
                logger: fframes::fframes_logger::FFramesLoggerVariant::Silent,
                tmp_files_directory: Some(&dir),
                video_encoder_options: EncoderOptions {
                    preferred_encoder: Some("mpeg4"),
                    segment_frames: Some(10),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(message.contains("source video 'clip'"), "{message}");
        assert!(message.contains("0000000010.mp4"), "{message}");
        assert_eq!(fs::read(first).unwrap(), b"previous segment");
        assert_eq!(fs::read(second).unwrap(), b"source video");
        assert_eq!(fs::read(output).unwrap(), b"previous export");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_known_ultrafast_settings_get_a_smaller_memory_estimate() {
        let preset = ("preset", "ultrafast");
        assert_eq!(software_encoder_bytes_per_pixel("libx264", None), 56);
        assert_eq!(
            software_encoder_bytes_per_pixel("libx264", Some(&[preset, ("crf", "18")])),
            56
        );
        assert_eq!(
            software_encoder_bytes_per_pixel("libx265", Some(&[preset])),
            150
        );
        for params in [
            &[][..],
            &[("crf", "18")],
            &[preset, ("preset", "medium")],
            &[preset, ("x264-params", "rc-lookahead=60")],
        ] {
            assert_eq!(
                software_encoder_bytes_per_pixel("libx264", Some(params)),
                150
            );
        }
    }
}
