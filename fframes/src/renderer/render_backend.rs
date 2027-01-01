use super::{fframes_logger::FFramesLogger, renderer_error::FFramesRendererResult};
use crate::{AudioTimelineSamples, RenderOptions, ResolvedRenderingTimeline, Video, usvgr};
use std::{path::Path, sync::Arc};
use usvgr::fontdb;

#[allow(clippy::too_many_arguments)]
pub trait FFramesRenderBackend {
    /// The backend selected by an explicit `--renderer cpu`. The built-in
    /// renderer keeps its configured worker count and cache capacities.
    #[cfg(feature = "cli")]
    fn cpu_backend(&self) -> super::cpu::CpuRenderingBackend {
        super::cpu::CpuRenderingBackend::default()
    }

    /// Whether this backend draws [`usvgr::Node::FastShape`] natively. When `true`, frames are
    /// converted with [`usvgr::Options::fast_shapes`]: `circle`, `ellipse` and rounded `rect`
    /// stay shapes instead of becoming generic paths.
    ///
    /// The default (`false`) keeps the exact path geometry the CPU backend is tested against.
    fn fast_shapes(&self) -> bool {
        false
    }

    /// Renders single frames (`fframes::Previewer`, the CLI's `frame`, `strip` and `onion`)
    /// the way this backend renders the video, so previews match the output.
    /// `None` uses the built-in CPU renderer.
    fn frame_renderer(&self) -> Option<impl super::FrameRenderer + '_> {
        None::<std::convert::Infallible>
    }

    /// Renders svgr trees inside `Video::render_frame` for
    /// [`crate::FFramesContext::render_svgr`] during the renders and previews of this
    /// backend. The default renders on the CPU with tiny-skia (feature `cpu_renderer`).
    fn svgr_rasterizer(&self) -> Option<Box<dyn crate::SvgrRasterizer + '_>> {
        super::default_svgr_rasterizer()
    }

    fn render_frame<'a, 'media: 'a, TVideo: Video + Sync + Sized + Send>(
        self,
        frame: crate::Frame,
        video: &'a TVideo,
        usvg_options: &usvgr::Options,
        font_db: &usvgr::fontdb::Database,
        ctx: crate::FFramesContext<'a, 'media>,
    ) -> FFramesRendererResult<Vec<u8>>;

    fn render<'a, 'media: 'a, TVideo: Video + Sync + Sized + Send>(
        self,
        output: impl AsRef<Path>,
        video: &'a TVideo,
        logger: Arc<dyn FFramesLogger>,
        usvg_options: &'a usvgr::Options,
        encoder_options: &'a RenderOptions<'a, 'media>,
        font_db: &'a fontdb::Database,
        timeline: &'a ResolvedRenderingTimeline<AudioTimelineSamples>,
        ctx: &'a crate::FFramesContext<'a, 'media>,
    ) -> FFramesRendererResult<()>
    where
        Self: Sized;
}
