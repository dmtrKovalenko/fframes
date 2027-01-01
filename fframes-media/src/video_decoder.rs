use crate::FFramesMediaError;
use crate::error::Result;
use crate::gpu_frames::{GpuFrames, GpuVideoFrame};
use crate::video_types::{FrameConvertOptions, PlaybackSpeed, VideoColorInfo};
use ffmpeg_sys_fframes::SwsFlags::{SWS_BICUBIC, SWS_BILINEAR};
use ffmpeg_sys_fframes::*;
use std::borrow::Cow;
use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_void};
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Arc, Mutex};
use usvgr::PreloadedImageData;

/// The video stream's duration in its own time base. Matroska and `WebM` leave the stream
/// duration unset (`AV_NOPTS_VALUE`); their muxers write each track's length as a `DURATION`
/// tag instead, so use that. Only when the tag is missing too fall back to the container's
/// duration, which also covers any longer audio track. Any of these can be missing or 0; the
/// caller treats a non-positive duration as unknown.
unsafe fn stream_duration(fmt_ctx: *mut AVFormatContext, stream: *mut AVStream) -> i64 {
    unsafe {
        if (*stream).duration > 0 {
            return (*stream).duration;
        }
        if let Some(micros) = duration_tag(stream) {
            return av_rescale_q(micros, AV_TIME_BASE_Q, (*stream).time_base);
        }
        if (*fmt_ctx).duration <= 0 {
            return (*stream).duration;
        }
        av_rescale_q((*fmt_ctx).duration, AV_TIME_BASE_Q, (*stream).time_base)
    }
}

/// The stream's `DURATION` tag (`HH:MM:SS.nnnnnnnnn`) in `AV_TIME_BASE` units.
unsafe fn duration_tag(stream: *mut AVStream) -> Option<i64> {
    let entry = unsafe { av_dict_get((*stream).metadata, c"DURATION".as_ptr(), ptr::null(), 0) };
    if entry.is_null() {
        return None;
    }
    let value = unsafe { CStr::from_ptr((*entry).value) }.to_str().ok()?;
    let mut parts = value.trim().splitn(3, ':');
    let hours: i64 = parts.next()?.parse().ok()?;
    let minutes: i64 = parts.next()?.parse().ok()?;
    let seconds = parts.next()?;
    let (seconds, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    let seconds: i64 = seconds.parse().ok()?;
    // Keep the first 6 fractional digits (microseconds), right-padded with zeros.
    let micros = fraction
        .bytes()
        .chain(std::iter::repeat(b'0'))
        .take(6)
        .try_fold(0i64, |acc, digit| {
            digit
                .is_ascii_digit()
                .then(|| acc * 10 + i64::from(digit - b'0'))
        })?;
    // A malformed tag can be arbitrarily large; treat an overflow like a missing tag.
    let total = hours
        .checked_mul(60)?
        .checked_add(minutes)?
        .checked_mul(60)?
        .checked_add(seconds)?
        .checked_mul(1_000_000)?
        .checked_add(micros)?;
    (total > 0).then_some(total)
}

const FFRAMES_VIDEO_PATH_TAG: &str = "___fframes_internal_video_frame_pts___";
// just a little bit faster than the format! macro
pub fn encode_video_resource(resource: &str, pts: i64) -> String {
    let mut buffer = itoa::Buffer::new(); // it will always be on the stack
    let pts_str = buffer.format(pts);

    let mut s =
        String::with_capacity(resource.len() + FFRAMES_VIDEO_PATH_TAG.len() + pts_str.len() + 4);

    s.push_str(resource);
    s.push_str(FFRAMES_VIDEO_PATH_TAG);
    s.push_str(pts_str);
    s.push_str(".png");
    s
}

pub fn decode_video_resource(s: &str) -> Option<(&str, i64)> {
    let s = s.strip_suffix(".png")?;
    let (resource, pts_str) = s.split_once(FFRAMES_VIDEO_PATH_TAG)?;
    Some((resource, pts_str.parse().ok()?))
}

/// Both swscale and GPU renderers use the source dimensions before resizing. A source with
/// no matrix tag is taken as BT.709 when it is HD (1280 wide, so cropped widescreen counts,
/// or taller than PAL's 576 lines) and BT.601 otherwise, as players do.
fn source_matrix(space: AVColorSpace, width: i32, height: i32) -> AVColorSpace {
    match space {
        AVColorSpace::AVCOL_SPC_UNSPECIFIED if width >= 1280 || height > 576 => {
            AVColorSpace::AVCOL_SPC_BT709
        }
        AVColorSpace::AVCOL_SPC_UNSPECIFIED => AVColorSpace::AVCOL_SPC_SMPTE170M,
        other => other,
    }
}

fn yuv_coefficients(space: AVColorSpace, width: i32, height: i32) -> libc::c_int {
    match source_matrix(space, width, height) {
        AVColorSpace::AVCOL_SPC_BT709 => SWS_CS_ITU709,
        AVColorSpace::AVCOL_SPC_BT470BG | AVColorSpace::AVCOL_SPC_SMPTE170M => SWS_CS_ITU601,
        AVColorSpace::AVCOL_SPC_FCC => SWS_CS_FCC,
        AVColorSpace::AVCOL_SPC_SMPTE240M => SWS_CS_SMPTE240M,
        AVColorSpace::AVCOL_SPC_BT2020_NCL => SWS_CS_BT2020,
        _ => SWS_CS_DEFAULT,
    }
}

#[derive(Debug, Clone, Copy)]
struct VideoStreamInfo {
    hw_pix_fmt: Option<AVPixelFormat>,
    stream_index: i32,
    width: i32,
    height: i32,
    display_width: i32,
    display_height: i32,
    color_space: AVColorSpace,
    primaries: AVColorPrimaries,
    transfer: AVColorTransferCharacteristic,
    color_range: AVColorRange,
    time_base: AVRational,
    frame_rate: AVRational,
    duration: i64,
}

/// Color tags libav read from a file. They can be reserved codes the Rust enums do not have,
/// like the primaries 13 to 21 in Matroska; those are unspecified here.
unsafe fn color_tags(
    transfer: *const AVColorTransferCharacteristic,
    primaries: *const AVColorPrimaries,
    matrix: *const AVColorSpace,
    range: *const AVColorRange,
) -> (
    AVColorTransferCharacteristic,
    AVColorPrimaries,
    AVColorSpace,
    AVColorRange,
) {
    unsafe fn read<T: Copy>(ptr: *const T, unknown: T, valid: impl FnOnce(u32) -> bool) -> T {
        const { assert!(size_of::<T>() == size_of::<u32>()) };
        if valid(unsafe { ptr.cast::<u32>().read_unaligned() }) {
            unsafe { ptr.read() }
        } else {
            unknown
        }
    }
    use AVColorPrimaries::*;
    use AVColorRange::*;
    use AVColorSpace::*;
    use AVColorTransferCharacteristic::*;
    unsafe {
        (
            read(transfer, AVCOL_TRC_UNSPECIFIED, |id| {
                id <= AVCOL_TRC_ARIB_STD_B67 as u32
            }),
            read(primaries, AVCOL_PRI_UNSPECIFIED, |id| {
                id <= AVCOL_PRI_SMPTE432 as u32 || id == AVCOL_PRI_EBU3213 as u32
            }),
            read(matrix, AVCOL_SPC_UNSPECIFIED, |id| id < AVCOL_SPC_NB as u32),
            read(range, AVCOL_RANGE_UNSPECIFIED, |id| {
                id < AVCOL_RANGE_NB as u32
            }),
        )
    }
}

impl VideoStreamInfo {
    /// The color tags of the frame, and of the stream where the frame has none.
    unsafe fn with_frame_color(mut self, frame: *const AVFrame) -> Self {
        let (transfer, primaries, matrix, range) = unsafe {
            color_tags(
                &raw const (*frame).color_trc,
                &raw const (*frame).color_primaries,
                &raw const (*frame).colorspace,
                &raw const (*frame).color_range,
            )
        };
        if transfer != AVColorTransferCharacteristic::AVCOL_TRC_UNSPECIFIED {
            self.transfer = transfer;
        }
        if primaries != AVColorPrimaries::AVCOL_PRI_UNSPECIFIED {
            self.primaries = primaries;
        }
        if matrix != AVColorSpace::AVCOL_SPC_UNSPECIFIED {
            self.color_space = matrix;
        }
        if range != AVColorRange::AVCOL_RANGE_UNSPECIFIED {
            self.color_range = range;
        }
        self
    }

    fn color_info(self) -> VideoColorInfo {
        unsafe fn tag(ptr: *const libc::c_char) -> Option<&'static str> {
            if ptr.is_null() {
                return None;
            }
            let name = unsafe { CStr::from_ptr(ptr) }.to_str().ok()?;
            (name != "unknown").then_some(name)
        }
        unsafe {
            VideoColorInfo {
                transfer: tag(av_color_transfer_name(self.transfer)),
                primaries: tag(av_color_primaries_name(self.primaries)),
                matrix: tag(av_color_space_name(self.color_space)),
                range: tag(av_color_range_name(self.color_range)),
            }
        }
    }

    fn color_warning(self) -> Option<(&'static str, &'static str)> {
        use AVColorPrimaries::*;
        use AVColorTransferCharacteristic::*;
        const HDR: &str =
            "fframes does not tone-map HDR. Use a tone-mapped SDR copy to avoid washed-out colors.";
        const WIDE: &str = "fframes does not convert color primaries. Convert the source to BT.709 before import for accurate colors.";
        match self.transfer {
            AVCOL_TRC_SMPTE2084 => Some(("PQ HDR", HDR)),
            AVCOL_TRC_ARIB_STD_B67 => Some(("HLG HDR", HDR)),
            _ => match self.primaries {
                AVCOL_PRI_BT2020 => Some(("BT.2020 primaries", WIDE)),
                AVCOL_PRI_SMPTE431 => Some(("DCI-P3 primaries", WIDE)),
                AVCOL_PRI_SMPTE432 => Some(("P3-D65 primaries", WIDE)),
                _ => None,
            },
        }
    }
}

#[derive(Debug)]
struct SwsScaler {
    width: i32,
    height: i32,
    sws_ctx: *mut SwsContext,
    options: Option<FrameConvertOptions>,
    source_format: Option<AVPixelFormat>,
    source_has_alpha: bool,
    source_color: Option<(AVColorSpace, AVColorRange)>,
    frame_data_len: usize,
    video_stream_info: VideoStreamInfo,
    linesize: [i32; 4],
}

// The scaler exclusively owns its SwsContext. All conversions use it under one mutex.
unsafe impl Send for SwsScaler {}

impl Drop for SwsScaler {
    fn drop(&mut self) {
        unsafe {
            sws_freeContext(self.sws_ctx);
        }
    }
}

const PIX_FMT_SIZE: usize = size_of::<i32>();
const MAX_PIXEL_STRETCH: i64 = 4;

/// Bytes `sws_scale` may write past the end of an RGBA image whose rows are `width * 4` bytes
/// apart. The x86 YUV to RGB converter of `FFmpeg` (`yuv2rgb_fn` in
/// `libswscale/x86/yuv_2_rgb.asm`) stores whole blocks of 16 pixels (64 bytes), at least one
/// per row, so it can write up to 60 bytes past the last row. Frames allocated by `FFmpeg`
/// have padding there.
const SWS_DST_PADDING: usize = 64;

mod yuv422;

impl SwsScaler {
    unsafe fn init_sws_context(
        video_stream_info: &VideoStreamInfo,
        source_pix_fmt: AVPixelFormat,
        source_color: (AVColorSpace, AVColorRange),
        target_width: i32,
        target_height: i32,
    ) -> Result<*mut SwsContext> {
        unsafe {
            let flags = if video_stream_info.width > target_width
                || video_stream_info.height > target_height
            {
                SWS_BICUBIC as libc::c_int // Downscaling
            } else if video_stream_info.width < target_width
                || video_stream_info.height < target_height
            {
                SWS_BILINEAR as libc::c_int // Upscaling
            } else {
                0
            };

            let ctx = sws_getContext(
                video_stream_info.width,
                video_stream_info.height,
                source_pix_fmt,
                target_width,
                target_height,
                AVPixelFormat::AV_PIX_FMT_RGBA,
                flags,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            if ctx.is_null() {
                return Err(FFramesMediaError::LibAVAllocationError("scaling context"));
            }

            // swscale scales RGB and converts its bit depth through YUV. Its defaults use
            // the same matrix both ways, changing only one of them would tint the colors.
            // Bayer mosaics have the RGB flag too.
            let source_flags = av_pix_fmt_desc_get(source_pix_fmt)
                .as_ref()
                .map_or(0, |desc| desc.flags);
            if source_flags & AV_PIX_FMT_FLAG_RGB as u64 != 0
                && source_flags & AV_PIX_FMT_FLAG_BAYER as u64 == 0
            {
                return Ok(ctx);
            }

            // sws_getContext defaults to BT.601, even for tagged BT.709 input.
            // Keep its pixel-format defaults (notably full-range YUVJ) when the
            // source does not specify a range. RGBA output always uses full range.
            let mut input_table = ptr::null_mut();
            let mut output_table = ptr::null_mut();
            let mut input_range = 0;
            let mut output_range = 0;
            let mut brightness = 0;
            let mut contrast = 0;
            let mut saturation = 0;
            let ret = sws_getColorspaceDetails(
                ctx,
                &raw mut input_table,
                &raw mut input_range,
                &raw mut output_table,
                &raw mut output_range,
                &raw mut brightness,
                &raw mut contrast,
                &raw mut saturation,
            );
            if ret < 0 {
                sws_freeContext(ctx);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not read scaling color settings".to_string(),
                )));
            }

