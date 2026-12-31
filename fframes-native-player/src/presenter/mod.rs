//! Draws the frames into the window. The GPU backends render into the images the window
//! shows (a `CAMetalLayer` drawable or a Vulkan swapchain image) and the CPU backend into
//! the pixel buffer of the window. Only an annotated review needs a GPU readback.

mod cpu;
#[cfg(feature = "metal")]
mod metal;
#[cfg(feature = "vulkan")]
mod vulkan;

use std::io;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use fframes::usvgr;
use fframes_skia_renderer::SkiaBackend;
use fframes_skia_renderer::render::RenderCache;
use fframes_skia_renderer::skia_safe::{Canvas, Color, ImageInfo, Rect, Surface, gpu, surfaces};
use fframes_skia_renderer::{QueueLock, lock_queue};
use winit::window::Window;

use crate::controls::{Control, Controls, ControlsLayout, ControlsState, mix};
use crate::error::PlayerResult;
use crate::options::PlayerBackend;
use crate::studio::{Studio, StudioLayout, StudioScroll, TimelineTracks};

/// Published once the window has selected a GPU or the CPU fallback.
pub(crate) type WorkerBackend = OnceLock<Option<Arc<dyn SkiaBackend>>>;

/// The images of the window that Skia draws into.
trait WindowTarget {
    fn is_gpu(&self) -> bool;

    /// Offscreen reviews use the same device as playback, including GPU-only layers.
    fn review_context(&mut self) -> (Option<&mut gpu::DirectContext>, Option<&QueueLock>) {
        (None, None)
    }

    /// Workers share the device and queue, never the window's Skia context.
    fn backend(&self) -> Option<Arc<dyn SkiaBackend>> {
        None
    }

    /// The window has a new size in physical pixels, neither is zero.
    fn resize(&mut self, width: u32, height: u32) -> PlayerResult<()>;

    /// Draws the next image of the window with `draw` and shows it. The GPU backends
    /// return before the GPU is done: Skia copies video frame pixels into its staging
    /// memory during the flush, so the tree can be dropped once this returns.
    fn present(&mut self, draw: &mut dyn FnMut(&Canvas)) -> PlayerResult<()>;
}

// Fields drop in declaration order: the cached Skia objects before the target that owns
// the context and the device.
pub(crate) struct Presenter {
    pub studio_layout: Option<StudioLayout>,
    render_cache: RenderCache,
    target: Box<dyn WindowTarget>,
    window: Rc<Window>,
    background: Color,
    controls: Controls,
    layout: ControlsLayout,
    /// The longest time label, sizes the time slots of the control bar.
    duration_label: String,
    tracks: TimelineTracks,
    video_aspect: f32,
    /// User preference in points, preserved across DPI changes and smaller windows.
    timeline_height: Option<f32>,
}

impl Presenter {
    pub(crate) fn new(
        window: Rc<Window>,
        config: &crate::app::AppConfig<'_>,
    ) -> PlayerResult<Self> {
        let target = create_target(&window, config.backend, config.vsync)?;
        let duration_label = crate::controls::format_time(config.duration_in_frames, config.fps);
        let background = config.background;
        let model = &config.studio;
        let controls = Controls::new();
        let size = window.inner_size();
        let layout = ControlsLayout::new(
            &controls,
            &duration_label,
            size.width as f32,
            size.height as f32,
            window.scale_factor() as f32,
        );

        let mut presenter = Self {
            render_cache: match target.backend() {
                Some(backend) => RenderCache::new().for_backend(backend.as_ref()),
                None => RenderCache::new(),
            },
            target,
            window,
            background: Color::from_argb(background.a, background.r, background.g, background.b),
            controls,
            layout,
            duration_label,
            studio_layout: None,
            tracks: model.tracks(),
            video_aspect: model.video_aspect,
            timeline_height: None,
        };

        presenter.resize()?;
        Ok(presenter)
    }

    pub(crate) fn is_gpu(&self) -> bool {
        self.target.is_gpu()
    }

    pub(crate) fn backend(&self) -> Option<Arc<dyn SkiaBackend>> {
        self.target.backend()
    }

    /// Where the control bar is for the current window size, in physical pixels.
    pub(crate) fn controls_layout(&self) -> &ControlsLayout {
        &self.layout
    }

