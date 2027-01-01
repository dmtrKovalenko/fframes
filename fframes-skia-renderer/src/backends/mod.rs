#[cfg(feature = "metal")]
pub mod metal;
#[cfg(feature = "vulkan")]
pub mod vulkan;
#[cfg(feature = "vulkan-video")]
mod vulkan_queue;
#[cfg(feature = "vulkan")]
pub(crate) mod vulkan_readback;
#[cfg(feature = "wgpu")]
mod vulkan_wgpu;

use fframes::{EncoderInput, FFramesRendererError, FFramesRendererResult, VideoEncoderInfo};
use skia_safe::{Surface, gpu::DirectContext, surfaces};

use crate::{HardwareFrameTarget, SkiaFFramesRenderer};

/// Command-line renders and worker threads may have no outer Objective-C
/// autorelease pool. Drain temporary objects after each Skia submission;
/// resources needed by the GPU and encoder have their own references.
#[cfg(feature = "metal")]
pub(crate) use metal_rs::objc::rc::autoreleasepool as with_autorelease_pool;

#[cfg(not(feature = "metal"))]
#[inline]
pub(crate) fn with_autorelease_pool<T>(render: impl FnOnce() -> T) -> T {
    render()
}

/// The lock of the GPU queue a context submits to, see [`SkiaContext::queue_lock`].
pub type QueueLock = std::sync::Arc<std::sync::Mutex<()>>;

/// Holds both queue locks until the submission or readback completes.
#[cfg(feature = "vulkan-video")]
pub struct QueueGuard<'a> {
    _backend: std::sync::MutexGuard<'a, ()>,
    ffmpeg: Option<vulkan_queue::FfmpegGuard>,
}

#[cfg(feature = "vulkan-video")]
impl Drop for QueueGuard<'_> {
    fn drop(&mut self) {
        // Release FFmpeg while the backend mutex still excludes other Skia contexts.
        self.ffmpeg = None;
    }
}

#[cfg(not(feature = "vulkan-video"))]
pub type QueueGuard<'a> = std::sync::MutexGuard<'a, ()>;

/// Holds `lock` (when there is one) until the guard is dropped. On the shared
/// Vulkan device, take the backend mutex first and then the matching `FFmpeg` lock.
pub fn lock_queue(lock: Option<&QueueLock>) -> Option<QueueGuard<'_>> {
    let lock = lock?;
    let backend = lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(feature = "vulkan-video")]
    return Some(QueueGuard {
        _backend: backend,
        ffmpeg: vulkan_queue::FfmpegGuard::acquire(lock),
    });
    #[cfg(not(feature = "vulkan-video"))]
    Some(backend)
}

/// Completed RGBA or BGRA pixels borrowed from a GPU mapping.
pub struct SurfacePixels<'a> {
    /// Rows in display order, including any alignment padding.
    pub bytes: &'a [u8],
    /// Distance in bytes between the starts of successive rows.
    pub row_bytes: usize,
}

impl<'a> SurfacePixels<'a> {
    /// One contiguous slice for tightly packed pixels, otherwise one slice
    /// per row. Padding must never appear in previews or encoder inputs.
    pub(crate) fn chunks(
        self,
        width: u32,
        height: u32,
    ) -> FFramesRendererResult<impl ExactSizeIterator<Item = &'a [u8]>> {
        let invalid = || FFramesRendererError::Skia("incomplete mapped surface".into());
        let row = (width as usize).checked_mul(4).ok_or_else(invalid)?;
        if row == 0 || height == 0 || self.row_bytes < row {
            return Err(invalid());
        }
        let len = self
            .row_bytes
            .checked_mul(height as usize)
            .ok_or_else(invalid)?;
        let bytes = self.bytes.get(..len).ok_or_else(invalid)?;
        let (stride, active) = if self.row_bytes == row {
            (len, len)
        } else {
            (self.row_bytes, row)
        };
        Ok(bytes
            .chunks_exact(stride)
            .map(move |slice| &slice[..active]))
    }
}