            let coefficients = yuv_coefficients(
                source_color.0,
                video_stream_info.width,
                video_stream_info.height,
            );
            match source_color.1 {
                AVColorRange::AVCOL_RANGE_JPEG => input_range = 1,
                AVColorRange::AVCOL_RANGE_MPEG => input_range = 0,
                _ => {}
            }
            // This selects the YUV matrix and range, not transfer-function or
            // color-primary conversion (for example HDR tone mapping).
            let ret = sws_setColorspaceDetails(
                ctx,
                sws_getCoefficients(coefficients),
                input_range,
                output_table,
                1,
                brightness,
                contrast,
                saturation,
            );
            if ret < 0 {
                sws_freeContext(ctx);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not configure scaling color settings".to_string(),
                )));
            }

            Ok(ctx)
        }
    }

    fn calculate_linesize(width: i32) -> [i32; 4] {
        let mut linesize = [0; 4];
        linesize[0] = width * PIX_FMT_SIZE as i32;
        linesize
    }

    fn new(video_stream_info: VideoStreamInfo) -> Self {
        let (width, height) = (
            video_stream_info.display_width,
            video_stream_info.display_height,
        );
        let frame_data_len = width as usize * height as usize * PIX_FMT_SIZE;

        let linesize: [i32; 4] = Self::calculate_linesize(width);
        SwsScaler {
            linesize,
            frame_data_len,
            height,
            width,
            sws_ctx: std::ptr::null_mut(),
            options: None,
            source_format: None,
            source_has_alpha: false,
            source_color: None,
            video_stream_info,
        }
    }

    unsafe fn reinit_sws_context(
        &mut self,
        pix_fmt: AVPixelFormat,
        source_color: (AVColorSpace, AVColorRange),
        options: Option<FrameConvertOptions>,
    ) -> Result<()> {
        let new_width = options.map_or(self.video_stream_info.display_width, |o| {
            o.resize.width as i32
        });
        let new_height = options.map_or(self.video_stream_info.display_height, |o| {
            o.resize.height as i32
        });

        let ctx = Self::init_sws_context(
            &self.video_stream_info,
            pix_fmt,
            source_color,
            new_width,
            new_height,
        )?;
        sws_freeContext(self.sws_ctx);
        self.sws_ctx = ctx;
        self.source_format = Some(pix_fmt);
        let desc = unsafe { av_pix_fmt_desc_get(pix_fmt) };
        self.source_has_alpha =
            !desc.is_null() && unsafe { (*desc).flags } & AV_PIX_FMT_FLAG_ALPHA as u64 != 0;
        self.source_color = Some(source_color);
        self.width = new_width;
        self.height = new_height;
        self.options = options;

        self.frame_data_len = new_width as usize * new_height as usize * PIX_FMT_SIZE;
        self.linesize = Self::calculate_linesize(new_width);
        Ok(())
    }

    unsafe fn convert(
        &mut self,
        options: Option<FrameConvertOptions>,
        source_frame: *mut AVFrame,
        rgba_dst: &mut Vec<u8>,
    ) -> Result<()> {
        // A recording can change its resolution. Every frame is scaled to the display size
        // of the stream.
        let (width, height) = ((*source_frame).width, (*source_frame).height);
        if (width, height) != (self.video_stream_info.width, self.video_stream_info.height) {
            *self = Self::new(VideoStreamInfo {
                width,
                height,
                ..self.video_stream_info
            });
        }
        let source_pix_fmt: AVPixelFormat = std::mem::transmute((*source_frame).format);
        let info = self.video_stream_info.with_frame_color(source_frame);
        let source_color = (info.color_space, info.color_range);
        if self.sws_ctx.is_null()
            || self.options != options
            || self.source_format != Some(source_pix_fmt)
            || self.source_color != Some(source_color)
        {
            self.reinit_sws_context(source_pix_fmt, source_color, options)?;
        }

        // Reserve the SIMD tail without zeroing a full frame before swscale fills it.
        let capacity = self.frame_data_len + SWS_DST_PADDING;
        rgba_dst.reserve(capacity.saturating_sub(rgba_dst.len()));

        if self.convert_bt709_422(source_frame, rgba_dst)? {
            return Ok(());
        }

        // sws_scale reads four plane pointers even for packed RGBA.
        let mut planes = [ptr::null_mut(); 4];
        planes[0] = rgba_dst.as_mut_ptr();
        let ret = sws_scale(
            self.sws_ctx,
            (*source_frame).data.as_ptr().cast::<*const u8>(),
            (*source_frame).linesize.as_ptr(),
            0,
            self.video_stream_info.height,
            planes.as_ptr(),
            self.linesize.as_ptr(),
        );

        if ret != self.height {
            return Err(FFramesMediaError::LibAVAudioDecodingError((
                ret,
                format!(
                    "Expected {} output rows from sws_scale, got {ret}",
                    self.height
                ),
            )));
        }
        // SAFETY: sws_scale initialized every RGBA row with width * 4 stride.
        // The tail padding lies inside the allocation but outside the image.
        unsafe { rgba_dst.set_len(self.frame_data_len) };

        Ok(())
    }
}

/// Selects the decode path without changing encoder or presentation settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DecodeMode {
    /// Hardware accelerators explicitly enabled by this project.
    #[default]
    Configured,
    /// Also try the platform accelerator included with the native studio.
    Preview,
    /// Use the codec's software implementation.
    Software,
    /// Like `Configured`, for a render that draws the frames on the GPU of the Vulkan device
    /// it shares with its decoders and encoder (feature `vulkan`, see
    /// `shared_vulkan_device`): Vulkan decoders open that
    /// device instead of one of their own. Without the feature this is `Configured`.
    GpuFrames {
        /// Maximum number of frames the render pipeline can hold at once.
        max_frames: usize,
    },
}

/// The decoder that reads the alpha of a transparent VP8 or VP9 `WebM`. The decoders of
/// `FFmpeg` itself and hardware decoders skip it.
unsafe fn webm_alpha_decoder(stream: *const AVStream) -> Option<&'static CStr> {
    let name = match unsafe { (*(*stream).codecpar).codec_id } {
        AVCodecID::AV_CODEC_ID_VP8 => c"libvpx",
        AVCodecID::AV_CODEC_ID_VP9 => c"libvpx-vp9",
        _ => return None,
    };
    let tag = unsafe { av_dict_get((*stream).metadata, c"alpha_mode".as_ptr(), ptr::null(), 0) };
    (!tag.is_null() && unsafe { CStr::from_ptr((*tag).value) } == c"1").then_some(name)
}

#[derive(Debug)]
pub struct FFmpegDecoder {
    pub current_loop: i64,
    hw_frame: *mut AVFrame,
    map_videotoolbox: bool,
    /// Frames are received here and moved into the target frame, so the newest decoded frame
    /// survives `avcodec_receive_frame` returning EOF (which unrefs the frame it is given).
    recv_frame: *mut AVFrame,
    frame_buf: Arc<FFmpegFrameBuf>,
    fmt_ctx: *mut AVFormatContext,
    video_stream_info: VideoStreamInfo,
    /// The path until the decoder warned about colors it does not convert.
    pending_color_warning: Option<PathBuf>,
    codec_ctx: *mut AVCodecContext,
    pkt: *mut AVPacket,
    /// Offsets are counted in this time base: `speed / target_fps` seconds per offset.
    custom_time_base: AVRational,
    target_fps: i32,
    /// The stream position of the previous decode or seek, in the stream's time base.
    last_pts: Option<i64>,
    /// A null packet has been sent; receive delayed frames until decoder EOF.
    draining: bool,
    /// The target frame holds a frame decoded since the last seek.
    has_decoded_frame: bool,
    /// No packet of the stream was read since the last seek.
    awaiting_seek_packet: bool,
    /// Frames received since the last seek, oldest first, at most `recent_capacity`.
    /// Workers that request frames out of order take one of these instead of seeking back.
    recent: VecDeque<*mut AVFrame>,
    recent_capacity: usize,
    seeks: u64,
}

/// Frames the preview keeps for out-of-order requests, see `FFmpegDecoder::recent`.
const RECENT_FRAMES: usize = 8;

unsafe impl Send for FFmpegDecoder {}
unsafe impl Sync for FFmpegDecoder {}

#[derive(Debug)]
struct ScaledFrameImage {
    pts: i64,
    options: Option<FrameConvertOptions>,
    image: Arc<PreloadedImageData>,
}

/// Evicted images kept for buffer reuse, see `ConvertedFrames::retired`.
const MAX_RETIRED_IMAGES: usize = 8;

#[derive(Debug)]
struct ConvertedFrames {
    scaler: SwsScaler,
    images: VecDeque<ScaledFrameImage>,
    /// Images evicted from the ring that a scene tree or a renderer still holds. Their
    /// pixel buffers are reused once the last holder drops them, so playback does not
    /// allocate a frame-sized buffer per frame.
    retired: Vec<Arc<PreloadedImageData>>,
}

impl ConvertedFrames {
    /// A pixel buffer no other holder can see, from the ring or the retired images.
    fn free_pixels(&mut self) -> Vec<u8> {
        if self.images.len() == self.images.capacity()
            && let Some(evicted) = self.images.pop_front()
        {
            if self.retired.len() == MAX_RETIRED_IMAGES {
                self.retired.remove(0);
            }
            self.retired.push(evicted.image);
        }
        let Some(free) = self
            .retired
            .iter()
            .position(|image| Arc::strong_count(image) == 1)
        else {
            return Vec::new();
        };
        Arc::try_unwrap(self.retired.swap_remove(free))
            .map_or_default(|image| image.data.into_owned())
    }
}

#[derive(Debug)]
pub struct FFmpegFrameBuf {
    resource_name: Arc<str>,
    latest_av_frame: *mut AVFrame,
    video_stream_info: VideoStreamInfo,
    converted: Arc<Mutex<ConvertedFrames>>,
    /// Shared by the decoder cursor and the frames retained from its pool.
    gpu_frames: Option<GpuFrames>,
}

impl Drop for FFmpegFrameBuf {
    fn drop(&mut self) {
        unsafe { av_frame_free(&raw mut self.latest_av_frame) };
    }
}

pub(crate) fn premultiply_alpha(pixels: &mut [u8]) {
    // Two independent 16-bit lanes. LLVM vectorizes the packed arithmetic
    // across pixels. For x = channel * alpha, (x + 127) / 255 equals
    // (t + (t >> 8)) >> 8 with t = x + 128. Neither lane can overflow.
    const LANES: u32 = 0x00ff_00ff;
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let rgba = u32::from_le_bytes(*pixel);
        let alpha = rgba >> 24;
        let scale = |channels: u32| {
            let t = channels * alpha + 0x0080_0080;
            ((t + ((t >> 8) & LANES)) >> 8) & LANES
        };
        let rb = scale(rgba & LANES);
        let green = scale((rgba >> 8) & 255);
        *pixel = (rb | (green << 8) | (alpha << 24)).to_le_bytes();
    }
}

// The decoder owns writes to the AVFrame. Its unsafe readers require that it
// stays unchanged while they run. The conversion ring and scaler share a lock.
unsafe impl Send for FFmpegFrameBuf {}
unsafe impl Sync for FFmpegFrameBuf {}

impl FFmpegFrameBuf {
    unsafe fn new(
        resource_name: String,
        video_stream_info: VideoStreamInfo,
        buf_size: usize,
        gpu_frames: Option<GpuFrames>,
    ) -> Result<Self> {
        unsafe {
            let av_frame = av_frame_alloc();
            if av_frame.is_null() {
                return Err(FFramesMediaError::LibAVAllocationError("frame"));
            }

            let sws_ctx = SwsScaler::new(video_stream_info);
            Ok(FFmpegFrameBuf {
                video_stream_info,
                latest_av_frame: av_frame,
                gpu_frames,
                resource_name: resource_name.into(),
                converted: Arc::new(Mutex::new(ConvertedFrames {
                    scaler: sws_ctx,
                    images: VecDeque::with_capacity(buf_size.max(1)),
                    retired: Vec::with_capacity(MAX_RETIRED_IMAGES),
                })),
            })
        }
    }

    pub fn get_stream_width(&self) -> u32 {
        self.video_stream_info.display_width as u32
    }

    pub fn get_stream_height(&self) -> u32 {
        self.video_stream_info.display_height as u32
    }