    /// Resizes the window images to the current window size.
    pub(crate) fn resize(&mut self) -> PlayerResult<()> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            // Minimized, keep the old images around until the window is visible again.
            return Ok(());
        }

        self.target.resize(size.width, size.height)?;
        let logical = size.to_logical::<f32>(self.window.scale_factor());
        self.studio_layout = StudioLayout::new(
            logical.width,
            logical.height,
            self.tracks,
            self.video_aspect,
            self.timeline_height,
        );
        self.layout = ControlsLayout::new(
            &self.controls,
            &self.duration_label,
            size.width as f32,
            size.height as f32,
            self.window.scale_factor() as f32,
        );

        Ok(())
    }

    /// Moving the divider changes the layout, never the swapchain or video source.
    pub(crate) fn set_timeline_height(&mut self, height: Option<f32>) {
        let Some(old) = &self.studio_layout else {
            return;
        };
        if old.portrait {
            return;
        }
        let Some(layout) = StudioLayout::new(
            old.stage.width(),
            old.stage.bottom + old.panel_height(),
            self.tracks,
            self.video_aspect,
            height,
        ) else {
            return;
        };
        self.timeline_height = height.map(|_| layout.panel_height());
        if old.stage != layout.stage {
            self.studio_layout = Some(layout);
        }
    }

    /// Render the paused tree at video resolution, without any window chrome.
    pub(crate) fn review_frame(
        &mut self,
        tree: &usvgr::Tree,
        size: (u32, u32),
    ) -> io::Result<Surface> {
        let (gpu, queue) = self.target.review_context();
        let info = ImageInfo::new_n32_premul((size.0 as i32, size.1 as i32), None);
        let mut raster = surfaces::raster(&info, None, None)
            .ok_or_else(|| io::Error::other("cannot allocate review image"))?;
        let picture = Rect::from_wh(size.0 as f32, size.1 as f32);
        let mut offscreen = match gpu {
            Some(context) => Some(
                gpu::surfaces::render_target(
                    context,
                    gpu::Budgeted::No,
                    &info,
                    None,
                    gpu::SurfaceOrigin::TopLeft,
                    None,
                    false,
                    None,
                )
                .ok_or_else(|| io::Error::other("cannot allocate GPU review surface"))?,
            ),
            None => None,
        };
        let canvas = offscreen.as_mut().unwrap_or(&mut raster).canvas();
        canvas.clear(Color::BLACK);
        draw_video(
            canvas,
            tree,
            picture,
            self.background,
            &mut self.render_cache,
        );
        if let Some(mut surface) = offscreen {
            let pixels = raster
                .peek_pixels()
                .ok_or_else(|| io::Error::other("missing review buffer"))?;
            let _queue = lock_queue(queue);
            if !surface.read_pixels_to_pixmap(&pixels, (0, 0)) {
                return Err(io::Error::other("cannot read review frame from GPU"));
            }
        }
        Ok(raster)
    }

    /// Draws the current frame and the chrome around it before presenting the window.
    /// `controls.motion.studio` places the view between focus (0) and studio (1): the
    /// video grows or shrinks into place while the panel slides off its edge.
    pub(crate) fn present(
        &mut self,
        frame: Option<&usvgr::Tree>,
        displayed_frame: usize,
        controls: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
        review: &mut crate::review::Review,
    ) -> PlayerResult<()> {
        let pixel_scale = self.window.scale_factor() as f32;
        let Self {
            render_cache,
            target,
            background,
            controls: bar,
            layout,
            studio_layout,
            ..
        } = self;

        target.present(&mut |canvas| {
            let studio = controls.motion.studio;
            let view = studio_layout.as_ref();
            canvas.clear(mix(Color::BLACK, STUDIO_MATTE, studio));
            let size = canvas.base_layer_size();
            let window = Rect::from_iwh(size.width, size.height);
            let picture = video_rect(
                frame.map(usvgr::Tree::size),
                window,
                view,
                studio,
                pixel_scale,
            );
            let logical = |r: Rect| {
                Rect::from_ltrb(
                    r.left / pixel_scale,
                    r.top / pixel_scale,
                    r.right / pixel_scale,
                    r.bottom / pixel_scale,
                )
            };
            let bounds = logical(window);
            review.picture = picture.map_or(Rect::default(), logical);
            if let (Some(tree), Some(picture)) = (frame, picture) {
                draw_video(canvas, tree, picture, *background, render_cache);
            }
            if !review.is_open() && review.frames().next().is_some() {
                canvas.save();
                canvas.scale((pixel_scale, pixel_scale));
                let dock_top = if studio < 1. {
                    layout.bar.top / pixel_scale
                } else {
                    bounds.bottom
                };
                review.draw_playback(canvas, bar, displayed_frame, dock_top, controls.motion.now);
                canvas.restore();
            }
            if !review.is_open()
                && let Some((progress, playing)) = controls.motion.flash
            {
                let center = picture.unwrap_or(window).center();
                bar.flash(canvas, center, pixel_scale, progress, playing);
            }

            let mut copy_button = None;
            if let Some(ui) = studio_layout.as_mut() {
                canvas.save();
                canvas.scale((pixel_scale, pixel_scale));
                if studio > 0. {
                    let (dx, dy) = ui.closed_offset();
                    let offset = (dx * (1. - studio), dy * (1. - studio));
                    copy_button = ui.copy_button(review).map(|rect| rect.with_offset(offset));
                    canvas.save();
                    canvas.translate(offset);
                    ui.draw(canvas, bar, controls, model, scroll, review);
                    canvas.restore();
                }
                ui.draw_restore(
                    canvas,
                    bar,
                    controls.motion.hover(Control::Focus),
                    controls.motion.dock * (1. - studio),
                );
                canvas.restore();
            }
            if !review.is_open() {
                bar.draw(canvas, layout, controls);
            }
            if review.is_open()
                || review.animating(controls.motion.now)
                || review.feedback_until().is_some()
            {
                canvas.save();
                canvas.scale((pixel_scale, pixel_scale));
                review.draw(canvas, bar, bounds, displayed_frame, controls.motion.now);
                review.draw_copy_feedback(canvas, bar, bounds, copy_button);
                canvas.restore();
            }
            if let Some(page) = controls.shortcuts {
                canvas.save();
                canvas.scale((pixel_scale, pixel_scale));
                page.draw(canvas, bar, bounds);
                canvas.restore();
            }
        })
    }
}

