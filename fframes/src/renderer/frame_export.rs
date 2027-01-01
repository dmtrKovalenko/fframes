use super::encoder::EncoderOptions;
use super::pix_fmt::YuvMatrix;
use super::renderer_error::{
    FFramesRendererError, FFramesRendererResult, RenderEncodingError, RenderEncodingResult,
};
use super::{FrameRenderer, encoder::av_error_to_string, stream};
use crate::media::ffmpeg_sys_fframes::SwsFlags::SWS_BICUBIC;
use crate::media::ffmpeg_sys_fframes::*;
use crate::{Color, usvgr};
use std::ffi::{CStr, c_void};
use std::path::Path;
use std::ptr::NonNull;

fn ffmpeg_error(code: i32) -> RenderEncodingError {
    RenderEncodingError::FFmpegError(code, av_error_to_string(code))
}

/// A counted reference to a libav buffer (`AVBufferRef`). Hardware device and frames contexts
/// are passed around this way.
pub struct AvBuffer(NonNull<AVBufferRef>);

unsafe impl Send for AvBuffer {}
unsafe impl Sync for AvBuffer {}

impl AvBuffer {
    /// Wraps external storage in a libav buffer. On success, libav calls `free` with a
    /// null opaque pointer when the last reference is dropped. On failure the caller
    /// retains ownership of the storage.
    ///
    /// # Safety
    /// `data` must remain valid for `size` bytes until `free` is called.
    /// The callback must be safe to run on whichever thread drops the final reference.
    #[inline(never)]
    pub unsafe fn from_external(
        data: *mut u8,
        size: usize,
        free: unsafe extern "C" fn(*mut c_void, *mut u8),
    ) -> Option<Self> {
        unsafe { Self::from_external_with_opaque(data, size, std::ptr::null_mut(), free) }
    }

    /// Like [`Self::from_external`], passing the storage owner to `free`.
    /// On failure the caller retains ownership of both pointers.
    ///
    /// # Safety
    /// `data` must remain valid for `size` bytes. The storage and `opaque`
    /// must remain valid until `free` runs, potentially on another thread.
    #[inline(never)]
    pub unsafe fn from_external_with_opaque(
        data: *mut u8,
        size: usize,
        opaque: *mut c_void,
        free: unsafe extern "C" fn(*mut c_void, *mut u8),
    ) -> Option<Self> {
        unsafe { Self::from_raw(av_buffer_create(data, size, Some(free), opaque, 0)) }
    }

    /// Transfers this reference to a libav owner, such as an `AVFrame::buf` slot.
    pub fn into_raw(self) -> *mut AVBufferRef {
        std::mem::ManuallyDrop::new(self).as_ptr()
    }

    // The generic hardware_frames caller can live in the video executable. Keep
    // libav's native calls inside the engine that links libav.
    #[inline(never)]
    fn allocate_hw_frames(&self) -> RenderEncodingResult<Self> {
        unsafe { Self::from_raw(av_hwframe_ctx_alloc(self.as_ptr())) }
            .ok_or_else(|| RenderEncodingError::CantAllocate("hardware frames".to_owned()))
    }

    #[inline(never)]
    fn init_hw_frames(&self) -> RenderEncodingResult<()> {
        let status = unsafe { av_hwframe_ctx_init(self.as_ptr()) };
        if status < 0 {
            Err(ffmpeg_error(status))
        } else {
            Ok(())
        }
    }

    /// Takes ownership of `buffer`, `None` when it is null.
    ///
    /// # Safety
    /// `buffer` must be a valid reference that nothing else unreferences.
    pub unsafe fn from_raw(buffer: *mut AVBufferRef) -> Option<Self> {
        NonNull::new(buffer).map(Self)
    }

    pub fn as_ptr(&self) -> *mut AVBufferRef {
        self.0.as_ptr()
    }

    /// The payload of the buffer, e.g. the `AVHWFramesContext` of a frames context.
    pub fn data<T>(&self) -> *mut T {
        unsafe { (*self.0.as_ptr()).data.cast() }
    }

    /// A new reference for a libav struct that unreferences it on its own.
    pub fn new_ref(&self) -> *mut AVBufferRef {
        unsafe { av_buffer_ref(self.0.as_ptr()) }
    }
}

impl Clone for AvBuffer {
    fn clone(&self) -> Self {
        Self(NonNull::new(self.new_ref()).expect("av_buffer_ref: out of memory"))
    }
}

impl Drop for AvBuffer {
    fn drop(&mut self) {
        unsafe { av_buffer_unref(&mut self.0.as_ptr()) }
    }
}

impl std::fmt::Debug for AvBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "AvBuffer({:p})", self.0.as_ptr())
    }
}

/// A frame on its way to the video encoder: an owned libav `AVFrame`.
///
/// It either carries pixels in the software format of the encoder or references a hardware
/// surface (a `CVPixelBuffer`, a Vulkan image), in which case the pixels never leave the GPU.
pub struct VideoFrame(NonNull<AVFrame>);

unsafe impl Send for VideoFrame {}

impl VideoFrame {
    /// A frame without buffers (`av_frame_alloc`).
    pub fn empty() -> RenderEncodingResult<Self> {
        NonNull::new(unsafe { av_frame_alloc() })
            .map(Self)
            .ok_or_else(|| RenderEncodingError::CantAllocate("video frame".to_owned()))
    }

    /// Takes ownership of `frame`, `None` when it is null.
    ///
    /// # Safety
    /// `frame` must come from `av_frame_alloc` and must not be freed by anything else.
    pub unsafe fn from_raw(frame: *mut AVFrame) -> Option<Self> {
        NonNull::new(frame).map(Self)
    }