    /// The color tags of a [retained frame](FFmpegDecoder::retained_frame), or of the stream.
    pub fn get_source_color(&self) -> VideoColorInfo {
        self.video_stream_info.color_info()
    }

    pub fn get_width(&self) -> u32 {
        self.converted.lock().unwrap().scaler.width as u32
    }

    pub fn get_height(&self) -> u32 {
        self.converted.lock().unwrap().scaler.height as u32
    }

    /// Converts the current frame to an immutable, premultiplied RGBA image.
    /// # Safety
    /// The decoder must not replace the underlying `AVFrame` during conversion.
    pub unsafe fn convert_last_decoded_frame_into_svg_image(
        &self,
        options: Option<&FrameConvertOptions>,
    ) -> Result<Arc<PreloadedImageData>> {
        let pts = unsafe { (*self.latest_av_frame).pts };
        let options = options.copied();
        let mut converted = self.converted.lock().unwrap();
        if let Some(last) = converted.images.back()
            && last.pts == pts
            && last.options == options
        {
            return Ok(Arc::clone(&last.image));
        }

        let mut pixels = converted.free_pixels();
        let scaler = &mut converted.scaler;
        // A frame that stayed on the GPU is downloaded first.
        let downloaded = unsafe { download_gpu_frame(self.latest_av_frame)? };
        let source = downloaded.as_ref().map_or(self.latest_av_frame, |f| f.0);
        unsafe { scaler.convert(options, source, &mut pixels)? };
        if scaler.source_has_alpha {
            // FFmpeg 9.1 and later read it from the graphics mode of QuickTime files.
            #[cfg(not(fframes_docsrs))]
            let premultiplied =
                unsafe { (*source).alpha_mode == AVAlphaMode::AVALPHA_MODE_PREMULTIPLIED };
            // The FFmpeg headers of docs.rs are older than `alpha_mode`.
            #[cfg(fframes_docsrs)]
            let premultiplied = false;
            if premultiplied {
                // Scaling can leave a color above its alpha, which the renderer does not allow.
                for [r, g, b, a] in pixels.as_chunks_mut::<4>().0 {
                    *r = (*r).min(*a);
                    *g = (*g).min(*a);
                    *b = (*b).min(*a);
                }
            } else {
                premultiply_alpha(&mut pixels);
            }
        }
        let image = Arc::new(PreloadedImageData {
            id: encode_video_resource(&self.resource_name, pts),
            width: scaler.width as u32,
            height: scaler.height as u32,
            data: Cow::Owned(pixels),
        });
        converted.images.push_back(ScaledFrameImage {
            pts,
            options,
            image: Arc::clone(&image),
        });
        Ok(image)
    }

    pub(crate) fn latest_frame_ptr(&self) -> *mut AVFrame {
        self.latest_av_frame
    }

    /// The latest frame as a [`GpuVideoFrame`] when it is a Vulkan frame the decoder kept on
    /// the GPU, `None` when it is in memory. `options` are the conversion the pixels would
    /// get ([`GpuVideoFrame::pixels`]).
    pub fn gpu_frame(&self, options: Option<&FrameConvertOptions>) -> Option<GpuVideoFrame> {
        let info = &self.video_stream_info;
        let frame = unsafe {
            if self.latest_av_frame.is_null()
                || (*self.latest_av_frame).format != AVPixelFormat::AV_PIX_FMT_VULKAN as i32
            {
                return None;
            }
            let frame = av_frame_clone(self.latest_av_frame);
            if frame.is_null() {
                return None;
            }
            frame
        };
        let info = unsafe { info.with_frame_color(frame) };
        let colors = (
            source_matrix(info.color_space, info.width, info.height),
            info.color_range,
        );
        let display = options.map_or(
            (info.display_width as u32, info.display_height as u32),
            |options| (options.resize.width, options.resize.height),
        );
        Some(GpuVideoFrame::new(
            FFmpegFrameBuf {
                resource_name: Arc::clone(&self.resource_name),
                latest_av_frame: frame,
                video_stream_info: self.video_stream_info,
                converted: Arc::clone(&self.converted),
                gpu_frames: self.gpu_frames.clone(),
            },
            options.copied(),
            (info.width as u32, info.height as u32),
            display,
            colors,
        ))
    }

    /// Returns the timestamp of the frame in the native frame timebase
    /// # Safety
    /// This is a libav based function which involves C ffi cals
    pub unsafe fn get_pts(&self) -> i64 {
        unsafe { (*self.latest_av_frame).pts }
    }

    /// Returns the timestamp of the frame in seconds
    /// # Safety
    /// This is a libav based function which involves C ffi cals
    pub unsafe fn timestamp_seconds(&self) -> f32 {
        unsafe {
            let timestamp =
                (*self.latest_av_frame).pts as f64 * av_q2d(self.video_stream_info.time_base);

            timestamp as f32
        }
    }

    /// Returns the duration of the stream in frames
    /// # Safety
    /// This is a libav based function which involves C ffi cals
    pub unsafe fn get_stream_duration_in_frames(&self) -> f32 {
        unsafe {
            let fps =
                self.video_stream_info.duration as f64 * av_q2d(self.video_stream_info.time_base);

            fps as f32
        }
    }

    /// The average frames per second of the stream, 0 if it is unknown. The frames of a
    /// variable-rate stream are not evenly spaced, see [`Self::timestamp_seconds`].
    pub fn get_stream_fps(&self) -> f32 {
        self.video_stream_info.frame_rate.num as f32 / self.video_stream_info.frame_rate.den as f32
    }
}

/// The video stream to show, or a negative libav error. `av_find_best_stream` can pick the
/// chapter thumbnails of a `QuickTime` file: like cover art, libav marks them as attached
/// pictures, but they can be the default track. Another video wins over them.
///
/// # Safety
/// `ctx` must be an open input after `avformat_find_stream_info`.
pub(crate) unsafe fn best_video_stream(ctx: *mut AVFormatContext) -> i32 {
    unsafe {
        let video = AVMediaType::AVMEDIA_TYPE_VIDEO;
        let best = av_find_best_stream(ctx, video, -1, -1, ptr::null_mut(), 0);
        if best < 0 {
            return best;
        }
        let streams = std::slice::from_raw_parts((*ctx).streams, (*ctx).nb_streams as usize);
        if (*streams[best as usize]).disposition & AV_DISPOSITION_ATTACHED_PIC == 0 {
            return best;
        }
        streams
            .iter()
            .map(|&stream| &*stream)
            .filter(|stream| {
                stream.disposition & AV_DISPOSITION_ATTACHED_PIC == 0
                    && (*stream.codecpar).codec_type == video
                    && !avcodec_find_decoder((*stream.codecpar).codec_id).is_null()
            })
            .min_by_key(|stream| stream.disposition & AV_DISPOSITION_DEFAULT == 0)
            .map_or(best, |stream| stream.index)
    }
}

impl FFmpegDecoder {
    /// Live view of this decoder's cursor. Use [`Self::retained_frame`] for a frame
    /// that will outlive the next decode or seek.
    pub fn get_raw_frame(&self) -> Arc<FFmpegFrameBuf> {
        Arc::clone(&self.frame_buf)
    }

    /// Retains the decoded planes so this frame can be read after the decoder advances
    /// or seeks. `FFmpeg` clones the frame header and reference-counts the pixel buffers.
    pub fn retained_frame(&self) -> Result<Arc<FFmpegFrameBuf>> {
        let frame = &self.frame_buf;
        let latest_av_frame = unsafe { av_frame_clone(frame.latest_av_frame) };
        if latest_av_frame.is_null() {
            return Err(FFramesMediaError::LibAVAllocationError("frame"));
        }
        let on_gpu =
            unsafe { (*latest_av_frame).format } == AVPixelFormat::AV_PIX_FMT_VULKAN as i32;
        Ok(Arc::new(FFmpegFrameBuf {
            latest_av_frame,
            resource_name: Arc::clone(&frame.resource_name),
            video_stream_info: unsafe { self.video_stream_info.with_frame_color(latest_av_frame) },
            converted: Arc::clone(&frame.converted),
            gpu_frames: frame.gpu_frames.as_ref().filter(|_| on_gpu).cloned(),
        }))
    }

    pub fn get_decoded_image_in_buf(&self, pts: i64) -> Option<Arc<PreloadedImageData>> {
        self.frame_buf
            .converted
            .lock()
            .unwrap()
            .images
            .iter()
            .rev()
            .find(|slot| slot.pts == pts)
            .map(|slot| Arc::clone(&slot.image))
    }

    /// Plays the stream `speed` times faster: offset `n` shows the frame at
    /// `n * speed / target_fps` seconds of the stream.
    pub fn with_playback_speed(mut self, speed: PlaybackSpeed) -> Self {
        self.custom_time_base = AVRational {
            num: speed.thousandths(),
            den: self.target_fps * PlaybackSpeed::SCALE,
        };
        self.last_pts = None;
        self.current_loop = 0;
        self
    }

    /// The stream position of the offset, in the stream's time base.
    fn offset_pts(&self, offset: i64) -> i64 {
        unsafe {
            av_rescale_q(
                offset,
                self.custom_time_base,
                self.video_stream_info.time_base,
            )
        }
    }

    /// The exact stream duration, in the stream's time base. `None` if it is unknown.
    fn stream_duration(&self) -> Option<i64> {
        let duration = self.video_stream_info.duration;
        (duration > 0).then_some(duration)
    }

    /// Creates a new decoder for the video file at the specified path
    /// # Safety
    /// Generally safe but uses libav functions
    pub unsafe fn new(path: &Path, target_fps: usize, buffer_size: usize) -> Result<Self> {
        unsafe { Self::new_with_mode(path, target_fps, buffer_size, DecodeMode::Configured) }
    }