const STUDIO_MATTE: Color = Color::from_rgb(14, 14, 14);

/// Where the video sits, in physical pixels: letterboxed into the window in the focus
/// view, into the stage of the studio, and in between while the view changes.
fn video_rect(
    video: Option<fframes::usvgr::Size>,
    window: Rect,
    view: Option<&StudioLayout>,
    studio: f32,
    pixel_scale: f32,
) -> Option<Rect> {
    let video = video?;
    let fit = |viewport: Rect, top: bool| {
        let scale = (viewport.width() / video.width()).min(viewport.height() / video.height());
        let width = video.width() * scale;
        let height = video.height() * scale;
        let x = viewport.center_x() - width / 2.;
        let y = if top {
            viewport.top
        } else {
            viewport.center_y() - height / 2.
        };
        Rect::from_xywh(x, y, width, height)
    };
    let focus = fit(window, false);
    let Some(ui) = view else {
        return Some(focus);
    };
    let stage = ui.stage;
    let staged = fit(
        Rect::from_ltrb(
            stage.left * pixel_scale,
            stage.top * pixel_scale,
            stage.right * pixel_scale,
            stage.bottom * pixel_scale,
        ),
        ui.portrait,
    );
    let lerp = |a: f32, b: f32| a + (b - a) * studio;
    Some(Rect::from_ltrb(
        lerp(focus.left, staged.left),
        lerp(focus.top, staged.top),
        lerp(focus.right, staged.right),
        lerp(focus.bottom, staged.bottom),
    ))
}

fn draw_video(
    canvas: &Canvas,
    tree: &usvgr::Tree,
    picture: Rect,
    background: Color,
    cache: &mut RenderCache,
) {
    let video = tree.size();
    let scale = picture.width() / video.width();
    canvas.save();
    canvas.translate((picture.left, picture.top));
    canvas.scale((scale, scale));
    canvas.clip_rect(
        Rect::from_wh(video.width(), video.height()),
        None,
        Some(true),
    );
    canvas.draw_color(background, None);
    fframes_skia_renderer::render::render_tree(tree, canvas, cache);
    canvas.restore();
}

fn create_target(
    window: &Rc<Window>,
    backend: PlayerBackend,
    vsync: bool,
) -> PlayerResult<Box<dyn WindowTarget>> {
    match backend {
        PlayerBackend::Auto => {
            #[cfg(feature = "metal")]
            match metal::MetalTarget::new(window, vsync) {
                Ok(target) => return Ok(Box::new(target)),
                Err(err) => fframes::log::warn!("metal is not available ({err})"),
            }

            #[cfg(feature = "vulkan")]
            match create_target(window, PlayerBackend::Vulkan, vsync) {
                Ok(target) => return Ok(target),
                Err(err) => fframes::log::warn!("vulkan is not available ({err})"),
            }

            fframes::log::warn!("falling back to the Skia CPU renderer");
            create_target(window, PlayerBackend::Cpu, vsync)
        }
        #[cfg(feature = "metal")]
        PlayerBackend::Metal => Ok(Box::new(metal::MetalTarget::new(window, vsync)?)),
        #[cfg(feature = "vulkan")]
        PlayerBackend::Vulkan => Ok(Box::new(vulkan::VulkanTarget::new(window.clone(), vsync)?)),
        PlayerBackend::Cpu => Ok(Box::new(cpu::CpuTarget::new(window.clone())?)),
    }
}