    /// An independent header (in particular, PTS) referencing the same pixel
    /// buffers. Only used with immutable software frames on their way to the encoder.
    #[cfg(feature = "cpu_renderer")]
    #[inline(never)]
    pub(super) fn share_pixels(&self) -> Option<Self> {
        // SAFETY: The live frame owns its buffers. av_frame_clone returns
        // either a new owned AVFrame referencing them or null on failure.
        unsafe { Self::from_raw(av_frame_clone(self.as_ptr())) }
    }

    /// A frame of a hardware frames pool (`av_hwframe_get_buffer`). What its `data` points
    /// to depends on the hardware format, e.g. `data[3]` is the `CVPixelBufferRef` of a
    /// `VideoToolbox` frame and `data[0]` the `AVVkFrame` of a Vulkan one.
    pub fn from_hw_frames(frames: &AvBuffer) -> RenderEncodingResult<Self> {
        let frame = Self::empty()?;
        let status = unsafe { av_hwframe_get_buffer(frames.as_ptr(), frame.as_ptr(), 0) };
        if status < 0 {
            return Err(ffmpeg_error(status));
        }
        Ok(frame)
    }

    /// Copies a hardware frame into memory (`av_hwframe_transfer_data`), in the first
    /// software format its frames context transfers to. The encoder never needs this; it
    /// is the way to look at what a hardware frame holds.
    pub fn download(&self) -> RenderEncodingResult<Self> {
        let frame = Self::empty()?;
        let status = unsafe { av_hwframe_transfer_data(frame.as_ptr(), self.as_ptr(), 0) };
        if status < 0 {
            return Err(ffmpeg_error(status));
        }
        Ok(frame)
    }

    pub fn as_ptr(&self) -> *mut AVFrame {
        self.0.as_ptr()
    }

    /// Hands the frame over to the caller, who has to `av_frame_free` it.
    pub fn into_raw(self) -> *mut AVFrame {
        let frame = self.0.as_ptr();
        std::mem::forget(self);
        frame
    }

    pub fn width(&self) -> i32 {
        unsafe { (*self.as_ptr()).width }
    }

    pub fn height(&self) -> i32 {
        unsafe { (*self.as_ptr()).height }
    }

    pub fn pixel_format(&self) -> AVPixelFormat {
        // set from an `AVPixelFormat` by whoever created the frame
        unsafe { std::mem::transmute::<i32, AVPixelFormat>((*self.as_ptr()).format) }
    }

    /// Start and line size of a plane, a null pointer for planes the format does not have
    /// (and for the pixel planes of hardware frames).
    pub fn plane(&self, index: usize) -> (*mut u8, i32) {
        unsafe {
            let frame = self.as_ptr();
            ((*frame).data[index], (*frame).linesize[index])
        }
    }

    /// Copies the pixels of a plane of a software frame without the line padding.
    /// `width` and `height` are the size of the plane in bytes and rows.
    pub fn copy_plane(&self, index: usize, width: usize, height: usize) -> Vec<u8> {
        let (data, linesize) = self.plane(index);
        assert!(
            !data.is_null() && linesize as usize >= width,
            "frame has no plane {index} of {width} bytes per row"
        );

        let mut pixels = Vec::with_capacity(width * height);
        for row in 0..height {
            pixels.extend_from_slice(unsafe {
                std::slice::from_raw_parts(data.add(row * linesize as usize), width)
            });
        }
        pixels
    }
}

impl Drop for VideoFrame {
    fn drop(&mut self) {
        unsafe { av_frame_free(&mut self.0.as_ptr()) }
    }
}

impl std::fmt::Debug for VideoFrame {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "VideoFrame({:?} {}x{})",
            self.pixel_format(),
            self.width(),
            self.height()
        )
    }
}

fn pixel_format_flags(format: AVPixelFormat) -> u64 {
    unsafe {
        let descriptor = av_pix_fmt_desc_get(format);
        if descriptor.is_null() {
            0
        } else {
            (*descriptor).flags
        }
    }
}

/// `true` for formats that reference a hardware surface (`AV_PIX_FMT_VIDEOTOOLBOX`,
/// `AV_PIX_FMT_VULKAN`, ...) instead of carrying pixels.
pub fn is_hardware_pixel_format(format: AVPixelFormat) -> bool {
    pixel_format_flags(format) & AV_PIX_FMT_FLAG_HWACCEL as u64 != 0
}

/// The video encoder of a render as a backend sees it while negotiating the frames it will
/// deliver. The codec is resolved the same way `Encoder` does it, nothing is opened yet.
pub struct VideoEncoderInfo<'a> {
    codec: *const AVCodec,
    /// The container wants the codec headers out of band (`AVFMT_GLOBALHEADER`).
    global_header: bool,
    pub width: i32,
    pub height: i32,
    pub fps: i32,
    pub options: &'a EncoderOptions<'a>,
}

impl<'a> VideoEncoderInfo<'a> {
    /// The encoder that will be opened for `output` (only the extension matters) and `options`.
    pub fn for_output(
        output: &Path,
        (width, height, fps): (i32, i32, i32),
        options: &'a EncoderOptions<'a>,
    ) -> RenderEncodingResult<Self> {
        let c_filename = super::ffmpeg_helper::c_path(output)?;

        let (codec, global_header) = unsafe {
            let format = av_guess_format(std::ptr::null(), c_filename.as_ptr(), std::ptr::null());
            if format.is_null() {
                return Err(RenderEncodingError::UnknownExtension(output.to_owned()));
            }

            (
                stream::find_encoder(
                    options.preferred_encoder,
                    options.codec.unwrap_or((*format).video_codec),
                    false,
                )?,
                (*format).flags & AVFMT_GLOBALHEADER != 0,
            )
        };

        Ok(Self {
            codec,
            global_header,
            width,
            height,
            fps,
            options,
        })
    }