    // The caller owns the returned context and must close it with avformat_close_input.
    unsafe fn open_video_input(path: &Path) -> Result<(*mut AVFormatContext, i32)> {
        crate::libav_log::install();
        unsafe {
            // libavformat expects UTF-8 paths on every platform (it converts them to
            // wide strings itself on Windows), so raw OS bytes are not portable here.
            let full_path_cstr = CString::new(path.to_string_lossy().as_ref())?;

            let mut fmt_ctx: *mut AVFormatContext = ptr::null_mut();
            let ret = avformat_open_input(
                &raw mut fmt_ctx,
                full_path_cstr.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
            );

            if ret < 0 {
                if !fmt_ctx.is_null() {
                    avformat_close_input(&raw mut fmt_ctx);
                }
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    ret,
                    "Could not open input file".to_string(),
                )));
            }

            let ret = avformat_find_stream_info(fmt_ctx, ptr::null_mut());
            if ret < 0 {
                avformat_close_input(&raw mut fmt_ctx);
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    ret,
                    "Could not find stream information".to_string(),
                )));
            }

            let ret = best_video_stream(fmt_ctx);
            if ret < 0 {
                avformat_close_input(&raw mut fmt_ctx);
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    ret,
                    "Could not find video stream info".to_string(),
                )));
            }
            Ok((fmt_ctx, ret))
        }
    }

    /// Read the video track's duration in seconds without creating a decoder.
    /// Returns an error if the file has no video stream or its duration is unknown.
    pub fn probe_duration(path: &Path) -> Result<f64> {
        // SAFETY: open_video_input returns a live input and a valid video stream
        // index. Copy the duration before closing the input and its streams.
        unsafe {
            let (mut fmt_ctx, index) = Self::open_video_input(path)?;
            let stream = *(*fmt_ctx).streams.add(index as usize);
            let seconds = stream_duration(fmt_ctx, stream) as f64 * av_q2d((*stream).time_base);
            avformat_close_input(&raw mut fmt_ctx);
            if !seconds.is_finite() || seconds <= 0.0 {
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    AVERROR_INVALIDDATA,
                    format!("Unknown video duration for {}", path.display()),
                )));
            }
            Ok(seconds)
        }
    }

    /// Opens a decoder using the requested hardware policy.
    /// # Safety
    /// Has the same libav initialization requirements as [`Self::new`].
    pub unsafe fn new_with_mode(
        path: &Path,
        target_fps: usize,
        buffer_size: usize,
        mode: DecodeMode,
    ) -> Result<Self> {
        unsafe {
            let filename = path
                .file_name()
                .ok_or_else(|| FFramesMediaError::MediaDirectoryProvided)?;
            let (mut fmt_ctx, video_stream_idx) = Self::open_video_input(path)?;
            let (mut codec_ctx, video_stream_info, gpu_frames) =
                Self::open_codec_context(fmt_ctx, video_stream_idx, mode)
                    .inspect_err(|_| avformat_close_input(&raw mut fmt_ctx))?;
            let frame_buf = FFmpegFrameBuf::new(
                filename.to_string_lossy().into_owned(),
                video_stream_info,
                buffer_size,
                gpu_frames,
            )
            .inspect_err(|_| {
                avcodec_free_context(&raw mut codec_ctx);
                avformat_close_input(&raw mut fmt_ctx);
            })?;

            let custom_time_base = AVRational {
                num: 1,
                den: target_fps as i32,
            };

            let mut decoder = Self {
                codec_ctx,
                fmt_ctx,
                pkt: ptr::null_mut(),
                hw_frame: ptr::null_mut(),
                map_videotoolbox: cfg!(target_os = "macos") && mode == DecodeMode::Preview,
                recv_frame: ptr::null_mut(),
                frame_buf: Arc::new(frame_buf),
                video_stream_info,
                pending_color_warning: Some(path.to_owned()),
                custom_time_base,
                target_fps: target_fps as i32,
                current_loop: 0,
                last_pts: None,
                draining: false,
                has_decoded_frame: false,
                awaiting_seek_packet: false,
                recent: VecDeque::new(),
                // Export workers own their decoders and read in order.
                recent_capacity: if matches!(
                    mode,
                    DecodeMode::Configured | DecodeMode::GpuFrames { .. }
                ) {
                    0
                } else {
                    RECENT_FRAMES
                },
                seeks: 0,
            };

            decoder.pkt = av_packet_alloc();
            if decoder.pkt.is_null() {
                return Err(FFramesMediaError::LibAVAllocationError("packet"));
            }
            decoder.recv_frame = av_frame_alloc();
            if decoder.recv_frame.is_null() {
                return Err(FFramesMediaError::LibAVAllocationError("av_frame"));
            }
            if video_stream_info.hw_pix_fmt.is_some() {
                decoder.hw_frame = av_frame_alloc();
                if decoder.hw_frame.is_null() {
                    return Err(FFramesMediaError::LibAVAllocationError("av_frame"));
                }
            }
            Ok(decoder)
        }
    }

    unsafe fn open_codec_context(
        fmt_ctx: *mut AVFormatContext,
        video_stream_idx: i32,
        mut mode: DecodeMode,
    ) -> Result<(*mut AVCodecContext, VideoStreamInfo, Option<GpuFrames>)> {
        unsafe {
            let stream = *(*fmt_ctx).streams.offset(video_stream_idx as isize);
            let mut dec = avcodec_find_decoder((*(*stream).codecpar).codec_id);
            if let Some(name) = webm_alpha_decoder(stream) {
                let libvpx = avcodec_find_decoder_by_name(name.as_ptr());
                if libvpx.is_null() {
                    let file = CStr::from_ptr((*fmt_ctx).url).to_string_lossy();
                    crate::log::warn!(
                        "{file} is shown without its transparency: this FFmpeg has no libvpx \
                         (feature `vpx`)"
                    );
                } else {
                    dec = libvpx;
                    mode = DecodeMode::Software;
                }
            }

            if dec.is_null() {
                return Err(missing_video_decoder(fmt_ctx, stream));
            }

            let mut video_dec_ctx = avcodec_alloc_context3(dec);
            if video_dec_ctx.is_null() {
                return Err(FFramesMediaError::LibAVAllocationError("avcodec_context"));
            }

            let ret = avcodec_parameters_to_context(video_dec_ctx, (*stream).codecpar);
            if ret < 0 {
                avcodec_free_context(&raw mut video_dec_ctx);
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    ret,
                    "Failed to copy video codec parameters to decoder context".to_string(),
                )));
            }

            // Prefer the shared device only for streams that can produce
            // drawable NV12. The actual frame still has to pass the runtime checks.
            let aspect = sample_aspect_ratio(
                (*stream).sample_aspect_ratio,
                (*video_dec_ctx).sample_aspect_ratio,
            );
            let mut gpu_frames = if let DecodeMode::GpuFrames { max_frames } = mode
                && cfg!(feature = "vulkan")
                && gpu_frame_candidate((*video_dec_ctx).pix_fmt, aspect)
            {
                GpuFrames::reserve_nv12((*video_dec_ctx).width, (*video_dec_ctx).height, max_frames)
            } else {
                None
            };
            let hw_pix_fmt = find_hw_acceleration_for_codec(
                &mut (*video_dec_ctx).hw_device_ctx,
                dec,
                mode,
                gpu_frames.is_some(),
            );
            if hw_pix_fmt != Some(AVPixelFormat::AV_PIX_FMT_VULKAN) {
                gpu_frames = None;
            }
            if let Some(hw_pix_fmt) = hw_pix_fmt {
                (*video_dec_ctx).opaque = hw_pix_fmt as i32 as *mut c_void;
                (*video_dec_ctx).get_format = Some(get_hw_format);
            }

            let ret = avcodec_open2(video_dec_ctx, dec, ptr::null_mut());
            if ret < 0 {
                avcodec_free_context(&raw mut video_dec_ctx);
                return Err(FFramesMediaError::LibAVVideoDecodingError((
                    ret,
                    "Failed to open video codec".to_string(),
                )));
            }

            let (width, height) = ((*video_dec_ctx).width, (*video_dec_ctx).height);
            let (transfer, primaries, color_space, color_range) = color_tags(
                &raw const (*video_dec_ctx).color_trc,
                &raw const (*video_dec_ctx).color_primaries,
                &raw const (*video_dec_ctx).colorspace,
                &raw const (*video_dec_ctx).color_range,
            );
            let (display_width, display_height) = match sample_aspect_ratio(
                (*stream).sample_aspect_ratio,
                (*video_dec_ctx).sample_aspect_ratio,
            ) {
                Some(AVRational { num, den }) => {
                    let ratio = f64::from(num) / f64::from(den);
                    (
                        (f64::from(width) * ratio.max(1.0)).round() as i32,
                        (f64::from(height) / ratio.min(1.0)).round() as i32,
                    )
                }
                None => (width, height),
            };
            Ok((
                video_dec_ctx,
                VideoStreamInfo {
                    hw_pix_fmt,
                    stream_index: video_stream_idx,
                    width,
                    height,
                    display_width,
                    display_height,
                    color_space,
                    primaries,
                    transfer,
                    color_range,
                    time_base: (*stream).time_base,
                    duration: stream_duration(fmt_ctx, stream),
                    // The base rate of a variable-rate stream can be far above its average.
                    frame_rate: [(*stream).avg_frame_rate, (*stream).r_frame_rate]
                        .into_iter()
                        .find(|rate| rate.num > 0 && rate.den > 0)
                        .unwrap_or(AVRational { num: 0, den: 1 }),
                },
                gpu_frames,
            ))
        }
    }

    /// Seeks to the specified offset in the video stream (to the nearest keyframe)
    /// # Safety
    /// Generally safe but uses libav functions
    pub unsafe fn seek_to_offset(&mut self, offset: i64) -> Result<()> {
        unsafe { self.seek_to_pts(self.offset_pts(offset)) }
    }

    unsafe fn seek_to_pts(&mut self, timestamp: i64) -> Result<()> {
        unsafe {
            let ret = av_seek_frame(
                self.fmt_ctx,
                self.video_stream_info.stream_index,
                timestamp,
                AVSEEK_FLAG_BACKWARD,
            );

            if ret < 0 {
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Error seeking to offset".to_string(),
                )));
            }

            (*self.frame_buf.latest_av_frame).pts = -1;
            avcodec_flush_buffers(self.codec_ctx);
            self.last_pts = Some(timestamp);
            self.draining = false;
            self.has_decoded_frame = false;
            self.awaiting_seek_packet = true;
            self.seeks += 1;
            self.forget_recent();
            av_packet_unref(self.pkt);

            Ok(())
        }
    }

    /// Where to seek instead when the packet a seek landed on is a keyframe shown after
    /// the target. MOV indexes packets by decode time, and the B-frames of an open GOP
    /// that are shown before its keyframe need references from the previous GOP.
    unsafe fn open_gop_preroll(&self, target_pts: i64) -> Option<i64> {
        let packet = unsafe { &*self.pkt };
        let open_gop = packet.pts > target_pts
            && packet.dts != AV_NOPTS_VALUE
            && packet.dts <= target_pts
            && packet.flags & (AV_PKT_FLAG_KEY | AV_PKT_FLAG_DISCARD) == AV_PKT_FLAG_KEY
            && matches!(
                unsafe { (*self.codec_ctx).codec_id },
                AVCodecID::AV_CODEC_ID_H264 | AVCodecID::AV_CODEC_ID_HEVC
            )
            && unsafe { (*self.fmt_ctx).iformat == av_find_input_format(c"mov".as_ptr()) };
        open_gop.then(|| (packet.dts - 1).max(0))
    }

    /// How many times the decoder repositioned the stream.
    pub fn seeks(&self) -> u64 {
        self.seeks
    }

    /// Keeps a reference to the frame that was just received.
    unsafe fn remember(&mut self, frame: *mut AVFrame) {
        if self.recent_capacity == 0 {
            return;
        }
        let clone = unsafe { av_frame_clone(frame) };
        if clone.is_null() {
            return;
        }
        if self.recent.len() == self.recent_capacity
            && let Some(mut oldest) = self.recent.pop_front()
        {
            unsafe { av_frame_free(&raw mut oldest) };
        }
        self.recent.push_back(clone);
    }

    fn forget_recent(&mut self) {
        for mut frame in self.recent.drain(..) {
            unsafe { av_frame_free(&raw mut frame) };
        }
    }

    /// The frame the stream shows at `target_pts`, if the recent frames cover it. They
    /// are consecutive, so the first one at or after the target is the right one.
    fn recent_frame(&self, target_pts: i64) -> Option<*mut AVFrame> {
        let covered = self
            .recent
            .front()
            .is_some_and(|&oldest| unsafe { (*oldest).pts } <= target_pts);
        if !covered {
            return None;
        }
        self.recent
            .iter()
            .copied()
            .find(|&frame| unsafe { (*frame).pts } >= target_pts)
    }

    /// Shows a frame of `recent`. The position in the stream stays.
    unsafe fn show_recent(&mut self, frame: *mut AVFrame) -> Result<()> {
        unsafe {
            av_frame_unref(self.frame_buf.latest_av_frame);
            let ret = av_frame_ref(self.frame_buf.latest_av_frame, frame);
            if ret < 0 {
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Error reusing a decoded frame".to_string(),
                )));
            }
            Ok(())
        }
    }

    /// Decodes the frame at the offset of the video played in a loop. The position in
    /// the loop comes from the exact stream duration, so loops at a fractional speed
    /// do not drift and do not end early.
    /// # Safety
    /// Generally safe but uses libav functions
    pub unsafe fn decode_looping(&mut self, offset: i64) -> Result<bool> {
        unsafe {
            let pts = self.offset_pts(offset);
            // An unknown duration can't be looped over (and would divide by zero below).
            let Some(duration) = self.stream_duration() else {
                return self.decode_up_to_pts(pts);
            };

            let loop_index = pts.div_euclid(duration);
            let pts = pts.rem_euclid(duration);
            if loop_index != self.current_loop {
                self.current_loop = loop_index;
                self.seek_to_pts(pts)?;
            }

            if self.decode_up_to_pts(pts)? {
                return Ok(true);
            }

            // The frames end before the stream's duration: start the next loop.
            self.current_loop += 1;
            self.seek_to_pts(0)?;
            self.decode_up_to_pts(0)
        }
    }

    /// Whether `frame` (a frame of the hardware pool) stays on the GPU: the decoder keeps
    /// frames there ([`DecodeMode::GpuFrames`]), has room for one more, and the frame is
    /// one a rendering backend can draw from the GPU, see [`gpu_frame_is_drawable`].
    unsafe fn keeps_on_gpu(&self, frame: *mut AVFrame) -> bool {
        let Some(gpu_frames) = &self.frame_buf.gpu_frames else {
            return false;
        };
        if !gpu_frames.has_room() {
            return false;
        }
        unsafe {
            let info = &self.video_stream_info;
            let size = ((*frame).width, (*frame).height);
            // Checked for every frame: a change of resolution also replaces the pool.
            size == (info.width, info.height)
                && size == (info.display_width, info.display_height)
                && gpu_pool_is_drawable(frame)
                && gpu_frame_is_drawable(frame)
        }
    }

    /// If we are actually using hardware accelerated frames it is required to correctly
    /// move the data from the hardware surface to the software frame
    unsafe fn transfer_hardware_surface_data(&mut self, target_frame: *mut AVFrame) -> Result<()> {
        match self.video_stream_info.hw_pix_fmt {
            Some(hw_pix_fmt) if hw_pix_fmt as i32 == (*target_frame).format => {
                // A retained frame can still own the last transfer's software planes.
                let output = self.frame_buf.latest_av_frame;
                if self.keeps_on_gpu(target_frame) {
                    // The frame stays in the pool: the output holds a reference to it.
                    av_frame_unref(output);
                    let ret = av_frame_ref(output, target_frame);
                    if ret < 0 {
                        return Err(FFramesMediaError::LibAVAudioDecodingError((
                            ret,
                            "Error retaining the hardware frame".to_string(),
                        )));
                    }
                    return Ok(());
                }
                if self.map_videotoolbox && hw_pix_fmt == AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX {
                    // FFmpeg holds a read lock on the CVPixelBuffer until the last
                    // mapped frame reference drops. swscale can read its planes directly.
                    av_frame_unref(output);
                    if av_hwframe_map(output, target_frame, AV_HWFRAME_MAP_READ as i32) == 0 {
                        return Ok(());
                    }
                    av_frame_unref(output);
                    self.map_videotoolbox = false;
                }
                // copy_props appends side data and merges dictionaries. Retire those
                // along with the pixels if this destination already has frame metadata.
                if (!(*output).buf[0].is_null() && av_frame_is_writable(output) == 0)
                    || (*output).width != (*target_frame).width
                    || (*output).height != (*target_frame).height
                    || (*output).format == hw_pix_fmt as i32
                    || (*output).nb_side_data != 0
                    || !(*output).metadata.is_null()
                {
                    av_frame_unref(output);
                }
                if (*self.frame_buf.latest_av_frame).format
                    == (AVPixelFormat::AV_PIX_FMT_NONE as i32)
                {
                    // if the target pix fmt is not initialized we are negotiating the format
                    // to get the fastest conversion into the target fframes format (RGBA)
                    if let Some(best_hw_out_format) = find_hw_out_source_format(target_frame) {
                        (*self.frame_buf.latest_av_frame).format = best_hw_out_format as i32;
                    }
                }

                // Decoding uses its own command pool. Downloads share one per
                // frames context, even for different images. When retention is
                // full, serialize this download with the retained frames' pixels()
                // using the same per-decoder lock as download_gpu_frame.
                let ret = {
                    let _transfer = self.frame_buf.gpu_frames.as_ref().map(|_| {
                        self.frame_buf
                            .converted
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                    });
                    av_hwframe_transfer_data(output, target_frame, 0)
                };

                if ret < 0 {
                    return Err(FFramesMediaError::LibAVAudioDecodingError((
                        ret,
                        "Error transferring data from GPU surface".to_string(),
                    )));
                }

                let ret = av_frame_copy_props(output, target_frame);
                if ret < 0 {
                    return Err(FFramesMediaError::LibAVAudioDecodingError((
                        ret,
                        "Error copying hardware frame properties".to_string(),
                    )));
                }
            }
            // The decoder fell back to software decoding: the frame it returned already
            // holds the pixels. Keep a reference in the target too, since EOF may need
            // to present it again when the output frame rate exceeds the clip's rate.
            _ if target_frame != self.frame_buf.latest_av_frame => {
                av_frame_unref(self.frame_buf.latest_av_frame);
                let ret = av_frame_ref(self.frame_buf.latest_av_frame, target_frame);
                if ret < 0 {
                    return Err(FFramesMediaError::LibAVAudioDecodingError((
                        ret,
                        "Error retaining software decoded frame".to_string(),
                    )));
                }
            }
            _ => (),
        }

        Ok(())
    }

    /// Decodes the video stream up to the specified offset
    /// # Safety
    /// Generally safe but uses libav functions
    pub unsafe fn decode_up_to(&mut self, offset: i64) -> Result<bool> {
        unsafe { self.decode_up_to_pts(self.offset_pts(offset)) }
    }

    /// Decodes the frame at `seconds` of the stream, independent of the target fps and
    /// the playback speed. The time is rounded to the nearest tick of the stream's clock
    /// first, so a time like `19.2` shows the frame at 19.2 s and not the frame after it.
    /// # Safety
    /// Generally safe but uses libav functions
    pub unsafe fn decode_at_seconds(&mut self, seconds: f64) -> Result<bool> {
        let time_base = self.video_stream_info.time_base;
        let ticks_per_second = f64::from(time_base.den) / f64::from(time_base.num);
        let pts = crate::video_types::video_frame_tick(seconds.max(0.0), ticks_per_second) as i64;
        unsafe { self.decode_up_to_pts(pts) }
    }

    /// [`Self::decode_at_seconds`] for a part of the stream from `loop_start` to its end
    /// that plays again after the end: `seconds` past the end wrap to `loop_start`.
    /// # Safety
    /// Generally safe but uses libav functions
    pub unsafe fn decode_at_seconds_looping(
        &mut self,
        seconds: f64,
        loop_start: f64,
    ) -> Result<bool> {
        unsafe {
            // An unknown duration can't be looped over.
            let Some(duration) = self.stream_duration() else {
                return self.decode_at_seconds(seconds);
            };
            let length = duration as f64 * av_q2d(self.video_stream_info.time_base) - loop_start;
            if length <= 0.0 {
                return self.decode_at_seconds(seconds);
            }

            let seconds = loop_start + (seconds - loop_start).rem_euclid(length);
            if self.decode_at_seconds(seconds)? {
                return Ok(true);
            }
            // The frames end before the stream's duration: start the next loop.
            self.decode_at_seconds(loop_start)
        }
    }

    unsafe fn decode_up_to_pts(&mut self, target_pts: i64) -> Result<bool> {
        unsafe {
            if (*self.frame_buf.latest_av_frame).pts == target_pts {
                return Ok(true);
            }
            // A recent frame leaves the stream position alone, so the worker that
            // reads in order continues without a seek.
            if let Some(frame) = self.recent_frame(target_pts) {
                self.show_recent(frame)?;
                return Ok(true);
            }

            // Going back needs a seek, otherwise the newer frame that was already decoded
            // would be returned. Far jumps forward (more than 2 seconds of the stream) seek
            // to the closest keyframe instead of decoding every frame in between (frames can
            // be requested out of order by parallel renderers). A new decoder is at the start.
            let seek_ahead = av_rescale_q(
                2,
                AVRational { num: 1, den: 1 },
                self.video_stream_info.time_base,
            );
            let last_pts = self.last_pts.unwrap_or(0);
            if target_pts < last_pts || target_pts - last_pts > seek_ahead {
                self.seek_to_pts(target_pts)?;
            }
            self.last_pts = Some(target_pts);

            if (*self.frame_buf.latest_av_frame).pts >= target_pts {
                return Ok(true);
            }

            let target_frame = if self.hw_frame.is_null() {
                self.frame_buf.latest_av_frame
            } else {
                self.hw_frame
            };

            loop {
                // A previous call may have returned with more decoded frames queued.
                // Consume them before sending another packet (which could return EAGAIN).
                let ret = avcodec_receive_frame(self.codec_ctx, self.recv_frame);
                match ret {
                    // The HEVC decoder of FFmpeg 9.0 keeps queued frames across a flush.
                    0 if self.awaiting_seek_packet => {
                        av_frame_unref(self.recv_frame);
                        continue;
                    }
                    0 => {
                        // AVI stores no presentation times, so use libav's estimate.
                        if (*self.recv_frame).pts == AV_NOPTS_VALUE {
                            (*self.recv_frame).pts = (*self.recv_frame).best_effort_timestamp;
                        }
                        if let Some(path) = &self.pending_color_warning
                            && let Some((color, advice)) = self
                                .video_stream_info
                                .with_frame_color(self.recv_frame)
                                .color_warning()
                        {
                            crate::log::warn!("{} uses {color}. {advice}", path.display());
                            self.pending_color_warning = None;
                        }
                        av_frame_unref(target_frame);
                        av_frame_move_ref(target_frame, self.recv_frame);
                        self.has_decoded_frame = true;
                        let due = (*target_frame).pts >= target_pts;
                        // Skipped frames are kept too, so the recent frames stay consecutive.
                        if due || self.recent_capacity > 0 {
                            self.transfer_hardware_surface_data(target_frame)
                                .inspect_err(|_| self.forget_recent())?;
                            self.remember(self.frame_buf.latest_av_frame);
                        }
                        if due {
                            return Ok(true);
                        }
                        continue;
                    }
                    AVERROR_EOF => {
                        // The target lies after the last frame's timestamp but before the end of
                        // the stream (e.g. a 24 fps clip sampled at 30 fps): the last frame is
                        // still the one on screen, so return it instead of reporting the end.
                        let shows_last_frame = self.has_decoded_frame
                            && self
                                .stream_duration()
                                .is_some_and(|duration| target_pts < duration);
                        if shows_last_frame {
                            // An earlier frame of `recent` may be shown now.
                            if let Some(&last) = self.recent.back() {
                                self.show_recent(last)?;
                            } else {
                                self.transfer_hardware_surface_data(target_frame)?;
                            }
                        }
                        return Ok(shows_last_frame);
                    }
                    val if val == AVERROR(EAGAIN) && !self.draining => {}
                    _ => {
                        return Err(FFramesMediaError::LibAVAudioDecodingError((
                            ret,
                            "Error receiving decoded video frame".to_string(),
                        )));
                    }
                }

                // The decoder needs more input. Skip packets from other streams and
                // signal demuxer EOF exactly once so delayed B-frames can be received.
                let read_result = loop {
                    av_packet_unref(self.pkt);
                    let ret = av_read_frame(self.fmt_ctx, self.pkt);
                    if ret < 0 {
                        break ret;
                    }
                    if (*self.pkt).stream_index != self.video_stream_info.stream_index {
                        continue;
                    }
                    if std::mem::take(&mut self.awaiting_seek_packet)
                        && let Some(start) = self.open_gop_preroll(target_pts)
                    {
                        self.seek_to_pts(start)?;
                        // Retry once, the target stays the same.
                        self.awaiting_seek_packet = false;
                        self.last_pts = Some(target_pts);
                        continue;
                    }
                    break ret;
                };
                if read_result < 0 && read_result != AVERROR_EOF {
                    av_packet_unref(self.pkt);
                    return Err(FFramesMediaError::LibAVAudioDecodingError((
                        read_result,
                        "Error reading video packet".to_string(),
                    )));
                }

                let packet = if read_result == AVERROR_EOF {
                    ptr::null()
                } else {
                    self.pkt.cast_const()
                };
                let ret = avcodec_send_packet(self.codec_ctx, packet);
                av_packet_unref(self.pkt);
                if ret < 0 {
                    return Err(FFramesMediaError::LibAVAudioDecodingError((
                        ret,
                        "Error submitting packet for decoding".to_string(),
                    )));
                }
                self.draining = read_result == AVERROR_EOF;
            }
        }
    }
}