#[test]
fn mapped_rows_exclude_padding_and_reject_incomplete_storage() {
    let bytes = [1, 2, 3, 255, 99, 99, 99, 99, 7, 8, 9, 128, 99, 99, 99, 99];
    let mapped = |row_bytes| SurfacePixels {
        bytes: &bytes,
        row_bytes,
    };
    let rows: Vec<_> = mapped(8).chunks(1, 2).unwrap().collect();
    assert_eq!(rows, [&bytes[..4], &bytes[8..12]]);
    assert_eq!(mapped(8).chunks(2, 2).unwrap().len(), 1);
    for stride in [0, 3, 9, usize::MAX] {
        assert!(mapped(stride).chunks(1, 2).is_err());
    }
}

/// Reads the pixels of a GPU surface without keeping the queue of its context busy, see
/// [`SkiaContext::reader`].
pub trait SurfaceReader {
    /// Submits everything drawn with `gpu` followed by a copy of `surface`, waits for the
    /// copy and writes it to `pixels`: rows of `width * 4` bytes without padding, in the
    /// byte order of the surface (which has to be RGBA or BGRA 8888).
    ///
    /// The queue is only held while submitting, not while the GPU works.
    fn read(
        &mut self,
        gpu: &mut DirectContext,
        surface: &mut Surface,
        pixels: &mut [u8],
    ) -> FFramesRendererResult<()> {
        let (w, h) = (surface.width() as u32, surface.height() as u32);
        if u64::from(w) * u64::from(h) > (pixels.len() / 4) as u64 {
            return Err(FFramesRendererError::Skia(
                "short surface readback buffer".into(),
            ));
        }
        let mapped = self
            .read_mapped(gpu, surface)?
            .ok_or_else(|| FFramesRendererError::Skia("surface is not mapped".into()))?;
        let mut remaining = pixels;
        for chunk in mapped.chunks(w, h)? {
            let (dst, tail) = remaining.split_at_mut(chunk.len());
            dst.copy_from_slice(chunk);
            remaining = tail;
        }
        Ok(())
    }

    /// Like [`Self::read`], returning completed pixels in mapped GPU
    /// storage. The pixels may alias the surface, so borrow it and its
    /// context for as long as the caller uses them. Readers without mapped
    /// storage implement [`Self::read`].
    fn read_mapped<'a>(
        &'a mut self,
        _gpu: &'a mut DirectContext,
        _surface: &'a mut Surface,
    ) -> FFramesRendererResult<Option<SurfacePixels<'a>>> {
        Ok(None)
    }
}

/// A GPU context of a backend with a surface to draw into.
pub struct SkiaContext {
    pub surface: Surface,
    /// `None` for backends that render on the CPU.
    pub gpu: Option<DirectContext>,
    /// A Vulkan queue must not be used from two threads at once, and a device can have
    /// fewer queues than a render has GPU contexts (integrated GPUs expose a single one).
    /// Contexts that share a queue share this lock; whoever drives a context holds it
    /// around every call that reaches the queue: a flush that submits, a pixel readback,
    /// dropping the context. `None` when the backend needs no such lock.
    pub queue_lock: Option<QueueLock>,
    /// The fast way to read surfaces of this context back when the queue is shared.
    /// Without it Skia's own readback is used under [`Self::queue_lock`].
    pub reader: Option<Box<dyn SurfaceReader>>,
}

pub trait SkiaBackend: Sync + Send {
    /// Opts into creating preview and encoder surfaces on this Metal backend.
    /// Their commands and completion markers must use the same queue.
    #[cfg(feature = "metal")]
    fn metal_backend(&self) -> Option<&metal::SkiaMetalCtx> {
        None
    }

    /// Device used for layers while this backend generates frames.
    #[cfg(any(feature = "wgpu", feature = "metal-wgpu"))]
    fn shared_gpu(&self) -> Option<&fframes::SharedGpu> {
        None
    }

    /// The [`fframes::SharedGpu::id`] of the device this backend's contexts draw on, when
    /// the backend shares it with wgpu: layers rendered on it are sampled in place.
    fn shared_gpu_id(&self) -> Option<u64> {
        #[cfg(any(feature = "wgpu", feature = "metal-wgpu"))]
        return self.shared_gpu().map(fframes::SharedGpu::id);
        #[cfg(not(any(feature = "wgpu", feature = "metal-wgpu")))]
        None
    }

