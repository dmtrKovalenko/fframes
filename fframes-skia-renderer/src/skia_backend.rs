use std::path::Path;

use crate::backends::SkiaBackend;
use crate::skia_pipeline;
use crate::skia_pipeline::Pipeline;
pub use crate::skia_pipeline::{SkiaPipelineConcurrencyPolicy, SkiaPipelineConfig};
use crate::{SkiaEncoderFrameRenderer, SkiaFrameExport};
use fframes::{AudioTimelineSamples, FrameRenderer, ResolvedRenderingTimeline, Video, usvgr};
use fframes::{
    EncoderFrameRenderer, EncoderInput, FFramesRenderBackend, FFramesRendererResult,
    RenderEncodingResult, VideoEncoderInfo,
};

#[derive(Clone)]
pub struct SkiaFFramesRenderer<'a, T: SkiaBackend + Sync + Send> {
    pub(crate) pipeline_config: SkiaPipelineConfig,
    pub(crate) backend: &'a T,
    pub(crate) frame_export: SkiaFrameExport,
    pub(crate) gpu_video_frames: bool,
    software_encoder_memory_budget: u64,
}

impl<'a, TSkiaBackend: SkiaBackend> SkiaFFramesRenderer<'a, TSkiaBackend> {
    /// Creates a new Skia render with based on the supported skia rendering backend.
    /// Currently only Vulkan and Metal are supported (also CPU for testing purposes).
    ///
    /// Check `new_metal` and `new_vulkan` methods for more details.
    pub fn new(
        pipeline_config: SkiaPipelineConfig,
        skia_backend_context: &'a TSkiaBackend,
    ) -> Self {
        Self {
            pipeline_config,
            backend: skia_backend_context,
            frame_export: SkiaFrameExport::default(),
            gpu_video_frames: false,
            software_encoder_memory_budget: skia_pipeline::SOFTWARE_ENCODERS_MEMORY,
        }
    }

    /// The rasterizer of `FFramesContext::render_svgr` for renders with this backend.
    pub(crate) fn svgr_rasterizer_impl(&self) -> crate::SkiaSvgrRasterizer<'a, TSkiaBackend> {
        crate::SkiaSvgrRasterizer::new(
            self.backend,
            self.pipeline_config.cache,
            self.pipeline_config.gpu_contexts().max(2),
        )
    }

    /// How rendered frames are handed to the video encoder. By default the fastest way the
    /// backend and the encoder support is used, see [`SkiaFrameExport`].
    pub fn frame_export(mut self, frame_export: SkiaFrameExport) -> Self {
        self.frame_export = frame_export;
        self
    }

    /// Set the estimated memory budget in bytes for simultaneous software encoders.
    /// The default is 8 GiB. Even a zero budget allows one encoder.
    ///
    /// For example, `.software_encoder_memory_budget(1 << 30)` allows three encoders
    /// for 1080p x264 medium at 150 bytes per pixel. Codec settings, queued frames
    /// and media can push total memory use above the estimate.
    /// Hardware encoding, segment boundaries and explicit codec options are unchanged.
    #[must_use]
    pub fn software_encoder_memory_budget(mut self, bytes: u64) -> Self {
        self.software_encoder_memory_budget = bytes;
        self
    }

    /// Opt in to drawing decoded NV12 frames directly from GPU memory on a shared
    /// Vulkan device with a hardware encoder. Disabled by default because Skia's
    /// centered chroma sampling can change sharp color edges. Ineligible frames
    /// still use CPU conversion. This option does not disable hardware encoding.
    pub fn gpu_video_frames(mut self, gpu_video_frames: bool) -> Self {
        self.gpu_video_frames = gpu_video_frames;
        self
    }
}