impl Drop for FFmpegDecoder {
    fn drop(&mut self) {
        unsafe {
            av_frame_free(&raw mut self.recv_frame);
            av_frame_free(&raw mut self.hw_frame);
            avcodec_free_context(&raw mut self.codec_ctx);
            avformat_close_input(&raw mut self.fmt_ctx);
            av_packet_free(&raw mut self.pkt);
        }
        self.forget_recent();
    }
}

/// Names the file, the codec and its container tag. `FFmpeg` knows the names of codecs it
/// was built without.
unsafe fn missing_video_decoder(
    fmt_ctx: *mut AVFormatContext,
    stream: *mut AVStream,
) -> FFramesMediaError {
    let (url, codec, tag) = unsafe {
        let params = &*(*stream).codecpar;
        (
            CStr::from_ptr((*fmt_ctx).url).to_string_lossy(),
            CStr::from_ptr(avcodec_get_name(params.codec_id)).to_string_lossy(),
            params.codec_tag.to_le_bytes(),
        )
    };
    let file = Path::new(url.as_ref()).file_name().unwrap_or_default();
    FFramesMediaError::LibAVVideoDecodingError((
        AVERROR_DECODER_NOT_FOUND,
        format!(
            "This FFmpeg has no decoder for the video of {} (codec {codec}, tag {})",
            file.to_string_lossy(),
            tag.escape_ascii()
        ),
    ))
}

fn sample_aspect_ratio(stream: AVRational, codec: AVRational) -> Option<AVRational> {
    [stream, codec].into_iter().find(|ratio| {
        let (num, den) = (i64::from(ratio.num), i64::from(ratio.den));
        num > 0 && den > 0 && num <= MAX_PIXEL_STRETCH * den && den <= MAX_PIXEL_STRETCH * num
    })
}

/// Probe results describe the source, not the Vulkan surface. An 8-bit 4:2:0
/// stream is commonly reported as planar YUV even when the driver returns NV12.
/// Keep the configured decoder order if the format is unknown or incompatible.
fn gpu_frame_candidate(format: AVPixelFormat, aspect: Option<AVRational>) -> bool {
    use AVPixelFormat::{
        AV_PIX_FMT_NV12, AV_PIX_FMT_NV21, AV_PIX_FMT_YUV420P, AV_PIX_FMT_YUVJ420P,
    };
    matches!(
        format,
        AV_PIX_FMT_YUV420P | AV_PIX_FMT_YUVJ420P | AV_PIX_FMT_NV12 | AV_PIX_FMT_NV21
    ) && aspect.is_none_or(|ratio| ratio.num == ratio.den)
}