    pub fn as_ptr(&self) -> *const AVCodec {
        self.codec
    }

    /// The libav name of the encoder, e.g. `libx264` or `hevc_videotoolbox`.
    pub fn name(&self) -> &str {
        unsafe {
            let name = (*self.codec).name;
            if name.is_null() {
                ""
            } else {
                CStr::from_ptr(name).to_str().unwrap_or("")
            }
        }
    }

    /// The encoder runs on dedicated hardware, e.g. `hevc_videotoolbox` or `h264_nvenc`.
    ///
    /// libav marks such encoders in three ways, and no release uses one of them for all:
    /// `AV_CODEC_CAP_HARDWARE` (NVENC, VAAPI, AMF, Vulkan), `AV_CODEC_CAP_HYBRID` for the
    /// ones that may fall back to software inside their API (QSV, Media Foundation, and
    /// `VideoToolbox` since `FFmpeg` 9), and the hardware configurations they take frames
    /// from (`h264_videotoolbox` has neither flag in `FFmpeg` 8).
    pub fn is_hardware(&self) -> bool {
        unsafe {
            (*self.codec).capabilities & (AV_CODEC_CAP_HARDWARE | AV_CODEC_CAP_HYBRID) as i32 != 0
                || !avcodec_get_hw_config(self.codec, 0).is_null()
        }
    }

    /// `EncoderOptions::pixel_format`: what the user asked the video to be stored in.
    pub fn requested_pixel_format(&self) -> AVPixelFormat {
        self.options.pixel_format
    }

    /// The pixel formats the encoder takes, `None` when it does not tell.
    pub fn pixel_formats(&self) -> Option<&[AVPixelFormat]> {
        unsafe { stream::supported_pixel_formats(self.codec) }
    }

    pub fn supports(&self, format: AVPixelFormat) -> bool {
        self.pixel_formats()
            .is_none_or(|formats| formats.contains(&format))
    }

    /// `libx264` and `libx265` refuse frames that cut a chroma sample, with an error that
    /// does not name the size. Other encoders, such as FFV1, take them.
    fn check_chroma_dimensions(&self, format: AVPixelFormat) -> RenderEncodingResult<()> {
        let descriptor = unsafe { av_pix_fmt_desc_get(format).as_ref() };
        let Some(descriptor) = descriptor.filter(|_| matches!(self.name(), "libx264" | "libx265"))
        else {
            return Ok(());
        };
        let align = |size: i32, log2: u8| (size as u32).next_multiple_of(1 << log2);
        let width = align(self.width, descriptor.log2_chroma_w);
        let height = align(self.height, descriptor.log2_chroma_h);
        if (width, height) == (self.width as u32, self.height as u32) {
            return Ok(());
        }
        Err(RenderEncodingError::Internal(format!(
            "{} can not encode {}x{} as {format:?}, use for example {width}x{height}",
            self.name(),
            self.width,
            self.height,
        )))
    }

    /// Opens the encoder for `input` the way the render will and closes it again. This is
    /// how a backend finds out that hardware frames it could deliver are not accepted on
    /// this machine (no such encoder in the driver, unsupported size or format) while it
    /// can still offer something else.
    pub fn try_open(&self, input: &EncoderInput) -> RenderEncodingResult<()> {
        unsafe {
            let mut context = avcodec_alloc_context3(self.codec);
            if context.is_null() {
                return Err(RenderEncodingError::CantAllocate(
                    "encoding context".to_owned(),
                ));
            }

            let result = stream::open_video_encoder(
                context,
                self.codec,
                (
                    self.width,
                    self.height,
                    stream::EncoderRate::Integer(self.fps),
                ),
                self.global_header,
                self.options,
                input,
                1,
            );
            avcodec_free_context(&raw mut context);
            result
        }
    }

    /// The encoder lists `format` explicitly. Unlike [`Self::supports`] this is `false` for
    /// encoders that do not publish their formats, use it for hardware formats.
    pub fn lists(&self, format: AVPixelFormat) -> bool {
        self.pixel_formats()
            .is_some_and(|formats| formats.contains(&format))
    }
}

/// What the video encoders of a render are opened with, the outcome of
/// `FFramesRenderBackend::negotiate_encoder_input`. Every [`VideoFrame`] submitted to the
/// render has to match it.
#[derive(Debug, Clone)]
pub struct EncoderInput {
    /// `AVCodecContext::pix_fmt`: a software format, or a hardware one together with
    /// `hw_frames_ctx`.
    pub pixel_format: AVPixelFormat,
    /// The pool the hardware frames come from (`AVCodecContext::hw_frames_ctx`).
    pub hw_frames_ctx: Option<AvBuffer>,
    /// `AVCodecContext::hw_device_ctx` for encoders that want the device only.
    pub hw_device_ctx: Option<AvBuffer>,
    /// The matrix the frames are converted to YUV with. The encoder tags the stream with it.
    pub color_matrix: YuvMatrix,
}

impl EncoderInput {
    /// Frames with pixels in memory, converted with BT.601.
    pub fn software(pixel_format: AVPixelFormat) -> Self {
        Self {
            pixel_format,
            hw_frames_ctx: None,
            hw_device_ctx: None,
            color_matrix: YuvMatrix::Bt601,
        }
    }

    /// Frames with pixels in memory in the pixel format and color matrix of `options`.
    pub fn for_options(options: &EncoderOptions<'_>) -> Self {
        Self::software(options.pixel_format).with_color_matrix(options.color_matrix)
    }

