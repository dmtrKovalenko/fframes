//! Decoded video frames that stay on the GPU (feature `vulkan`, [`DecodeMode::GpuFrames`](crate::DecodeMode::GpuFrames)).
//!
//! A Vulkan decoder normally downloads every frame (`av_hwframe_transfer_data`) and converts
//! it to RGBA on the CPU. A render that draws on the GPU of the decoder's own device
//! (`fframes_skia_renderer` with `vulkan-video`) can use the decoded image as it is. The
//! decoder then keeps a reference to the libav frame, and the frame in the tree is a
//! [`GpuVideoFrame`]. The backend draws it from the GPU; anything that can not (a backend on
//! another device, an allocation that failed) reads [`GpuVideoFrame::pixels`], which is the
//! conversion the decoder always did.
//!
//! The frames of a decoder come from a pool of images in GPU memory. Two limits keep many
//! decoders (one per frame-tree thread) from filling it: the frames all decoders hold share
//! a byte budget ([`set_gpu_frame_budget`]), and a decoder keeps at most the frames it
//! reserved. Past either limit a frame is downloaded as usual.

use crate::markers::Markers;
use crate::video_decoder::FFmpegFrameBuf;
use crate::video_types::FrameConvertOptions;
use ffmpeg_sys_fframes::{AVColorRange, AVColorSpace, AVFrame};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use usvgr::PreloadedImageData;

/// The frames in trees: an image that stands for a [`GpuVideoFrame`], see [`Markers`].
static FRAMES: Markers<GpuVideoFrame> = Markers::new("fframes-gpu-video:");

/// Release finished frames after the last tree is drawn. Otherwise the
/// markers would keep their pools alive until another frame was created.
#[doc(hidden)]
pub fn release_unused_gpu_frames() {
    FRAMES.prune();
}

/// The image that stands for `frame` in a tree, as large as the frame is shown. A renderer
/// that does not know it draws nothing; a backend resolves it with
/// [`resolve_gpu_video_frame`].
pub fn gpu_video_image(frame: GpuVideoFrame) -> crate::ImageData<'static> {
    let (width, height) = frame.display_size();
    FRAMES.create_sized(frame, width, height)
}

/// The frame behind `image`, if the decoder kept it on the GPU ([`gpu_video_image`]).
/// Rendering backends call this for every raster image; a backend that does not draw such
/// frames never gets one, see [`DecodeMode::GpuFrames`](crate::DecodeMode::GpuFrames).
pub fn resolve_gpu_video_frame(image: &Arc<PreloadedImageData>) -> Option<Arc<GpuVideoFrame>> {
    FRAMES.resolve(image)
}

/// The least number of frames a decoder must be able to hold on the GPU to be worth it: the
/// one being drawn and the next one.
pub(crate) const MIN_GPU_FRAMES: usize = 2;

/// Frames of all decoders may take this much GPU memory unless the backend knows better
/// ([`set_gpu_frame_budget`]).
const DEFAULT_BUDGET: usize = 512 * 1024 * 1024;

static BUDGET: AtomicUsize = AtomicUsize::new(DEFAULT_BUDGET);
static RESERVED: AtomicUsize = AtomicUsize::new(0);

/// Sets how much GPU memory the frames that decoders keep on the GPU may take together
/// (default 512 MiB). A rendering backend that knows the size of the device sets a share of
/// it. Decoders that find the budget used up download their frames.
pub fn set_gpu_frame_budget(bytes: usize) {
    BUDGET.store(bytes, Ordering::SeqCst);
}

/// GPU memory returned when the decoder and its last retained frame are dropped.
#[derive(Debug)]
struct Reservation {
    reserved: &'static AtomicUsize,
    bytes: usize,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.reserved.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}