unsafe fn find_hw_acceleration_for_codec(
    hw_device_ctx: &mut *mut AVBufferRef,
    codec: *const AVCodec,
    mode: DecodeMode,
    prefer_vulkan: bool,
) -> Option<AVPixelFormat> {
    if mode == DecodeMode::Software {
        return None;
    }
    unsafe {
        let hw_types = [
            #[cfg(feature = "vaapi")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_VAAPI,
            #[cfg(feature = "direct3d11")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA,
            #[cfg(feature = "direct3d9")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_DXVA2,
            #[cfg(any(feature = "preview-videotoolbox", feature = "videotoolbox"))]
            AVHWDeviceType::AV_HWDEVICE_TYPE_VIDEOTOOLBOX,
            #[cfg(feature = "nvidia")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_CUDA,
            #[cfg(feature = "qsv")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_QSV,
            #[cfg(feature = "mediacodec")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_MEDIACODEC,
            #[cfg(feature = "vulkan")]
            AVHWDeviceType::AV_HWDEVICE_TYPE_VULKAN,
        ];

        let mut hw_types = hw_types;
        if prefer_vulkan {
            // the device the render draws on decodes the frames it draws
            hw_types.sort_by_key(|&hw_type| hw_type != AVHWDeviceType::AV_HWDEVICE_TYPE_VULKAN);
        }

        for &hw_type in &hw_types {
            #[cfg(all(feature = "preview-videotoolbox", not(feature = "videotoolbox")))]
            if hw_type == AVHWDeviceType::AV_HWDEVICE_TYPE_VIDEOTOOLBOX
                && mode != DecodeMode::Preview
            {
                continue;
            }
            let mut hw_pix_fmt = AVPixelFormat::AV_PIX_FMT_NONE;

            let mut i = 0;
            loop {
                let config = avcodec_get_hw_config(codec, i);
                if config.is_null() {
                    break;
                }

                if (*config).device_type == hw_type
                    && ((*config).methods & AV_CODEC_HW_CONFIG_METHOD_HW_DEVICE_CTX as i32) != 0
                {
                    hw_pix_fmt = (*config).pix_fmt;
                    break;
                }

                i += 1;
            }

            // The codec context owns the reference returned on success.
            if hw_pix_fmt != AVPixelFormat::AV_PIX_FMT_NONE
                && create_hw_device(hw_device_ctx, hw_type, mode) >= 0
            {
                return Some(hw_pix_fmt);
            }
        }
    }

    None
}

/// Opens the libav device of `hw_type`. A render that shares its Vulkan device
/// ([`DecodeMode::GpuFrames`]) gets the shared one.
unsafe fn create_hw_device(
    hw_device_ctx: &mut *mut AVBufferRef,
    hw_type: AVHWDeviceType,
    mode: DecodeMode,
) -> i32 {
    #[cfg(feature = "vulkan")]
    if matches!(mode, DecodeMode::GpuFrames { .. })
        && hw_type == AVHWDeviceType::AV_HWDEVICE_TYPE_VULKAN
    {
        return unsafe { crate::shared_vulkan_device(hw_device_ctx) };
    }
    let _ = mode;
    unsafe { av_hwdevice_ctx_create(hw_device_ctx, hw_type, ptr::null(), ptr::null_mut(), 0) }
}

/// Callback called from the C world that negotiating the available pixel format
/// from the encoder stream and sets the desired pix format for the hardware acceleration
unsafe extern "C" fn get_hw_format(
    ctx: *mut AVCodecContext,
    pix_fmts: *const AVPixelFormat,
) -> AVPixelFormat {
    unsafe {
        let hw_pix_fmt: AVPixelFormat = std::mem::transmute((*ctx).opaque as i32);

        let mut p = pix_fmts;
        while !p.is_null() && *p != AVPixelFormat::AV_PIX_FMT_NONE {
            if *p == hw_pix_fmt {
                return *p;
            }
            p = p.add(1);
        }

        // The device has no decoder for this stream (a driver without the codec, an
        // unsupported profile). The formats that are left decode in software.
        crate::log::info!("no hardware surface format for this stream, decoding in software");
        let mut p = pix_fmts;
        while !p.is_null() && *p != AVPixelFormat::AV_PIX_FMT_NONE {
            let desc = av_pix_fmt_desc_get(*p);
            if !desc.is_null() && (*desc).flags & AV_PIX_FMT_FLAG_HWACCEL as u64 == 0 {
                return *p;
            }
            p = p.add(1);
        }

        AVPixelFormat::AV_PIX_FMT_NONE
    }
}

/// A host copy of a Vulkan frame (`None` for any other frame, which already is one), made
/// like the decoder's own transfers. The caller converts it and drops it.
unsafe fn download_gpu_frame(frame: *mut AVFrame) -> Result<Option<HostFrame>> {
    unsafe {
        if (*frame).format != AVPixelFormat::AV_PIX_FMT_VULKAN as i32 {
            return Ok(None);
        }
        let host = av_frame_alloc();
        if host.is_null() {
            return Err(FFramesMediaError::LibAVAllocationError("frame"));
        }
        let host = HostFrame(host);
        if let Some(format) = find_hw_out_source_format(frame) {
            (*host.0).format = format as i32;
        }
        let ret = av_hwframe_transfer_data(host.0, frame, 0);
        if ret < 0 {
            return Err(FFramesMediaError::LibAVVideoDecodingError((
                ret,
                "Error transferring data from GPU surface".to_string(),
            )));
        }
        let ret = av_frame_copy_props(host.0, frame);
        if ret < 0 {
            return Err(FFramesMediaError::LibAVVideoDecodingError((
                ret,
                "Error copying hardware frame properties".to_string(),
            )));
        }
        Ok(Some(host))
    }
}

struct HostFrame(*mut AVFrame);

impl Drop for HostFrame {
    fn drop(&mut self) {
        unsafe { av_frame_free(&raw mut self.0) }
    }
}

/// What a backend needs to draw the frames of a Vulkan pool from the GPU: NV12 images it can
/// copy from.
#[cfg(feature = "vulkan")]
// `data` of a frames context is the `AVHWFramesContext` libav allocated.
#[allow(clippy::cast_ptr_alignment)]
unsafe fn gpu_pool_is_drawable(frame: *mut AVFrame) -> bool {
    /// `VK_IMAGE_USAGE_TRANSFER_SRC_BIT`
    const TRANSFER_SRC: i32 = 0x1;
    unsafe {
        if (*frame).hw_frames_ctx.is_null() {
            return false;
        }
        let frames = (*(*frame).hw_frames_ctx).data.cast::<AVHWFramesContext>();
        let frames_hwctx = &*(*frames).hwctx.cast::<AVVulkanFramesContext>();
        (*frames).sw_format == AVPixelFormat::AV_PIX_FMT_NV12
            && frames_hwctx.usage & TRANSFER_SRC != 0
    }
}

#[cfg(not(feature = "vulkan"))]
unsafe fn gpu_pool_is_drawable(_frame: *mut AVFrame) -> bool {
    false
}

/// Read or update an AVVkFrame under libav's frame lock. Without both
/// callbacks, leave the frame to libav's normal download path.
///
/// # Safety
/// `frame` must be a live libav Vulkan frame for the duration of `use_frame`.
/// The caller must respect libav's semaphore and layout rules and must not
/// re-enter libav with this frame or retain access after the callback.
#[cfg(feature = "vulkan")]
#[doc(hidden)]
#[allow(clippy::cast_ptr_alignment)]
pub unsafe fn with_locked_vulkan_frame<T>(
    frame: *mut AVFrame,
    use_frame: impl FnOnce(&mut AVVkFrame, &AVHWFramesContext) -> Option<T>,
) -> Option<T> {
    struct FrameLock {
        frames: *mut AVHWFramesContext,
        image: *mut AVVkFrame,
        unlock: unsafe extern "C" fn(*mut AVHWFramesContext, *mut AVVkFrame),
    }

    impl Drop for FrameLock {
        fn drop(&mut self) {
            unsafe { (self.unlock)(self.frames, self.image) }
        }
    }

    unsafe {
        let image = (*frame).data[0].cast::<AVVkFrame>();
        if image.is_null() {
            return None;
        }
        let frames = (*frame)
            .hw_frames_ctx
            .as_ref()?
            .data
            .cast::<AVHWFramesContext>();
        let hw = frames.as_ref()?.hwctx.cast::<AVVulkanFramesContext>();
        if hw.is_null() {
            return None;
        }
        let (lock, unlock) = ((*hw).lock_frame?, (*hw).unlock_frame?);
        lock(frames, image);
        let _guard = FrameLock {
            frames,
            image,
            unlock,
        };
        use_frame(&mut *image, &*frames)
    }
}

/// Whether this frame can be drawn from the GPU by any queue: one image holding both planes,
/// usable by every queue family. libav marks images `CONCURRENT` (queue family
/// `VK_QUEUE_FAMILY_IGNORED`) whenever its device uses more than one queue family, which is
/// the case wherever decoding has a queue family of its own. An image owned by a single
/// family would need a queue family ownership transfer first; those frames are downloaded.
#[cfg(feature = "vulkan")]
unsafe fn gpu_frame_is_drawable(frame: *mut AVFrame) -> bool {
    unsafe {
        with_locked_vulkan_frame(frame, |image, _| {
            (image.img[0] != 0 && image.img[1] == 0 && image.queue_family[0] == u32::MAX)
                .then_some(())
        })
        .is_some()
    }
}

#[cfg(not(feature = "vulkan"))]
unsafe fn gpu_frame_is_drawable(_frame: *mut AVFrame) -> bool {
    false
}

unsafe fn find_hw_out_source_format(frame: *mut AVFrame) -> Option<AVPixelFormat> {
    let mut formats: *mut AVPixelFormat = ptr::null_mut();
    let ret = av_hwframe_transfer_get_formats(
        (*frame).hw_frames_ctx,
        AVHWFrameTransferDirection::AV_HWFRAME_TRANSFER_DIRECTION_FROM,
        &raw mut formats,
        0,
    );

    if ret < 0 {
        return None;
    }

    let mut fmt = formats;
    loop {
        match *fmt {
            AVPixelFormat::AV_PIX_FMT_YUV420P
            | AVPixelFormat::AV_PIX_FMT_RGBA
            | AVPixelFormat::AV_PIX_FMT_BGRA => {
                let res = *fmt;
                av_freep((&raw mut formats).cast::<c_void>());

                return Some(res);
            }
            AVPixelFormat::AV_PIX_FMT_NONE => {
                break;
            }
            _ => {}
        }

        fmt = fmt.add(1);
    }

    let first_format = *formats;
    av_freep((&raw mut formats).cast::<c_void>());

    Some(first_format)
}

#[cfg(test)]
mod color_tests {
    use super::*;
    use crate::video_types::ResizeVideoFrame;

    const WIDTH: i32 = 32;
    const HEIGHT: i32 = 16;

    #[test]
    fn in_place_alpha_matches_the_renderer_for_every_channel_and_alpha() {
        let mut pixels = Vec::new();
        for alpha in 0..=255u8 {
            for color in 0..=255u8 {
                pixels.extend_from_slice(&[color, 255 - color, color, alpha]);
            }
        }
        let expected = PreloadedImageData::blend_rgba_slice(&pixels);
        premultiply_alpha(&mut pixels);
        assert_eq!(pixels, expected);
    }

    #[test]
    fn alpha_blocks_preserve_padding_and_incomplete_pixels() {
        let pixels: Vec<u8> = (0..197).map(|i| (i * 59) as u8).collect();
        for len in 0..192 {
            let mut expected = pixels.clone();
            let mut actual = pixels.clone();
            let end = 1 + len / 4 * 4;
            expected[1..end]
                .copy_from_slice(&PreloadedImageData::blend_rgba_slice(&pixels[1..end]));
            premultiply_alpha(&mut actual[1..=len]);
            assert_eq!(actual, expected);
        }
    }

    struct TestFrame(*mut AVFrame);

    impl TestFrame {
        fn new(format: AVPixelFormat) -> Self {
            Self::sized(format, WIDTH, HEIGHT)
        }

        fn sized(format: AVPixelFormat, width: i32, height: i32) -> Self {
            unsafe {
                let frame = av_frame_alloc();
                assert!(!frame.is_null());
                (*frame).width = width;
                (*frame).height = height;
                (*frame).format = format as i32;
                assert_eq!(av_frame_get_buffer(frame, 32), 0);
                Self(frame)
            }
        }

        fn fill(&mut self, yuv: [u8; 3], space: AVColorSpace, range: AVColorRange) {
            unsafe {
                (*self.0).colorspace = space;
                (*self.0).color_range = range;
                for (plane, value) in yuv.into_iter().enumerate() {
                    for row in 0..(*self.0).height {
                        ptr::write_bytes(
                            (*self.0).data[plane]
                                .offset((row * (*self.0).linesize[plane]) as isize),
                            value,
                            (*self.0).width as usize,
                        );
                    }
                }
            }
        }
    }

    impl Drop for TestFrame {
        fn drop(&mut self) {
            unsafe { av_frame_free(&raw mut self.0) }
        }
    }

    fn scaler(space: AVColorSpace, range: AVColorRange) -> SwsScaler {
        sized_scaler(space, range, WIDTH, HEIGHT)
    }

    fn sized_scaler(
        space: AVColorSpace,
        range: AVColorRange,
        width: i32,
        height: i32,
    ) -> SwsScaler {
        SwsScaler::new(VideoStreamInfo {
            hw_pix_fmt: None,
            stream_index: 0,
            width,
            height,
            display_width: width,
            display_height: height,
            color_space: space,
            primaries: AVColorPrimaries::AVCOL_PRI_UNSPECIFIED,
            transfer: AVColorTransferCharacteristic::AVCOL_TRC_UNSPECIFIED,
            color_range: range,
            time_base: AVRational { num: 1, den: 30 },
            frame_rate: AVRational { num: 30, den: 1 },
            duration: 1,
        })
    }