    /// The same frames converted with `color_matrix`.
    #[must_use]
    pub fn with_color_matrix(self, color_matrix: YuvMatrix) -> Self {
        Self {
            color_matrix,
            ..self
        }
    }

    /// The pixel format the user requested, as long as the encoder takes it in this size.
    pub fn requested(encoder: &VideoEncoderInfo<'_>) -> RenderEncodingResult<Self> {
        let format = encoder.requested_pixel_format();
        if !encoder.supports(format) {
            return Err(RenderEncodingError::InvalidPixFmt(format));
        }
        encoder.check_chroma_dimensions(format)?;
        Ok(Self::for_options(encoder.options))
    }

    /// Hardware frames of `format` holding `sw_format` pixels, allocated by libav on `device`
    /// (see [`hardware_device`]). Get the frames with [`VideoFrame::from_hw_frames`].
    /// They are converted with BT.601 unless [`Self::with_color_matrix`] says otherwise.
    ///
    /// `configure` runs before the pool is initialized and may adjust the API specific
    /// context (`AVHWFramesContext::hwctx`).
    pub fn hardware_frames(
        device: &AvBuffer,
        format: AVPixelFormat,
        sw_format: AVPixelFormat,
        (width, height): (i32, i32),
        configure: impl FnOnce(&mut AVHWFramesContext),
    ) -> RenderEncodingResult<Self> {
        unsafe {
            let frames = device.allocate_hw_frames()?;

            let context = &mut *frames.data::<AVHWFramesContext>();
            context.format = format;
            context.sw_format = sw_format;
            context.width = width;
            context.height = height;
            configure(context);

            frames.init_hw_frames()?;

            Ok(Self {
                pixel_format: format,
                hw_frames_ctx: Some(frames),
                hw_device_ctx: None,
                color_matrix: YuvMatrix::Bt601,
            })
        }
    }

    pub fn is_hardware(&self) -> bool {
        is_hardware_pixel_format(self.pixel_format)
    }

    /// The format of the pixels: `pixel_format` itself, or what the hardware frames hold.
    pub fn software_format(&self) -> AVPixelFormat {
        match &self.hw_frames_ctx {
            Some(frames) => unsafe { (*frames.data::<AVHWFramesContext>()).sw_format },
            None => self.pixel_format,
        }
    }
}

/// Opens a libav hardware device (`av_hwdevice_ctx_create`). Fails when `FFmpeg` was built
/// without it or the machine has no such device.
pub fn hardware_device(device_type: AVHWDeviceType) -> RenderEncodingResult<AvBuffer> {
    unsafe {
        let mut device = std::ptr::null_mut();
        let status = av_hwdevice_ctx_create(
            &raw mut device,
            device_type,
            std::ptr::null(),
            std::ptr::null_mut(),
            0,
        );
        if status < 0 {
            return Err(ffmpeg_error(status));
        }

        AvBuffer::from_raw(device)
            .ok_or_else(|| RenderEncodingError::CantAllocate("hardware device".to_owned()))
    }
}

/// The Vulkan device of the process, shared by the video decoders of a render that draws
/// their frames on the GPU ([`VideoDecodersWorker::with_gpu_frames`](crate::VideoDecodersWorker::with_gpu_frames)),
/// the rendering backend and the encoder (feature `vulkan`). Opens it on first use and
/// keeps it for the life of the process: libav devices opened by several threads at the
/// same time crash some drivers (NVIDIA's `vkCreateDevice`).
#[cfg(feature = "vulkan")]
pub fn shared_vulkan_device() -> RenderEncodingResult<AvBuffer> {
    unsafe {
        let mut device = std::ptr::null_mut();
        let status = crate::media::shared_vulkan_device(&raw mut device);
        if status < 0 {
            return Err(ffmpeg_error(status));
        }

        AvBuffer::from_raw(device)
            .ok_or_else(|| RenderEncodingError::CantAllocate("hardware device".to_owned()))
    }
}

/// Where the planes of a software frame are inside its pixel buffer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameLayout {
    /// Size of the pixel buffer in bytes.
    pub size: usize,
    /// `(offset, linesize)` of every plane the format has.
    pub planes: [Option<(usize, i32)>; 4],
}

impl FrameLayout {
    /// Check every byte range before handing plane pointers to libav. A
    /// packed layout can have two planes side by side in the same rows.
    fn validate(&self, format: AVPixelFormat, width: i32, height: i32) -> RenderEncodingResult<()> {
        let invalid = || RenderEncodingError::Internal("invalid video frame layout".into());
        if width <= 0 || height <= 0 || self.size > isize::MAX as usize {
            return Err(invalid());
        }
        let mut widths = [0; 4];
        let mut sizes = [0; 4];
        // SAFETY: Both libav functions fill arrays of four entries.
        unsafe {
            let status = av_image_fill_linesizes(widths.as_mut_ptr(), format, width);
            if status < 0 {
                return Err(ffmpeg_error(status));
            }
            let strides = widths.map(|w| w as isize);
            let status =
                av_image_fill_plane_sizes(sizes.as_mut_ptr(), format, height, strides.as_ptr());
            if status < 0 {
                return Err(ffmpeg_error(status));
            }
        }
        for (i, plane) in self.planes.iter().enumerate() {
            let Some((offset, stride)) = *plane else {
                if sizes[i] != 0 {
                    return Err(invalid());
                }
                continue;
            };
            if sizes[i] == 0 || stride < widths[i] || offset >= self.size {
                return Err(invalid());
            }
            // Palette data has a size but no row stride.
            let rows = sizes[i].checked_div(widths[i] as usize).unwrap_or(1);
            let padding = (stride - widths[i]) as usize;
            let extent = (rows - 1)
                .checked_mul(padding)
                .and_then(|n| sizes[i].checked_add(n));
            if extent.is_none_or(|n| n > self.size - offset) {
                return Err(invalid());
            }
        }
        Ok(())
    }

