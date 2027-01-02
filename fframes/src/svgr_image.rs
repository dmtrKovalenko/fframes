//! Svgr trees rendered into images while a frame renders, see
//! [`FFramesContext::render_svgr`](crate::FFramesContext::render_svgr).
//!
//! A rendering backend gives an [`SvgrRasterizer`]
//! ([`FFramesRenderBackend::svgr_rasterizer`](crate::FFramesRenderBackend::svgr_rasterizer)).
//! The render puts it into an [`SvgrImages`] and enters it on each thread that calls
//! `Video::render_frame` ([`SvgrImages::enter`]). `render_svgr` uses the images that the
//! thread entered.

use std::cell::Cell;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError};

use crate::media::ImageData;
pub use crate::media::{image_pixels, rendered_image};
use crate::{Svgr, usvgr};

#[cfg(not(feature = "compile-time-svgtree"))]
pub(crate) mod runtime;
#[cfg(not(feature = "compile-time-svgtree"))]
#[doc(hidden)]
pub use runtime::{ImageHref, StringHref};

/// The number of images of static trees that one render keeps.
const STATIC_IMAGES: NonZeroUsize = NonZeroUsize::new(64).unwrap();
type StaticImage = Arc<Mutex<Option<ImageData<'static>>>>;

/// Renders converted svgr trees into images for
/// [`FFramesContext::render_svgr`](crate::FFramesContext::render_svgr). A backend shares
/// one rasterizer between all threads of a render.
pub trait SvgrRasterizer: Sync {
    /// The device that can sample this rasterizer's textures in place.
    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    fn shared_gpu(&self) -> Option<crate::SharedGpu> {
        None
    }

    /// Renders `tree` scaled to `width` x `height` pixels over a transparent background.
    /// Returns premultiplied RGBA pixels ([`rendered_image`]) or a texture on the GPU of
    /// the backend (`fframes::wgpu_layer`). `None` when the backend cannot render it.
    fn rasterize(&self, tree: &usvgr::Tree, width: u32, height: u32) -> Option<ImageData<'static>>;
}

/// The svgr images of one render: the rasterizer of the backend and the images of static
/// trees, which render once.
pub struct SvgrImages<'a> {
    rasterizer: Option<Box<dyn SvgrRasterizer + 'a>>,
    /// A selected backend can share a GPU or require pixels. An unbound
    /// preview inherits the calling thread's device.
    #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
    gpu: Option<crate::GpuScope>,
    static_images: Mutex<lru::LruCache<(u64, u32, u32), StaticImage>>,
}

/// What [`SvgrImages::enter`] makes available to the thread.
struct Scope<'s> {
    images: &'s SvgrImages<'s>,
    options: &'s usvgr::Options<'s>,
    font_db: &'s usvgr::fontdb::Database,
    #[cfg(not(feature = "compile-time-svgtree"))]
    hrefs: Option<runtime::Images>,
}

thread_local! {
    /// The [`Scope`] of the innermost [`SvgrImages::enter`] on this thread, or null.
    static ACTIVE: Cell<*const ()> = const { Cell::new(std::ptr::null()) };
}

impl<'a> SvgrImages<'a> {
    /// `rasterizer` is what [`FFramesRenderBackend::svgr_rasterizer`](crate::FFramesRenderBackend::svgr_rasterizer)
    /// returns. Without one `render_svgr` returns `None`.
    pub fn new(rasterizer: Option<Box<dyn SvgrRasterizer + 'a>>) -> Self {
        Self {
            #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
            gpu: rasterizer
                .as_ref()
                .map(|r| crate::GpuScope::new(r.shared_gpu())),
            rasterizer,
            static_images: Mutex::new(lru::LruCache::new(STATIC_IMAGES)),
        }
    }

    /// A standalone preview has a fallback for nested SVGs before the
    /// caller picks a frame renderer. It has not selected a device yet.
    pub(crate) fn unbound(rasterizer: Option<Box<dyn SvgrRasterizer + 'a>>) -> Self {
        Self {
            rasterizer,
            ..Self::new(None)
        }
    }

    /// Runs `f` with these images as the images of `render_svgr` on this thread. Call
    /// `Video::render_frame` in `f`. `options` and `font_db` convert the trees. Give the
    /// ones that convert the frames.
    pub fn enter<R>(
        &self,
        options: &usvgr::Options,
        font_db: &usvgr::fontdb::Database,
        f: impl FnOnce() -> R,
    ) -> R {
        self.enter_scope(
            &Scope {
                images: self,
                options,
                font_db,
                #[cfg(not(feature = "compile-time-svgtree"))]
                hrefs: None,
            },
            f,
        )
    }

    /// [`Self::enter`] for one frame, from `render_frame` through the conversion of its
    /// tree. Keeps the images in the `<image href>`s of a string SVG until then.
    pub(crate) fn enter_frame<R>(
        &self,
        options: &usvgr::Options,
        font_db: &usvgr::fontdb::Database,
        f: impl FnOnce() -> R,
    ) -> R {
        self.enter_scope(
            &Scope {
                images: self,
                options,
                font_db,
                #[cfg(not(feature = "compile-time-svgtree"))]
                hrefs: Some(runtime::Images::default()),
            },
            f,
        )
    }