    // Independent Y'CbCr equations; tolerate libswscale's integer rounding.
    fn expected_rgb(yuv: [u8; 3], bt709: bool, full_range: bool) -> [u8; 4] {
        let (kr, kb) = if bt709 {
            (0.2126, 0.0722)
        } else {
            (0.299, 0.114)
        };
        let kg = 1.0 - kr - kb;
        let (y, cb, cr) = if full_range {
            (
                f64::from(yuv[0]),
                f64::from(yuv[1]) - 128.0,
                f64::from(yuv[2]) - 128.0,
            )
        } else {
            (
                (f64::from(yuv[0]) - 16.0) * 255.0 / 219.0,
                (f64::from(yuv[1]) - 128.0) * 255.0 / 224.0,
                (f64::from(yuv[2]) - 128.0) * 255.0 / 224.0,
            )
        };
        let rgb = [
            y + 2.0 * (1.0 - kr) * cr,
            y - 2.0 * kb * (1.0 - kb) / kg * cb - 2.0 * kr * (1.0 - kr) / kg * cr,
            y + 2.0 * (1.0 - kb) * cb,
        ];
        [
            rgb[0].round().clamp(0.0, 255.0) as u8,
            rgb[1].round().clamp(0.0, 255.0) as u8,
            rgb[2].round().clamp(0.0, 255.0) as u8,
            255,
        ]
    }

    fn assert_conversion(
        scaler: &mut SwsScaler,
        frame: &TestFrame,
        options: Option<FrameConvertOptions>,
        expected: [u8; 4],
    ) {
        let (frame_width, frame_height) = unsafe { ((*frame.0).width, (*frame.0).height) };
        let width = options.map_or(frame_width as usize, |o| o.resize.width as usize);
        let height = options.map_or(frame_height as usize, |o| o.resize.height as usize);
        let mut rgba = vec![0; width * height * 4];
        unsafe { scaler.convert(options, frame.0, &mut rgba).unwrap() };
        for pixel in rgba.as_chunks::<4>().0 {
            for (actual, expected) in pixel.iter().zip(expected) {
                assert!(actual.abs_diff(expected) <= 2, "{pixel:?} != {expected:?}");
            }
            assert_eq!(pixel[3], 255);
        }
    }

    #[test]
    fn high_depth_rgb_ignores_the_yuv_matrix_tag() {
        // DNxHR 444 is tagged BT.709 even when it holds RGB.
        let mut scaler = scaler(
            AVColorSpace::AVCOL_SPC_BT709,
            AVColorRange::AVCOL_RANGE_UNSPECIFIED,
        );
        let frame = TestFrame::new(AVPixelFormat::AV_PIX_FMT_GBRP10LE);
        for (plane, value) in [85u16, 213, 120].into_iter().enumerate() {
            let row = (value << 2).to_le_bytes().repeat(WIDTH as usize);
            for y in 0..HEIGHT {
                unsafe {
                    let start = (y * (*frame.0).linesize[plane]) as isize;
                    ptr::copy_nonoverlapping(
                        row.as_ptr(),
                        (*frame.0).data[plane].offset(start),
                        row.len(),
                    );
                }
            }
        }
        let half = FrameConvertOptions {
            resize: ResizeVideoFrame {
                width: 16,
                height: 8,
            },
        };
        for options in [None, Some(half)] {
            assert_conversion(&mut scaler, &frame, options, [120, 85, 213, 255]);
        }
    }

    #[test]
    fn converts_bt709_and_bt601_with_limited_and_full_range() {
        let mut scaler = scaler(
            AVColorSpace::AVCOL_SPC_UNSPECIFIED,
            AVColorRange::AVCOL_RANGE_UNSPECIFIED,
        );
        let mut frame = TestFrame::new(AVPixelFormat::AV_PIX_FMT_YUV444P);
        for space in [
            AVColorSpace::AVCOL_SPC_BT709,
            AVColorSpace::AVCOL_SPC_SMPTE170M,
        ] {
            for range in [
                AVColorRange::AVCOL_RANGE_MPEG,
                AVColorRange::AVCOL_RANGE_JPEG,
            ] {
                for yuv in [
                    [81, 90, 240],
                    [145, 54, 34],
                    [41, 240, 110],
                    [16, 128, 128],
                    [235, 128, 128],
                ] {
                    frame.fill(yuv, space, range);
                    assert_conversion(
                        &mut scaler,
                        &frame,
                        None,
                        expected_rgb(
                            yuv,
                            space == AVColorSpace::AVCOL_SPC_BT709,
                            range == AVColorRange::AVCOL_RANGE_JPEG,
                        ),
                    );
                }
            }
        }
    }

    #[test]
    fn gpu_matrix_uses_source_size_only_for_untagged_frames() {
        use AVColorSpace::{
            AVCOL_SPC_BT709 as HD, AVCOL_SPC_SMPTE170M as SD, AVCOL_SPC_UNSPECIFIED as UNKNOWN,
        };
        assert_eq!(source_matrix(UNKNOWN, 1280, 536), HD);
        assert_eq!(source_matrix(UNKNOWN, 720, 577), HD);
        assert_eq!(source_matrix(UNKNOWN, 720, 576), SD);
        assert_eq!(source_matrix(SD, 1920, 1080), SD);
        assert_eq!(source_matrix(HD, 640, 480), HD);
    }