    /// The layout libav uses for frames of `format`: lines padded for SIMD access.
    pub fn of(format: AVPixelFormat, width: i32, height: i32) -> RenderEncodingResult<Self> {
        const ALIGN: i32 = 64;

        unsafe {
            let mut linesizes = [0_i32; 4];
            let status = av_image_fill_linesizes(linesizes.as_mut_ptr(), format, width);
            if status < 0 {
                return Err(ffmpeg_error(status));
            }
            for linesize in &mut linesizes {
                *linesize = (*linesize + ALIGN - 1) & !(ALIGN - 1);
            }

            // encoders may read whole macroblocks
            let padded_height = (height + 31) & !31;
            let wide_linesizes = linesizes.map(|linesize| linesize as isize);
            let mut sizes = [0_usize; 4];
            let status = av_image_fill_plane_sizes(
                sizes.as_mut_ptr(),
                format,
                padded_height,
                wide_linesizes.as_ptr(),
            );
            if status < 0 {
                return Err(ffmpeg_error(status));
            }

            let mut layout = Self::default();
            for (plane, (&size, &linesize)) in sizes.iter().zip(&linesizes).enumerate() {
                if size > 0 {
                    layout.planes[plane] = Some((layout.size, linesize));
                    layout.size += size;
                }
            }
            layout.size += ALIGN as usize;

            Ok(layout)
        }
    }
}

#[test]
fn pool_checks_the_last_byte_of_side_by_side_planes() {
    let format = AVPixelFormat::AV_PIX_FMT_YUV420P;
    let mut layout = FrameLayout {
        size: 96,
        planes: [Some((0, 8)), Some((64, 8)), Some((68, 8)), None],
    };
    assert!(FramePool::with_layout(format, 8, 8, layout).is_ok());
    layout.size -= 1;
    assert!(FramePool::with_layout(format, 8, 8, layout).is_err());
    layout.size += 1;
    for invalid in [None, Some((usize::MAX, 8)), Some((68, 3)), Some((68, -8))] {
        layout.planes[2] = invalid;
        assert!(FramePool::with_layout(format, 8, 8, layout).is_err());
    }
}

#[test]
fn external_allocator_lives_until_the_last_pooled_frame_is_released() {
    use std::sync::Arc;

    unsafe extern "C" fn allocate(_: *mut c_void, size: usize) -> *mut AVBufferRef {
        unsafe { av_buffer_alloc(size) }
    }

    unsafe extern "C" fn release(opaque: *mut c_void) {
        drop(unsafe { Arc::from_raw(opaque.cast::<u8>()) });
    }

    let owner = Arc::new(0_u8);
    let format = AVPixelFormat::AV_PIX_FMT_YUV420P;
    let layout = FrameLayout::of(format, 8, 8).unwrap();
    let create = |layout| unsafe {
        FramePool::with_allocator(
            format,
            8,
            8,
            layout,
            Arc::into_raw(owner.clone()).cast_mut().cast(),
            allocate,
            release,
        )
    };
    assert!(create(FrameLayout { size: 1, ..layout }).is_err());
    assert_eq!(Arc::strong_count(&owner), 1);
    let pool = create(layout).unwrap();
    let (frame, _) = pool.get_with_opaque().unwrap();
    drop(pool);
    assert_eq!(Arc::strong_count(&owner), 2);
    drop(frame);
    assert_eq!(Arc::strong_count(&owner), 1);
}

/// Hands out software [`VideoFrame`]s of one format and size. The pixel buffers go back to
/// the pool once the encoder is done with a frame, so a render does not allocate per frame.
pub struct FramePool {
    pool: *mut AVBufferPool,
    format: AVPixelFormat,
    width: i32,
    height: i32,
    layout: FrameLayout,
}

unsafe impl Send for FramePool {}
unsafe impl Sync for FramePool {}

impl FramePool {
    pub fn new(format: AVPixelFormat, width: i32, height: i32) -> RenderEncodingResult<Self> {
        Self::with_layout(
            format,
            width,
            height,
            FrameLayout::of(format, width, height)?,
        )
    }

    /// A pool with a custom plane layout, for sources that produce all planes in one buffer.
    /// Rejects missing planes, undersized strides and planes extending beyond the buffer.
    pub fn with_layout(
        format: AVPixelFormat,
        width: i32,
        height: i32,
        layout: FrameLayout,
    ) -> RenderEncodingResult<Self> {
        let pool = unsafe { av_buffer_pool_init(layout.size, None) };
        unsafe { Self::from_raw(pool, format, width, height, layout) }
    }

    /// Uses a custom allocator, for example to share the buffers with a GPU.
    /// Takes ownership of `opaque` even on failure. On success, `release` runs
    /// once the pool and all outstanding buffers have been released.
    ///
    /// # Safety
    /// `allocate` must return an owned, writable libav buffer of at least the
    /// requested size or null. The callbacks, buffers and allocator state must
    /// be safe to use from any thread. `opaque` must be valid until released.
    #[inline(never)]
    pub unsafe fn with_allocator(
        format: AVPixelFormat,
        width: i32,
        height: i32,
        layout: FrameLayout,
        opaque: *mut c_void,
        allocate: unsafe extern "C" fn(*mut c_void, usize) -> *mut AVBufferRef,
        release: unsafe extern "C" fn(*mut c_void),
    ) -> RenderEncodingResult<Self> {
        // Keep the libav calls in fframes when a renderer links the shared engine.
        unsafe {
            let pool = av_buffer_pool_init2(layout.size, opaque, Some(allocate), Some(release));
            if pool.is_null() {
                release(opaque);
            }
            Self::from_raw(pool, format, width, height, layout)
        }
    }