impl<TBackend: SkiaBackend> FFramesRenderBackend for SkiaFFramesRenderer<'_, TBackend> {
    /// Ovals and rounded rects are drawn analytically, see [`crate::render::render_tree`].
    fn fast_shapes(&self) -> bool {
        true
    }

    /// Skia previews on the same GPU context: shaders and filters look like in the video.
    fn frame_renderer(&self) -> Option<impl FrameRenderer + '_> {
        Some(
            crate::SkiaFrameRenderer::new(self.backend)
                .with_cache_config(self.pipeline_config.cache),
        )
    }

    /// Skia renders the trees of `FFramesContext::render_svgr`, see [`crate::SkiaSvgrRasterizer`].
    fn svgr_rasterizer(&self) -> Option<Box<dyn fframes::SvgrRasterizer + '_>> {
        Some(Box::new(self.svgr_rasterizer_impl()))
    }

    fn negotiate_encoder_input(
        &self,
        encoder: &VideoEncoderInfo<'_>,
    ) -> RenderEncodingResult<EncoderInput> {
        crate::frame_export::negotiate(self.backend, self.frame_export, encoder)
    }

    fn encoder_frame_renderer(
        &self,
        input: &EncoderInput,
        width: u32,
        height: u32,
    ) -> FFramesRendererResult<impl EncoderFrameRenderer + '_> {
        Ok(
            SkiaEncoderFrameRenderer::new(self.backend, self.frame_export, input, width, height)?
                .with_cache_config(self.pipeline_config.cache),
        )
    }

    fn render_frame<'a, 'media: 'a, TVideo: Video + Sync + Sized>(
        self,
        frame: fframes::Frame,
        video: &'a TVideo,
        usvg_options: &usvgr::Options,
        font_db: &usvgr::fontdb::Database,
        ctx: fframes::FFramesContext<'a, 'media>,
    ) -> FFramesRendererResult<Vec<u8>> {
        let mut converter_cache =
            usvgr::Cache::new_with_text_cache(self.pipeline_config.cache.text_capacity);
        let svgr_images = fframes::SvgrImages::new(self.svgr_rasterizer());
        let svgr = svgr_images.enter(usvg_options, font_db, || {
            fframes::render_frame_guarded(video, frame, &ctx)
        })?;
        let rtree = svgr.into_svg_tree(usvg_options, &mut converter_cache, font_db)?;

        let frame = crate::SkiaFrameRenderer::new(self.backend)
            .with_cache_config(self.pipeline_config.cache)
            .render_tree(
                &rtree,
                TVideo::BACKGROUND_COLOR,
                ctx.current_video_size.width as u32,
                ctx.current_video_size.height as u32,
            )?;

        Ok(frame.pixels)
    }

    fn render<'a, 'media: 'a, TVideo: Video + Sync + Sized + Send>(
        self,
        output: impl AsRef<Path>,
        video: &'a TVideo,
        logger: std::sync::Arc<dyn fframes::FFramesLogger>,
        usvg_options: &'a usvgr::Options,
        render_options: &'a fframes::RenderOptions<'a, 'media>,
        font_db: &'a usvgr::fontdb::Database,
        timeline: &'a ResolvedRenderingTimeline<AudioTimelineSamples>,
        ctx: &'a fframes::FFramesContext<'a, 'media>,
    ) -> FFramesRendererResult<()>
    where
        Self: Sized,
    {
        let background_color = skia_safe::Color::from_argb(
            TVideo::BACKGROUND_COLOR.a,
            TVideo::BACKGROUND_COLOR.r,
            TVideo::BACKGROUND_COLOR.g,
            TVideo::BACKGROUND_COLOR.b,
        );

        skia_pipeline::render(Pipeline {
            background_color,
            ctx,
            font_db,
            logger,
            output: output.as_ref(),
            pipeline_config: self.pipeline_config,
            frame_export: self.frame_export,
            gpu_video_frames: self.gpu_video_frames,
            software_encoder_memory_budget: self.software_encoder_memory_budget,
            render_options,
            skia: self.backend,
            timeline,
            usvg_options,
            video,
        })?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SkiaCpuCtx;

    #[test]
    fn software_encoder_budget_is_per_renderer() {
        let ctx = SkiaCpuCtx::new(32, 32);
        let renderer = SkiaFFramesRenderer::new(SkiaPipelineConfig::default(), &ctx);
        let smaller = renderer.clone().software_encoder_memory_budget(1 << 30);
        assert_eq!(renderer.software_encoder_memory_budget, 8 << 30);
        assert_eq!(smaller.software_encoder_memory_budget, 1 << 30);
    }

    #[test]
    fn drawing_decoded_frames_from_gpu_memory_requires_opt_in() {
        let ctx = SkiaCpuCtx::new(32, 32);
        let renderer = SkiaFFramesRenderer::new(SkiaPipelineConfig::default(), &ctx);
        assert!(!renderer.gpu_video_frames);
        let renderer = renderer.gpu_video_frames(true);
        assert!(renderer.gpu_video_frames);
        assert!(!renderer.gpu_video_frames(false).gpu_video_frames);
    }
}