    #[test]
    fn untagged_sources_use_bt709_for_hd_and_bt601_for_sd() {
        for (space, width, height, bt709) in [
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, WIDTH, 1080, true),
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, WIDTH, 720, true),
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, WIDTH, 578, true),
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, WIDTH, 576, false),
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, WIDTH, 480, false),
            // cropped 2.39:1 HD is under 576 lines but 1280 wide
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, 1280, 544, true),
            (AVColorSpace::AVCOL_SPC_UNSPECIFIED, 960, 540, false),
            (AVColorSpace::AVCOL_SPC_SMPTE170M, WIDTH, 1080, false),
            (AVColorSpace::AVCOL_SPC_SMPTE170M, 1920, 800, false),
            (AVColorSpace::AVCOL_SPC_BT709, WIDTH, 480, true),
        ] {
            let mut scaler = sized_scaler(space, AVColorRange::AVCOL_RANGE_MPEG, width, height);
            let mut frame = TestFrame::sized(AVPixelFormat::AV_PIX_FMT_YUV444P, width, height);
            for yuv in [[81, 90, 240], [145, 54, 34], [41, 240, 110]] {
                frame.fill(yuv, space, AVColorRange::AVCOL_RANGE_MPEG);
                assert_conversion(&mut scaler, &frame, None, expected_rgb(yuv, bt709, false));
            }
        }
    }

    #[test]
    fn limited_bt709_422_rounds_each_high_depth_luma_once() {
        // All 877/3505 legal luma codes, including exact half-way values.
        // Two padded rows with opposite gradients and negative plane strides.
        for (format, scale) in [
            (AVPixelFormat::AV_PIX_FMT_YUV422P10LE, 4),
            (AVPixelFormat::AV_PIX_FMT_YUV422P12LE, 16),
        ] {
            let span = 219 * scale;
            let width = span + 2;
            let frame = TestFrame::sized(format, width, 2);
            let mut scaler = sized_scaler(
                AVColorSpace::AVCOL_SPC_BT709,
                AVColorRange::AVCOL_RANGE_MPEG,
                width,
                2,
            );
            let mut actual = vec![0xaa; 32];
            unsafe {
                let f = &mut *frame.0;
                for p in 0..3 {
                    let stride = f.linesize[p] as isize;
                    assert!(stride > if p == 0 { 2 * width } else { width } as isize);
                    f.data[p] = f.data[p].add(1); // Deliberately unaligned.
                    for y in 0..2 {
                        let row = f.data[p].offset(y * stride);
                        for x in 0..if p == 0 { width } else { width / 2 } {
                            let code = if p == 0 {
                                16 * scale + if y == 0 { span + 1 - x } else { x }
                            } else {
                                128 * scale
                            };
                            row.add(x as usize * 2)
                                .cast::<[u8; 2]>()
                                .write((code as u16).to_le_bytes());
                        }
                    }
                    f.data[p] = f.data[p].offset(stride);
                    f.linesize[p] *= -1;
                }
                scaler.convert(None, frame.0, &mut actual).unwrap();
            }
            assert_eq!(actual.len(), width as usize * 8);
            for (index, pixel) in actual.as_chunks::<4>().0.iter().enumerate() {
                let x = index as i32;
                let n = if x < width { x } else { 2 * width - 1 - x };
                let v = ((n * 255 + span / 2) / span).min(255) as u8;
                assert_eq!(*pixel, [v, v, v, 255], "{format:?} at {index}");
            }
        }
    }

    #[test]
    fn high_depth_422_preserves_pair_colors_and_saturates_only_at_output() {
        // A partial SIMD block, padded planes, legal and super-white codes.
        let mut scaler = sized_scaler(
            AVColorSpace::AVCOL_SPC_SMPTE170M,
            AVColorRange::AVCOL_RANGE_JPEG,
            34,
            3,
        );
        let mut pixels = Vec::new();
        for (format, scale) in [
            (AVPixelFormat::AV_PIX_FMT_YUV422P10LE, 4),
            (AVPixelFormat::AV_PIX_FMT_YUV422P12LE, 16),
        ] {
            let f = TestFrame::sized(format, 34, 3);
            let frame = unsafe { &mut *f.0 };
            frame.colorspace = AVColorSpace::AVCOL_SPC_BT709;
            frame.color_range = AVColorRange::AVCOL_RANGE_MPEG;
            frame.chroma_location = AVChromaLocation::AVCHROMA_LOC_CENTER;
            let values = [
                [126, 155, 72, 196],
                [12, 242, 154, 77],
                [235, 16, 240, 16],
                [84, 103, 225, 240],
                [255, 0, 240, 16], // Blue exceeds 511 before clipping. It must saturate.
            ];
            let mut expected = Vec::new();
            for y in 0..3 {
                for x in 0..17 {
                    let [a, b, cb, cr] = if x == 0 {
                        // Half an 8-bit code on either side of neutral chroma.
                        let mid = 128 * scale;
                        expected.extend([[130, 131, 131, 255]; 2]);
                        [mid, mid, mid + scale / 2, mid - scale / 2]
                    } else {
                        let pair = values[(y + x) % values.len()];
                        let [a, b, cb, cr] = pair;
                        expected
                            .extend([a, b].map(|luma| expected_rgb([luma, cb, cr], true, false)));
                        pair.map(|v| u16::from(v) * scale)
                    };
                    for (p, i, v) in [(0, 2 * x, a), (0, 2 * x + 1, b), (1, x, cb), (2, x, cr)] {
                        unsafe {
                            frame.data[p]
                                .add(y * frame.linesize[p] as usize + 2 * i)
                                .cast::<[u8; 2]>()
                                .write(v.to_le_bytes());
                        }
                    }
                }
            }
            let resize = FrameConvertOptions {
                resize: ResizeVideoFrame {
                    width: 32,
                    height: 4,
                },
            };
            unsafe { scaler.convert(Some(resize), f.0, &mut pixels).unwrap() };
            assert_eq!(pixels.len(), 32 * 4 * 4);
            unsafe { scaler.convert(None, f.0, &mut pixels).unwrap() };
            assert_eq!(pixels.as_chunks::<4>().0, expected);
            assert!(!scaler.source_has_alpha);
        }
    }

    #[test]
    fn high_depth_422_switches_between_limited_and_full_range() {
        use AVColorRange::{AVCOL_RANGE_JPEG, AVCOL_RANGE_MPEG, AVCOL_RANGE_UNSPECIFIED};
        for (format, scale) in [
            (AVPixelFormat::AV_PIX_FMT_YUV422P10LE, 4_u16),
            (AVPixelFormat::AV_PIX_FMT_YUV422P12LE, 16),
        ] {
            let mut scaler = sized_scaler(AVColorSpace::AVCOL_SPC_BT709, AVCOL_RANGE_MPEG, 4, 1);
            let frame = TestFrame::sized(format, 4, 1);
            let mut pixels = Vec::new();
            let y = [0, 16 * scale, 235 * scale, 256 * scale - 1];
            let neutral = [128 * scale; 2];
            for (plane, codes) in [&y[..], &neutral, &neutral].into_iter().enumerate() {
                for (x, code) in codes.iter().enumerate() {
                    unsafe {
                        (*frame.0).data[plane]
                            .cast::<[u8; 2]>()
                            .add(x)
                            .write(code.to_le_bytes());
                    }
                }
            }
            // Unspecified returns to the stream's limited range after the full-range frame.
            for (range, expected) in [
                (AVCOL_RANGE_MPEG, [0, 0, 255, 255]),
                (AVCOL_RANGE_JPEG, [0, 16, 235, 255]),
                (AVCOL_RANGE_UNSPECIFIED, [0, 0, 255, 255]),
            ] {
                unsafe {
                    (*frame.0).color_range = range;
                    scaler.convert(None, frame.0, &mut pixels).unwrap();
                }
                let tolerance = if range == AVCOL_RANGE_JPEG { 2 } else { 0 };
                assert_eq!(pixels.len(), 16);
                for (&[r, g, b, a], gray) in pixels.as_chunks::<4>().0.iter().zip(expected) {
                    assert!(
                        [r, g, b].iter().all(|v| v.abs_diff(gray) <= tolerance),
                        "{format:?} {range:?} gave [{r}, {g}, {b}] for gray {gray}",
                    );
                    assert_eq!(a, 255);
                }
            }
        }
    }

    #[test]
    fn high_depth_422_skips_unsupported_inputs_before_reading_planes() {
        use AVColorRange::{AVCOL_RANGE_MPEG, AVCOL_RANGE_UNSPECIFIED};
        use AVColorSpace::{
            AVCOL_SPC_BT709, AVCOL_SPC_BT2020_NCL, AVCOL_SPC_SMPTE170M, AVCOL_SPC_UNSPECIFIED,
        };
        let format = AVPixelFormat::AV_PIX_FMT_YUV422P10LE;
        let center = AVChromaLocation::AVCHROMA_LOC_CENTER as u32;
        let left = AVChromaLocation::AVCHROMA_LOC_LEFT as u32;
        let top_left = AVChromaLocation::AVCHROMA_LOC_TOPLEFT as u32;
        for (width, space, range, location) in [
            (31, AVCOL_SPC_BT709, AVCOL_RANGE_MPEG, center),
            (32, AVCOL_SPC_SMPTE170M, AVCOL_RANGE_MPEG, center),
            (32, AVCOL_SPC_BT2020_NCL, AVCOL_RANGE_MPEG, center),
            (1280, AVCOL_SPC_UNSPECIFIED, AVCOL_RANGE_MPEG, center),
            (32, AVCOL_SPC_BT709, AVCOL_RANGE_UNSPECIFIED, center),
            (32, AVCOL_SPC_BT709, AVCOL_RANGE_MPEG, left),
            (32, AVCOL_SPC_BT709, AVCOL_RANGE_MPEG, top_left),
            (32, AVCOL_SPC_BT709, AVCOL_RANGE_MPEG, u32::MAX),
        ] {
            let frame = TestFrame::sized(format, width, HEIGHT);
            let mut scaler = sized_scaler(space, range, width, HEIGHT);
            scaler.source_format = Some(format);
            scaler.source_color = Some((space, range));
            let mut dst = vec![0xaa; scaler.frame_data_len];
            unsafe {
                // The null plane would give an error if we attempted conversion.
                (*frame.0).data[1] = ptr::null_mut();
                (&raw mut (*frame.0).chroma_location)
                    .cast::<u32>()
                    .write_unaligned(location);
                assert!(
                    !scaler.convert_bt709_422(frame.0, &mut dst).unwrap(),
                    "{width} {space:?} {range:?} siting {location}",
                );
            }
            assert_eq!(dst, vec![0xaa; scaler.frame_data_len]);
        }
    }

    #[test]
    fn high_depth_422_rejects_invalid_rows_before_writing() {
        let frame = TestFrame::sized(AVPixelFormat::AV_PIX_FMT_YUV422P10LE, WIDTH, 1);
        let mut scaler = sized_scaler(
            AVColorSpace::AVCOL_SPC_BT709,
            AVColorRange::AVCOL_RANGE_MPEG,
            WIDTH,
            1,
        );
        let mut dst = vec![0xaa; scaler.frame_data_len];
        unsafe {
            for plane in 0..3 {
                let len = (*frame.0).linesize[plane];
                ptr::write_bytes((*frame.0).data[plane], 0, len as usize);
            }
            (*frame.0).linesize[2] = -(WIDTH - 1);
            assert!(scaler.convert(None, frame.0, &mut dst).is_err());
            (*frame.0).linesize[2] = WIDTH;
            (*frame.0).data[1] = ptr::null_mut();
            assert!(scaler.convert(None, frame.0, &mut dst).is_err());
        }
        assert_eq!(dst, vec![0xaa; scaler.frame_data_len]);
    }

    #[test]
    fn frame_metadata_overrides_stream_defaults_and_survives_resize() {
        let mut scaler = scaler(
            AVColorSpace::AVCOL_SPC_BT709,
            AVColorRange::AVCOL_RANGE_JPEG,
        );
        let mut frame = TestFrame::new(AVPixelFormat::AV_PIX_FMT_YUV444P);
        let yuv = [100, 90, 180];
        for (space, range, bt709, full_range) in [
            (
                AVColorSpace::AVCOL_SPC_UNSPECIFIED,
                AVColorRange::AVCOL_RANGE_UNSPECIFIED,
                true,
                true,
            ),
            (
                AVColorSpace::AVCOL_SPC_SMPTE170M,
                AVColorRange::AVCOL_RANGE_MPEG,
                false,
                false,
            ),
            (
                AVColorSpace::AVCOL_SPC_BT709,
                AVColorRange::AVCOL_RANGE_MPEG,
                true,
                false,
            ),
            (
                AVColorSpace::AVCOL_SPC_UNSPECIFIED,
                AVColorRange::AVCOL_RANGE_UNSPECIFIED,
                true,
                true,
            ),
        ] {
            frame.fill(yuv, space, range);
            for options in [
                None,
                Some(FrameConvertOptions {
                    resize: ResizeVideoFrame {
                        width: 16,
                        height: 8,
                    },
                }),
                None,
            ] {
                assert_conversion(
                    &mut scaler,
                    &frame,
                    options,
                    expected_rgb(yuv, bt709, full_range),
                );
            }
        }
    }

    #[test]
    fn rgb_and_rgba_keep_pixel_values_and_alpha() {
        let mut scaler = scaler(
            AVColorSpace::AVCOL_SPC_UNSPECIFIED,
            AVColorRange::AVCOL_RANGE_UNSPECIFIED,
        );
        for (format, channels) in [
            (AVPixelFormat::AV_PIX_FMT_RGB24, 3),
            (AVPixelFormat::AV_PIX_FMT_RGBA, 4),
            (AVPixelFormat::AV_PIX_FMT_RGB24, 3),
        ] {
            let frame = TestFrame::new(format);
            let mut expected = Vec::new();
            for row in 0..HEIGHT {
                for column in 0..WIDTH {
                    let pixel = [
                        (column * 8) as u8,
                        (row * 16) as u8,
                        (255 - column * 8) as u8,
                        if channels == 4 { (row * 16) as u8 } else { 255 },
                    ];
                    expected.extend_from_slice(&pixel);
                    unsafe {
                        ptr::copy_nonoverlapping(
                            pixel.as_ptr(),
                            (*frame.0).data[0].offset(
                                (row * (*frame.0).linesize[0] + column * channels) as isize,
                            ),
                            channels as usize,
                        );
                    }
                }
            }
            for (space, range) in [
                (
                    AVColorSpace::AVCOL_SPC_UNSPECIFIED,
                    AVColorRange::AVCOL_RANGE_UNSPECIFIED,
                ),
                (AVColorSpace::AVCOL_SPC_RGB, AVColorRange::AVCOL_RANGE_JPEG),
                (
                    AVColorSpace::AVCOL_SPC_BT709,
                    AVColorRange::AVCOL_RANGE_MPEG,
                ),
            ] {
                let mut actual = vec![0; expected.len()];
                unsafe {
                    (*frame.0).colorspace = space;
                    (*frame.0).color_range = range;
                    scaler.convert(None, frame.0, &mut actual).unwrap();
                }
                assert_eq!(actual, expected);
            }
        }
    }

    #[test]
    fn unspecified_metadata_keeps_bt601_and_pixel_format_range_defaults() {
        let mut scaler = scaler(
            AVColorSpace::AVCOL_SPC_UNSPECIFIED,
            AVColorRange::AVCOL_RANGE_UNSPECIFIED,
        );
        let yuv = [100, 90, 180];
        for format in [
            AVPixelFormat::AV_PIX_FMT_YUV444P,
            AVPixelFormat::AV_PIX_FMT_YUVJ444P,
            AVPixelFormat::AV_PIX_FMT_YUV444P,
        ] {
            let mut frame = TestFrame::new(format);
            // First apply explicit metadata, then ensure unspecified metadata
            // resets the cached matrix/range rather than retaining that state.
            frame.fill(
                yuv,
                AVColorSpace::AVCOL_SPC_BT709,
                AVColorRange::AVCOL_RANGE_JPEG,
            );
            assert_conversion(&mut scaler, &frame, None, expected_rgb(yuv, true, true));
            frame.fill(
                yuv,
                AVColorSpace::AVCOL_SPC_UNSPECIFIED,
                AVColorRange::AVCOL_RANGE_UNSPECIFIED,
            );
            assert_conversion(
                &mut scaler,
                &frame,
                None,
                expected_rgb(yuv, false, format == AVPixelFormat::AV_PIX_FMT_YUVJ444P),
            );
        }
    }
}

#[test]
fn only_likely_nv12_streams_prefer_the_shared_decoder() {
    use AVPixelFormat::*;
    let square = AVRational { num: 1, den: 1 };
    let wide = AVRational { num: 4, den: 3 };
    let unknown = AVRational { num: 0, den: 1 };
    for format in [
        AV_PIX_FMT_YUV420P,
        AV_PIX_FMT_YUVJ420P,
        AV_PIX_FMT_NV12,
        AV_PIX_FMT_NV21,
    ] {
        assert!(gpu_frame_candidate(
            format,
            sample_aspect_ratio(square, wide)
        ));
        assert!(gpu_frame_candidate(
            format,
            sample_aspect_ratio(unknown, unknown)
        ));
        assert!(!gpu_frame_candidate(
            format,
            sample_aspect_ratio(unknown, wide)
        ));
    }
    for format in [
        AV_PIX_FMT_YUV420P10LE,
        AV_PIX_FMT_P010LE,
        AV_PIX_FMT_YUV422P,
        AV_PIX_FMT_YUVA420P,
        AV_PIX_FMT_NONE,
    ] {
        assert!(!gpu_frame_candidate(format, Some(square)));
    }
}

#[cfg(all(test, feature = "vulkan"))]
mod gpu_frame_tests {
    use super::*;

    // Make the real image visible only while locked. Count both callbacks
    // even on paths that reject the frame.
    unsafe extern "C" fn lock(_: *mut AVHWFramesContext, image: *mut AVVkFrame) {
        unsafe {
            (*image).img[0] = (*image).img[2];
            (*image).sem_value[0] += 1;
        }
    }

    unsafe extern "C" fn unlock(_: *mut AVHWFramesContext, image: *mut AVVkFrame) {
        unsafe {
            (*image).img[0] = 0;
            (*image).sem_value[1] += 1;
        }
    }

    fn drawable(mut image: AVVkFrame, paired: bool) -> bool {
        unsafe {
            // AVVkFrameFlags has no zero discriminant in the Rust bindings.
            let mut hw = std::mem::MaybeUninit::<AVVulkanFramesContext>::zeroed();
            let hw_ptr = hw.as_mut_ptr();
            (*hw_ptr).flags = AVVkFrameFlags::AV_VK_FRAME_FLAG_NONE;
            (*hw_ptr).lock_frame = Some(lock);
            (*hw_ptr).unlock_frame = paired.then_some(unlock);
            let frame = HostFrame(av_frame_alloc());
            let ctx = av_buffer_allocz(std::mem::size_of::<AVHWFramesContext>());
            (*(*ctx).data.cast::<AVHWFramesContext>()).hwctx = hw_ptr.cast();
            (*frame.0).hw_frames_ctx = ctx;
            (*frame.0).data[0] = ptr::from_mut(&mut image).cast();
            image.img[2] = image.img[0];
            image.img[0] = 0;
            let result = gpu_frame_is_drawable(frame.0);
            assert_eq!(image.sem_value[..2], [u64::from(paired); 2]);
            assert_eq!(image.img[0], 0);
            result
        }
    }

    fn decoded() -> AVVkFrame {
        let mut vk_frame: AVVkFrame = unsafe { std::mem::zeroed() };
        vk_frame.img[0] = 1;
        vk_frame.queue_family[0] = u32::MAX;
        vk_frame
    }

    #[test]
    fn a_missing_unlock_callback_prevents_locking() {
        assert!(!drawable(decoded(), false));
    }

    #[test]
    fn only_single_image_frames_usable_by_every_queue_family_stay_on_the_gpu() {
        assert!(drawable(decoded(), true));

        let mut separate = decoded();
        separate.img[1] = 2;
        assert!(!drawable(separate, true));

        let mut owned = decoded();
        owned.queue_family[0] = 2;
        assert!(!drawable(owned, true));

        let mut empty = decoded();
        empty.img[0] = 0;
        assert!(!drawable(empty, true));
    }
}