    unsafe fn from_raw(
        pool: *mut AVBufferPool,
        format: AVPixelFormat,
        width: i32,
        height: i32,
        layout: FrameLayout,
    ) -> RenderEncodingResult<Self> {
        if pool.is_null() {
            return Err(RenderEncodingError::CantAllocate("frame pool".to_owned()));
        }

        let frames = Self {
            pool,
            format,
            width,
            height,
            layout,
        };
        frames.layout.validate(format, width, height)?;
        Ok(frames)
    }

    pub fn layout(&self) -> &FrameLayout {
        &self.layout
    }

    /// Get a frame and the original opaque pointer supplied by its allocator.
    /// The caller borrows the storage owner for the lifetime of the frame.
    #[inline(never)]
    pub fn get_with_opaque(&self) -> RenderEncodingResult<(VideoFrame, *mut c_void)> {
        let frame = self.get()?;
        // SAFETY: get() puts a reference from this pool in the first buffer slot.
        let opaque = unsafe { av_buffer_pool_buffer_get_opaque((*frame.as_ptr()).buf[0]) };
        Ok((frame, opaque))
    }

    /// A writable frame. Its pixels are whatever the previous user of the buffer left.
    pub fn get(&self) -> RenderEncodingResult<VideoFrame> {
        let frame = VideoFrame::empty()?;

        unsafe {
            let buffer = av_buffer_pool_get(self.pool);
            if buffer.is_null() {
                return Err(RenderEncodingError::CantAllocate("frame buffer".to_owned()));
            }

            let raw = &mut *frame.as_ptr();
            raw.format = self.format as i32;
            raw.width = self.width;
            raw.height = self.height;
            raw.buf[0] = buffer;
            for (plane, placed) in self.layout.planes.iter().enumerate() {
                if let Some((offset, linesize)) = *placed {
                    raw.data[plane] = (*buffer).data.add(offset);
                    raw.linesize[plane] = linesize;
                }
            }
        }

        Ok(frame)
    }
}

impl Drop for FramePool {
    fn drop(&mut self) {
        // buffers that are still referenced by frames keep the pool alive
        unsafe { av_buffer_pool_uninit(&raw mut self.pool) }
    }
}