fn reserve_from(
    reserved: &'static AtomicUsize,
    budget: usize,
    frame_bytes: usize,
    wanted: usize,
) -> Option<(Reservation, usize)> {
    let frame_bytes = frame_bytes.max(1);
    loop {
        let used = reserved.load(Ordering::SeqCst);
        let frames = (budget.saturating_sub(used) / frame_bytes).min(wanted);
        if frames < MIN_GPU_FRAMES {
            return None;
        }
        let bytes = frames * frame_bytes;
        if reserved
            .compare_exchange(used, used + bytes, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
        {
            return Some((Reservation { reserved, bytes }, frames));
        }
    }
}

/// The decoder cursor holds one reference, and each retained Vulkan frame
/// holds another. Keeping the reservation here also covers frames that
/// outlive the decoder (for example, when the worker evicts a decoder).
#[derive(Debug, Clone)]
pub(crate) struct GpuFrames {
    reservation: Arc<Reservation>,
    limit: usize,
}

impl GpuFrames {
    /// Vulkan allocates decoder surfaces on demand. Bound the references
    /// we retain, independently of libav's dynamic pool.
    pub(crate) fn reserve_nv12(width: i32, height: i32, wanted: usize) -> Option<Self> {
        if width <= 0 || height <= 0 {
            return None;
        }
        let aligned = |size: i32| (size as usize).next_multiple_of(64);
        let bytes = aligned(width)
            .checked_mul(aligned(height))?
            .checked_mul(3)?
            / 2;
        release_unused_gpu_frames();
        let (reservation, limit) =
            reserve_from(&RESERVED, BUDGET.load(Ordering::SeqCst), bytes, wanted)?;
        Some(Self::new(reservation, limit))
    }

    fn new(reservation: Reservation, limit: usize) -> Self {
        Self {
            reservation: Arc::new(reservation),
            limit,
        }
    }

    /// Only the decoder admits a new frame. Exclude its cursor from the count.
    pub(crate) fn has_room(&self) -> bool {
        if Arc::strong_count(&self.reservation) > self.limit {
            // A full pool cannot create the next marker to sweep expired ones.
            release_unused_gpu_frames();
        }
        Arc::strong_count(&self.reservation) <= self.limit
    }
}

/// A decoded frame that never left the GPU: a reference to an `AV_PIX_FMT_VULKAN` frame.
///
/// The backend that draws it has to honor the timeline semaphore and the layout in its
/// `AVVkFrame` (`data[0]`) and update them after its last use, like every user of a libav
/// Vulkan frame. libav waits for the semaphore before it frees the frame, so a frame that
/// is still being read by the GPU outlives the decoder that made it.
pub struct GpuVideoFrame {
    frame: FFmpegFrameBuf,
    options: Option<FrameConvertOptions>,
    pixels: FramePixels,
    picture: (u32, u32),
    display: (u32, u32),
    color_space: AVColorSpace,
    color_range: AVColorRange,
}

impl GpuVideoFrame {
    pub(crate) fn new(
        frame: FFmpegFrameBuf,
        options: Option<FrameConvertOptions>,
        picture: (u32, u32),
        display: (u32, u32),
        (color_space, color_range): (AVColorSpace, AVColorRange),
    ) -> Self {
        Self {
            frame,
            options,
            pixels: FramePixels::default(),
            picture,
            display,
            color_space,
            color_range,
        }
    }

    /// The `AV_PIX_FMT_VULKAN` frame. Valid for as long as `self`.
    pub fn as_ptr(&self) -> *mut AVFrame {
        self.frame.latest_frame_ptr()
    }

    /// The size of the picture in the image of the frame (the image itself has the coded
    /// size, e.g. 1920x1088 for 1080p H.264).
    pub fn picture_size(&self) -> (u32, u32) {
        self.picture
    }

    /// The size the frame is shown at: what the converted pixels would have. A frame whose
    /// pixels are not square (display size differing from the picture) is never kept on the
    /// GPU, so the picture is stretched to this size only by a resize.
    pub fn display_size(&self) -> (u32, u32) {
        self.display
    }

    /// Colors of the frame, the stream's where the frame says nothing.
    pub fn color(&self) -> (AVColorSpace, AVColorRange) {
        (self.color_space, self.color_range)
    }

    /// The frame as the premultiplied RGBA pixels the decoder otherwise delivers: downloaded
    /// from the GPU and converted. For a backend that can not draw the frame from the GPU.
    /// A failed conversion is returned to the caller and can be retried.
    pub fn pixels(&self) -> crate::Result<Arc<PreloadedImageData>> {
        self.pixels.get_or_convert(|| unsafe {
            self.frame
                .convert_last_decoded_frame_into_svg_image(self.options.as_ref())
        })
    }
}

// The decoder's conversion cache is shared by multiple frames. Keep a successful
// conversion here as long as this particular frame is alive.
#[derive(Default)]
struct FramePixels(Mutex<Option<Arc<PreloadedImageData>>>);

impl FramePixels {
    fn get_or_convert(
        &self,
        convert: impl FnOnce() -> crate::Result<Arc<PreloadedImageData>>,
    ) -> crate::Result<Arc<PreloadedImageData>> {
        let mut cached = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(image) = &*cached {
            return Ok(Arc::clone(image));
        }
        let image = convert()?;
        *cached = Some(Arc::clone(&image));
        Ok(image)
    }
}

impl std::fmt::Debug for GpuVideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuVideoFrame")
            .field("picture", &self.picture)
            .field("display", &self.display)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_frame_size_cannot_reserve_gpu_memory() {
        assert!(GpuFrames::reserve_nv12(0, 1080, 4).is_none());
        assert!(GpuFrames::reserve_nv12(1920, -1, 4).is_none());
    }

    #[test]
    fn pixel_conversion_retries_failures_and_caches_success() {
        let pixels = FramePixels::default();
        assert!(matches!(
            pixels.get_or_convert(|| Err(crate::FFramesMediaError::LibAVAllocationError("frame"))),
            Err(crate::FFramesMediaError::LibAVAllocationError("frame"))
        ));
        let image = pixels
            .get_or_convert(|| {
                Ok(Arc::new(PreloadedImageData {
                    data: std::borrow::Cow::Owned(vec![255; 4]),
                    width: 1,
                    height: 1,
                    id: "frame".to_owned(),
                }))
            })
            .unwrap();
        let cached = pixels.get_or_convert(|| panic!("converted twice")).unwrap();
        assert!(Arc::ptr_eq(&image, &cached));
    }

    const FRAME: usize = 3_000_000;

    #[test]
    fn decoders_share_the_budget_and_give_it_back() {
        static RESERVED: AtomicUsize = AtomicUsize::new(0);
        let (first, frames) = reserve_from(&RESERVED, 10 * FRAME, FRAME, 6).unwrap();
        assert_eq!(frames, 6);
        // only four frames are left, and a decoder takes what is there
        let (second, frames) = reserve_from(&RESERVED, 10 * FRAME, FRAME, 6).unwrap();
        assert_eq!(frames, 4);
        // less than the minimum is left: that decoder downloads its frames
        assert!(reserve_from(&RESERVED, 10 * FRAME, FRAME, 6).is_none());
        assert_eq!(RESERVED.load(Ordering::SeqCst), 10 * FRAME);
        drop(first);
        // a decoder that ends gives its frames to the next one
        let (_third, frames) = reserve_from(&RESERVED, 10 * FRAME, FRAME, 9).unwrap();
        assert_eq!(frames, 6);
        drop(second);
        assert_eq!(RESERVED.load(Ordering::SeqCst), 6 * FRAME);
    }

    #[test]
    fn a_decoder_keeps_no_more_frames_than_it_reserved() {
        static RESERVED: AtomicUsize = AtomicUsize::new(0);
        let (reservation, frames) = reserve_from(&RESERVED, 4 * FRAME, FRAME, 3).unwrap();
        let gpu = GpuFrames::new(reservation, frames);
        let held = vec![gpu.clone(); frames];
        assert!(!gpu.has_room());
        drop(held);
        assert!(gpu.has_room());
    }

    #[test]
    fn retained_frames_keep_the_pool_reserved_after_decoder_eviction() {
        static RESERVED: AtomicUsize = AtomicUsize::new(0);
        let budget = 2 * FRAME;
        let (reservation, frames) = reserve_from(&RESERVED, budget, FRAME, 2).unwrap();
        let decoder = GpuFrames::new(reservation, frames);
        let retained = decoder.clone();
        let image = retained.clone();
        drop(decoder);
        drop(retained);
        assert!(reserve_from(&RESERVED, budget, FRAME, 2).is_none());
        drop(image);
        assert_eq!(RESERVED.load(Ordering::SeqCst), 0);
        assert!(reserve_from(&RESERVED, budget, FRAME, 2).is_some());
    }
}