    fn enter_scope<R>(&self, scope: &Scope<'_>, f: impl FnOnce() -> R) -> R {
        /// Puts the previous scope back, also when `f` panics.
        struct Restore(*const ());
        impl Drop for Restore {
            fn drop(&mut self) {
                ACTIVE.set(self.0);
            }
        }

        let _restore = Restore(ACTIVE.replace(std::ptr::from_ref(scope).cast()));
        #[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
        if let Some(gpu) = &self.gpu {
            return gpu.enter(f);
        }
        f()
    }
}

impl Scope<'_> {
    fn render(&self, svgr: Svgr<'_>, width: u32, height: u32) -> Option<ImageData<'static>> {
        let rasterizer = self.images.rasterizer.as_deref()?;
        let Some(hash) = static_hash(&svgr) else {
            return self.rasterize(rasterizer, svgr, width, height);
        };
        // Concurrent first frames must share the same image and its GPU
        // texture. Wait only for this tree, leaving other sizes and trees free.
        let slot = self
            .images
            .static_images
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get_or_insert((hash, width, height), StaticImage::default)
            .clone();
        let mut image = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if image.is_none() {
            *image = self.rasterize(rasterizer, svgr, width, height);
        }
        image.clone()
    }

    fn rasterize(
        &self,
        rasterizer: &dyn SvgrRasterizer,
        svgr: Svgr<'_>,
        width: u32,
        height: u32,
    ) -> Option<ImageData<'static>> {
        let tree = svgr
            .into_svg_tree(self.options, &mut usvgr::Cache::default(), self.font_db)
            .inspect_err(|e| {
                let message = format!("render_svgr can not convert the tree: {e}");
                crate::log::warn!("{message}");
                crate::diagnostics::report(crate::diagnostics::Diagnostic::RendererWarning {
                    message,
                });
            })
            .ok()?;
        rasterizer.rasterize(&tree, width, height)
    }
}

impl std::fmt::Debug for SvgrImages<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SvgrImages").finish_non_exhaustive()
    }
}

/// Renders `svgr` with the images that this thread entered. `None` when it entered none.
pub(crate) fn render_svgr(svgr: Svgr<'_>, width: u32, height: u32) -> Option<ImageData<'static>> {
    if width == 0 || height == 0 {
        return None;
    }
    with_scope(|scope| scope.render(svgr, width, height))
}

/// An SVG sample is converted immediately. Keep the frame's existing image aliases
/// visible, but release aliases created by the sample before building the next one.
pub(crate) fn with_sample_images<R>(draw: impl FnOnce() -> Option<R>) -> Option<R> {
    #[cfg(feature = "compile-time-svgtree")]
    return draw();

    #[cfg(not(feature = "compile-time-svgtree"))]
    with_scope(|scope| {
        let sample = Scope {
            // Plain `enter` has no frame map. Even there, the sample can resolve
            // its own images. Existing aliases share their pixels via Arc.
            hrefs: Some(scope.hrefs.clone().unwrap_or_default()),
            ..*scope
        };
        scope.images.enter_scope(&sample, draw)
    })
}

fn with_scope<R>(f: impl FnOnce(&Scope<'_>) -> Option<R>) -> Option<R> {
    let scope = ACTIVE.get();
    if scope.is_null() {
        return None;
    }
    // SAFETY: `SvgrImages::enter` sets the pointer to a scope on its stack and puts the
    // previous value back before that scope ends. The reference does not leave this call.
    let scope = unsafe { &*scope.cast::<Scope<'_>>() };
    f(scope)
}

/// The hash of `svgr` when its whole tree is static (has no `{}`). The same hash means the
/// same tree.
fn static_hash(svgr: &Svgr<'_>) -> Option<u64> {
    #[cfg(feature = "compile-time-svgtree")]
    if let [Some(root)] = svgr.svg_tree.nodes.as_slice() {
        return root.static_hash;
    }
    let _ = svgr;
    None
}

#[cfg(all(test, feature = "compile-time-svgtree"))]
#[test]
fn concurrent_static_rasters_share_the_first_successful_image() {
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Rasterizer<'a>(&'a AtomicUsize);
    impl SvgrRasterizer for Rasterizer<'_> {
        fn rasterize(&self, _: &usvgr::Tree, w: u32, h: u32) -> Option<ImageData<'static>> {
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                return None;
            }
            Some(rendered_image(w, h, vec![0; (w * h * 4) as usize]))
        }
    }

    let attempts = AtomicUsize::new(0);
    let images = SvgrImages::new(Some(Box::new(Rasterizer(&attempts))));
    let render = || {
        images.enter(
            &usvgr::Options::default(),
            &usvgr::fontdb::Database::new(),
            || {
                render_svgr(
                    crate::svgr!(<svg width="2" height="2"><rect width="2" height="2"/></svg>),
                    2,
                    2,
                )
            },
        )
    };
    assert!(render().is_none());
    let start = Barrier::new(8);
    std::thread::scope(|scope| {
        let tasks: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    render().unwrap()
                })
            })
            .collect();
        for task in tasks {
            let image = task.join().unwrap();
            assert!(Arc::ptr_eq(&image.image, &render().unwrap().image));
        }
    });
    assert_eq!(attempts.load(Ordering::Relaxed), 2);
}