// Error diffusion makes a static background shimmer when another part of the
// picture changes. Even swscale's Bayer mode falls back to it at odd widths.
// Use a 4×4 Bayer threshold anchored to the pixel, independent of other pixels.
fn rgb8_index([r, g, b, a]: [u8; 4], x: usize, y: usize, premultiplied: bool) -> u8 {
    const BAYER: [[u16; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
    let threshold = 2 * BAYER[y % 4][x % 4] + 1;
    let level = |c: u8, step: u8| {
        let c = if premultiplied {
            c
        } else {
            ((u16::from(c) * u16::from(a) + 127) / 255) as u8
        };
        let offset = (threshold * u16::from(step) / 32) as u8;
        c.saturating_add(offset) / step
    };
    // FFmpeg's fixed 3:3:2 palette has levels 0..252 for red and green, 0..255 for blue.
    (level(r, 36) << 5) | (level(g, 36) << 2) | level(b, 85)
}

/// Converts premultiplied RGBA8 pixels into software frames on the CPU. Uses the built-in
/// SIMD converter for YUV420P, ordered dithering for RGB8 and swscale for other formats.
/// Alpha formats receive straight colors. Other formats composite over black.
pub struct RgbaFrameConverter {
    pool: FramePool,
    sws: *mut SwsContext,
    matrix: YuvMatrix,
    straight_rgba: Option<Vec<u8>>,
}

unsafe impl Send for RgbaFrameConverter {}

impl RgbaFrameConverter {
    /// Converts with BT.601, see [`Self::with_matrix`].
    pub fn new(format: AVPixelFormat, width: i32, height: i32) -> RenderEncodingResult<Self> {
        Self::with_matrix(format, YuvMatrix::Bt601, width, height)
    }

    /// Converts to YUV formats with `matrix`.
    pub fn with_matrix(
        format: AVPixelFormat,
        matrix: YuvMatrix,
        width: i32,
        height: i32,
    ) -> RenderEncodingResult<Self> {
        if is_hardware_pixel_format(format) {
            return Err(RenderEncodingError::Internal(format!(
                "RGBA pixels can not be converted into {format:?} hardware frames"
            )));
        }

        let pool = FramePool::new(format, width, height)?;
        let sws = if matches!(
            format,
            AVPixelFormat::AV_PIX_FMT_YUV420P | AVPixelFormat::AV_PIX_FMT_RGB8
        ) {
            std::ptr::null_mut()
        } else {
            let sws = unsafe {
                sws_getContext(
                    width,
                    height,
                    AVPixelFormat::AV_PIX_FMT_RGBA,
                    width,
                    height,
                    format,
                    SWS_BICUBIC as i32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if sws.is_null() {
                return Err(RenderEncodingError::Internal(
                    "Can not allocate sws".to_owned(),
                ));
            }
            if let Err(err) = unsafe { set_sws_output_matrix(sws, matrix) } {
                unsafe { sws_freeContext(sws) };
                return Err(err);
            }
            sws
        };

        Ok(Self {
            pool,
            sws,
            matrix,
            straight_rgba: (pixel_format_flags(format) & AV_PIX_FMT_FLAG_ALPHA as u64 != 0)
                .then(Vec::new),
        })
    }

    /// For the frames `input` asks for.
    pub fn for_input(input: &EncoderInput, width: i32, height: i32) -> RenderEncodingResult<Self> {
        Self::with_matrix(input.pixel_format, input.color_matrix, width, height)
    }

    /// `rgba` is premultiplied, with `width * height * 4` bytes without line padding.
    pub fn convert(&mut self, rgba: &[u8]) -> RenderEncodingResult<VideoFrame> {
        self.convert_pixels(rgba, true)
    }

    fn convert_pixels(
        &mut self,
        rgba: &[u8],
        premultiplied: bool,
    ) -> RenderEncodingResult<VideoFrame> {
        let (width, height) = (self.pool.width, self.pool.height);
        let byte_len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if rgba.len() < byte_len {
            return Err(RenderEncodingError::Internal(format!(
                "{} bytes of RGBA do not make a {width}x{height} frame",
                rgba.len()
            )));
        }

        // swscale reads RGBA as straight colors. Only undo premultiplication when the
        // destination retains alpha, using scratch storage so the caller's pixels survive.
        let rgba = if premultiplied && let Some(straight) = &mut self.straight_rgba {
            super::pix_fmt::straight_rgba(&rgba[..byte_len], straight)
        } else {
            rgba
        };

        let frame = self.pool.get()?;
        unsafe {
            let raw = &*frame.as_ptr();
            if self.pool.format == AVPixelFormat::AV_PIX_FMT_RGB8 {
                let (pixels, _) = rgba[..byte_len].as_chunks::<4>();
                for (y, row) in pixels.chunks_exact(width as usize).enumerate() {
                    // The pool validates the stride and owns this writable plane.
                    // RGB8 stores one byte per pixel, followed by any row padding.
                    let dst = raw.data[0].add(y * raw.linesize[0] as usize);
                    for (x, &pixel) in row.iter().enumerate() {
                        dst.add(x).write(rgb8_index(pixel, x, y, premultiplied));
                    }
                }
            } else if self.sws.is_null() {
                super::pix_fmt::fill_yuv420_from_rgba_pixmap_accelerated(
                    self.matrix,
                    width,
                    height,
                    raw.linesize[0],
                    raw.linesize[1],
                    raw.linesize[2],
                    rgba,
                    raw.data[0],
                    raw.data[1],
                    raw.data[2],
                );
            } else {
                let source = [
                    rgba.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                ];
                let source_linesize = [width * 4, 0, 0, 0];
                sws_scale(
                    self.sws,
                    source.as_ptr(),
                    source_linesize.as_ptr(),
                    0,
                    height,
                    raw.data.as_ptr(),
                    raw.linesize.as_ptr(),
                );
            }
        }

        Ok(frame)
    }
}

/// Makes `sws` convert RGB to YUV with `matrix`. swscale converts with BT.601 unless told
/// otherwise. The ranges stay what swscale chose for the formats.
///
/// # Safety
/// `sws` must be a valid context converting from an RGB format.
pub(crate) unsafe fn set_sws_output_matrix(
    sws: *mut SwsContext,
    matrix: YuvMatrix,
) -> RenderEncodingResult<()> {
    let coefficients = match matrix {
        YuvMatrix::Bt601 => SWS_CS_ITU601,
        YuvMatrix::Bt709 => SWS_CS_ITU709,
    };
    unsafe {
        let (mut input_table, mut output_table) = (std::ptr::null_mut(), std::ptr::null_mut());
        let (mut input_range, mut output_range) = (0, 0);
        let (mut brightness, mut contrast, mut saturation) = (0, 0, 0);
        let status = sws_getColorspaceDetails(
            sws,
            &raw mut input_table,
            &raw mut input_range,
            &raw mut output_table,
            &raw mut output_range,
            &raw mut brightness,
            &raw mut contrast,
            &raw mut saturation,
        );
        if status < 0 {
            return Err(ffmpeg_error(status));
        }
        // For RGB input only the output table (the YUV side) takes part.
        let status = sws_setColorspaceDetails(
            sws,
            input_table,
            input_range,
            sws_getCoefficients(coefficients),
            output_range,
            brightness,
            contrast,
            saturation,
        );
        if status < 0 {
            return Err(ffmpeg_error(status));
        }
    }
    Ok(())
}

impl Drop for RgbaFrameConverter {
    fn drop(&mut self) {
        unsafe { sws_freeContext(self.sws) }
    }
}

/// Rasterizes frames straight into what the video encoder takes. One per rendering thread;
/// implementations keep their surfaces, caches and converters between frames.
///
/// The CPU backend rasterizes into RGBA and converts with [`RgbaFrameConverter`]. A GPU
/// backend can convert on the GPU or return hardware frames that are never read back.
pub trait EncoderFrameRenderer {
    /// Renders `tree` scaled to the output size over `background`.
    fn render_tree(
        &mut self,
        tree: &usvgr::Tree,
        background: Color,
    ) -> FFramesRendererResult<VideoFrame>;
}

/// An [`EncoderFrameRenderer`] for any [`FrameRenderer`]: renders RGBA and converts it on
/// the CPU.
pub struct RgbaEncoderFrameRenderer<R: FrameRenderer> {
    renderer: R,
    converter: RgbaFrameConverter,
    width: u32,
    height: u32,
}

impl<R: FrameRenderer> RgbaEncoderFrameRenderer<R> {
    pub fn new(
        renderer: R,
        input: &EncoderInput,
        width: u32,
        height: u32,
    ) -> RenderEncodingResult<Self> {
        Ok(Self {
            renderer,
            converter: RgbaFrameConverter::for_input(input, width as i32, height as i32)?,
            width,
            height,
        })
    }
}

impl<R: FrameRenderer> EncoderFrameRenderer for RgbaEncoderFrameRenderer<R> {
    fn render_tree(
        &mut self,
        tree: &usvgr::Tree,
        background: Color,
    ) -> FFramesRendererResult<VideoFrame> {
        let frame = self
            .renderer
            .render_tree(tree, background, self.width, self.height)?;

        self.converter
            // FrameRenderer already returns straight RGBA, unlike the native rasterizers.
            .convert_pixels(&frame.pixels, false)
            .map_err(|err| FFramesRendererError::from_chunk(0, err))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgb8_preserves_the_palette_and_composites_straight_alpha() {
        let mut red_sum = 0_u16;
        for y in 0..4 {
            for x in 0..4 {
                for i in 0..=u8::MAX {
                    let rgba = [(i >> 5) * 36, ((i >> 2) & 7) * 36, (i & 3) * 85, 255];
                    assert_eq!(rgb8_index(rgba, x, y, true), i);
                }
                assert_eq!(rgb8_index([255, 255, 255, 0], x, y, false), 0);
                let red = rgb8_index([128, 0, 0, 128], x, y, true);
                assert_eq!(rgb8_index([255, 0, 0, 128], x, y, false), red);
                red_sum += u16::from(red >> 5) * 36;
            }
        }
        // The tile should reproduce half red on average, between palette levels.
        assert!(red_sum.abs_diff(16 * 128) <= 16);
    }

    #[test]
    fn rgb8_writes_odd_width_rows_with_padding() {
        let mut converter = RgbaFrameConverter::new(AVPixelFormat::AV_PIX_FMT_RGB8, 3, 2).unwrap();
        let pixels = [
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [0, 0, 0, 0],
            [255, 255, 255, 255],
            [255, 0, 255, 255],
        ];
        let frame = converter.convert(pixels.as_flattened()).unwrap();
        assert_eq!(frame.copy_plane(0, 3, 2), [224, 28, 3, 0, 255, 227]);
    }

    #[test]
    fn frame_releases_external_storage_after_its_last_reference() {
        unsafe extern "C" fn release(_opaque: *mut std::ffi::c_void, data: *mut u8) {
            unsafe { *data += 1 };
        }
        let mut releases = 0_u8;
        let buffer = unsafe { AvBuffer::from_external(&raw mut releases, 1, release) }.unwrap();
        let frame = VideoFrame::empty().unwrap();
        unsafe { (*frame.as_ptr()).buf[0] = buffer.clone().into_raw() };
        drop(buffer);
        assert_eq!(releases, 0);
        drop(frame);
        assert_eq!(releases, 1);
    }

    #[cfg(feature = "h264")]
    #[test]
    fn libx264_needs_whole_chroma_samples() {
        use AVPixelFormat::{AV_PIX_FMT_YUV420P, AV_PIX_FMT_YUV444P};

        for (encoder, pixel_format, suggestion) in [
            ("libx264", AV_PIX_FMT_YUV420P, Some("1200x676")),
            ("libx264", AV_PIX_FMT_YUV444P, None),
            ("ffv1", AV_PIX_FMT_YUV420P, None),
        ] {
            let options = EncoderOptions {
                preferred_encoder: Some(encoder),
                pixel_format,
                ..Default::default()
            };
            let info =
                VideoEncoderInfo::for_output(Path::new("out.mkv"), (1200, 675, 30), &options)
                    .unwrap();
            match (EncoderInput::requested(&info), suggestion) {
                (Ok(_), None) => {}
                (Err(error), Some(size)) => assert!(error.to_string().contains(size), "{error}"),
                (result, _) => panic!("{encoder} {pixel_format:?}: {result:?}"),
            }
        }
    }

    fn is_hardware(encoder: &str) -> bool {
        let options = EncoderOptions {
            preferred_encoder: Some(encoder),
            ..Default::default()
        };
        VideoEncoderInfo::for_output(Path::new("out.mp4"), (64, 64, 30), &options)
            .unwrap_or_else(|err| panic!("{encoder}: {err}"))
            .is_hardware()
    }

    #[test]
    fn software_encoders_are_not_hardware() {
        assert!(!is_hardware("mpeg4"));
        #[cfg(feature = "h264")]
        assert!(!is_hardware("libx264"));
        #[cfg(feature = "h265")]
        assert!(!is_hardware("libx265"));
    }

    #[cfg(any(feature = "h264", feature = "h265"))]
    #[test]
    fn default_options_encode_full_chroma() {
        for encoder in [
            #[cfg(feature = "h264")]
            "libx264",
            #[cfg(feature = "h265")]
            "libx265",
        ] {
            let options = EncoderOptions {
                preferred_encoder: Some(encoder),
                pixel_format: AVPixelFormat::AV_PIX_FMT_YUV444P,
                ..Default::default()
            };
            let info =
                VideoEncoderInfo::for_output(Path::new("out.mp4"), (64, 64, 30), &options).unwrap();
            info.try_open(&EncoderInput::for_options(&options))
                .unwrap_or_else(|err| panic!("{encoder}: {err}"));
        }
    }

    // `FFmpeg` 9 marks them `AV_CODEC_CAP_HYBRID`, `FFmpeg` 8 gave `h264_videotoolbox` no flag
    #[cfg(all(target_os = "macos", feature = "videotoolbox"))]
    #[test]
    fn videotoolbox_encoders_are_hardware() {
        for encoder in [
            "h264_videotoolbox",
            "hevc_videotoolbox",
            "prores_videotoolbox",
        ] {
            assert!(is_hardware(encoder), "{encoder}");
        }
    }
}