    /// Whether the decoders of a render with this encoder input share the GPU device of
    /// this backend, so they can hand it decoded frames without leaving the GPU. Only
    /// backends that draw such frames say yes.
    fn shares_device_with_decoders(&self, _input: &EncoderInput) -> bool {
        false
    }

    fn create_skia_surface(&self) -> FFramesRendererResult<(Surface, Option<DirectContext>)>;

    /// Like [`Self::create_skia_surface`], with what the context needs to share its GPU
    /// queue with other contexts of the backend.
    fn create_skia_context(&self) -> FFramesRendererResult<SkiaContext> {
        let (surface, gpu) = self.create_skia_surface()?;
        Ok(SkiaContext {
            surface,
            gpu,
            queue_lock: None,
            reader: None,
        })
    }

    /// A GPU context without a surface, and the lock of its queue. Code that draws into
    /// surfaces of its own size uses it (`FFramesContext::render_svgr`). The default makes
    /// a whole context with [`Self::create_skia_context`] and drops the surface.
    fn create_offscreen_context(
        &self,
    ) -> FFramesRendererResult<(Option<DirectContext>, Option<QueueLock>)> {
        let context = self.create_skia_context()?;
        Ok((context.gpu, context.queue_lock))
    }

    /// The backend that renders for `encoder` when it is not this one: the encoder can only
    /// read frames of another device. Called once per render, before
    /// [`Self::negotiate_hardware_frames`]. `None` (the default) stays on this backend.
    fn backend_for_encoder(&self, _encoder: &VideoEncoderInfo<'_>) -> Option<&Self>
    where
        Self: Sized,
    {
        None
    }

    /// Offers hardware frames to the video encoder of a render: textures Skia draws into and
    /// the encoder reads, so the pixels never leave the GPU. Called once per render before
    /// the encoders are opened.
    ///
    /// `None` (the default) when the backend has no such frames for this encoder; the
    /// frames are converted to its pixel format and read back then.
    fn negotiate_hardware_frames(&self, _encoder: &VideoEncoderInfo<'_>) -> Option<EncoderInput> {
        None
    }

    /// A new GPU context together with the frames negotiated by
    /// [`Self::negotiate_hardware_frames`] that are rendered on it. Called on every GPU
    /// thread of a render.
    fn hardware_frame_target(
        &self,
        _input: &EncoderInput,
        _width: i32,
        _height: i32,
    ) -> FFramesRendererResult<(DirectContext, Box<dyn HardwareFrameTarget>)> {
        Err(FFramesRendererError::Skia(
            "this Skia backend has no hardware frames".to_owned(),
        ))
    }
}

#[derive(Clone, Copy)]
pub struct SkiaCpuCtx {
    width: usize,
    height: usize,
}

/// This is a glue for making skia fframes renderer work on CPU.
/// Please do not use it for the actual rendering, instead consider to use
/// the built-in provided CPU rendering backend (it is faster).
///
/// This is only intended for additional compatibility and testing purposes.
impl SkiaCpuCtx {
    pub fn new(width: usize, height: usize) -> Self {
        Self { width, height }
    }
}

impl SkiaBackend for SkiaCpuCtx {
    fn create_skia_surface(&self) -> FFramesRendererResult<(Surface, Option<DirectContext>)> {
        let surface = surfaces::raster_n32_premul((self.width as i32, self.height as i32))
            .ok_or_else(|| {
                fframes::FFramesRendererError::Custom("Failed to create skia surface".to_string())
            })?;

        Ok((surface, None))
    }
}

impl<'a> SkiaFFramesRenderer<'a, SkiaCpuCtx> {
    /// Creates new CPU based skia renderer. It is not recommended to use it for the final
    /// video rendering, if you are rendering a video on a target without GPU consider
    /// using a built-in CPU renderer.
    ///
    /// Intended for compatibility layer with GPU renderer and/or testing.
    pub fn new_cpu(
        ctx: &'a SkiaCpuCtx,
        pipeline_config: crate::SkiaPipelineConfig,
    ) -> FFramesRendererResult<Self> {
        Ok(Self::new(pipeline_config, ctx))
    }
}
