use super::EncoderOptions;
use super::ffmpeg_helper::STEREO_CH_LAYOUT;
use super::frame_export::EncoderInput;
use super::pix_fmt::YuvMatrix;
use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use crate::media::ffmpeg_sys_fframes::*;
use crate::{FrameRate, ffmpeg_loggable_action};
use std::ffi::CStr;
use std::ffi::CString;

#[derive(Clone, Copy)]
pub enum StreamVariant {
    Video,
    Audio,
}

/// With an integer rate the encoder and the muxer derive the frame rate on their own.
#[derive(Clone, Copy)]
pub(super) enum EncoderRate {
    Integer(i32),
    Explicit(FrameRate),
}

impl EncoderRate {
    fn as_av_rate(self) -> AVRational {
        match self {
            Self::Integer(fps) => AVRational { num: fps, den: 1 },
            Self::Explicit(rate) => AVRational {
                num: rate.numerator(),
                den: rate.denominator(),
            },
        }
    }

    fn time_base(self) -> AVRational {
        let rate = self.as_av_rate();
        AVRational {
            num: rate.den,
            den: rate.num,
        }
    }
}

struct AvDict(*mut AVDictionary);

impl AvDict {
    fn from_pairs(pairs: &[(&str, &str)]) -> RenderEncodingResult<Self> {
        let mut dict = Self(std::ptr::null_mut());
        for (param, value) in pairs {
            let c_param = CString::new(*param).map_err(RenderEncodingError::CStringError)?;
            let c_value = CString::new(*value).map_err(RenderEncodingError::CStringError)?;
            unsafe {
                av_dict_set(&raw mut dict.0, c_param.as_ptr(), c_value.as_ptr(), 0);
            }
        }
        Ok(dict)
    }

    fn as_mut_ptr(&mut self) -> *mut *mut AVDictionary {
        &raw mut self.0
    }

    /// The entries of the dictionary. After `avcodec_open2` these are the options the
    /// encoder did not take.
    fn entries(&self) -> Vec<(String, String)> {
        let mut entries = Vec::new();
        unsafe {
            let mut entry = av_dict_iterate(self.0, std::ptr::null());
            while !entry.is_null() {
                entries.push((
                    CStr::from_ptr((*entry).key).to_string_lossy().into_owned(),
                    CStr::from_ptr((*entry).value)
                        .to_string_lossy()
                        .into_owned(),
                ));
                entry = av_dict_iterate(self.0, entry);
            }
        }
        entries
    }
}

impl Drop for AvDict {
    fn drop(&mut self) {
        unsafe {
            av_dict_free(&raw mut self.0);
        }
    }
}

/// Own a codec context until the stream has opened and its parameters have
/// been copied. In particular a rejected hardware session may be retried.
struct PendingCodec(*mut AVCodecContext);

impl Drop for PendingCodec {
    fn drop(&mut self) {
        unsafe { avcodec_free_context(&raw mut self.0) };
    }
}

#[derive(Clone)]
pub struct Stream {
    pub(crate) st: *mut AVStream,
    pub(crate) enc: *mut AVCodecContext,
    pub(crate) variant: StreamVariant,
}

unsafe impl Send for Stream {}
unsafe impl Sync for Stream {}

/// Returns the list of values the encoder supports for `config`, or `None` when the
/// encoder accepts any value (or libav can't tell).
///
/// # Safety
/// `T` must match the element type libav documents for `config`.
unsafe fn supported_codec_config<'a, T>(
    codec: *const AVCodec,
    config: AVCodecConfig,
) -> Option<&'a [T]> {
    unsafe {
        let mut configs: *const std::ffi::c_void = std::ptr::null();
        let mut count = 0;
        let ret = avcodec_get_supported_config(
            std::ptr::null(),
            codec,
            config,
            0,
            &raw mut configs,
            &raw mut count,
        );

        if ret < 0 || configs.is_null() || count <= 0 {
            return None;
        }

        Some(std::slice::from_raw_parts(
            configs.cast::<T>(),
            count as usize,
        ))
    }
}

pub unsafe fn validate_sample_rate_fits_codec(codec: *const AVCodec, sample_rate: i32) -> i32 {
    let supported =
        unsafe { supported_codec_config::<i32>(codec, AVCodecConfig::AV_CODEC_CONFIG_SAMPLE_RATE) };

    match supported {
        Some(rates) if !rates.contains(&sample_rate) => rates[0],
        _ => sample_rate,
    }
}

/// The requested sample format if the encoder takes it, otherwise one `fill_from_stereo` can
/// write (libopus, for example, only accepts `flt` and `s16`).
unsafe fn fit_sample_format(codec: *const AVCodec, requested: AVSampleFormat) -> AVSampleFormat {
    use AVSampleFormat::*;
    let supported = unsafe {
        supported_codec_config::<AVSampleFormat>(
            codec,
            AVCodecConfig::AV_CODEC_CONFIG_SAMPLE_FORMAT,
        )
    };

    match supported {
        Some(formats) if !formats.contains(&requested) => [
            AV_SAMPLE_FMT_FLTP,
            AV_SAMPLE_FMT_FLT,
            AV_SAMPLE_FMT_S16,
            AV_SAMPLE_FMT_S16P,
            AV_SAMPLE_FMT_S32,
            AV_SAMPLE_FMT_S32P,
        ]
        .into_iter()
        .find(|format| formats.contains(format))
        .unwrap_or(formats[0]),
        _ => requested,
    }
}

/// The pixel formats the encoder takes, `None` when it accepts any (or libav can't tell).
pub(crate) unsafe fn supported_pixel_formats<'a>(
    codec: *const AVCodec,
) -> Option<&'a [AVPixelFormat]> {
    unsafe {
        supported_codec_config::<AVPixelFormat>(codec, AVCodecConfig::AV_CODEC_CONFIG_PIX_FORMAT)
    }
}

unsafe fn is_pixel_format_supported(codec: *const AVCodec, pixel_format: AVPixelFormat) -> bool {
    unsafe { supported_pixel_formats(codec) }.is_none_or(|formats| formats.contains(&pixel_format))
}

/// The options of the encoders fframes knows, when `EncoderOptions::codec_params` is not set.
fn default_codec_options(encoder: &str) -> Option<&'static [(&'static str, &'static str)]> {
    match encoder {
        "libx264" => Some(&[
            ("preset", "ultrafast"),
            ("tune", "animation"),
            // `bf`, the option of libav: libx264 has no `bframes` option.
            ("bf", "2"),
            ("crf", "23"),
        ]),
        "libx265" => Some(&[
            ("x265-params", "log-level=none"),
            ("preset", "ultrafast"),
            ("tune", "animation"),
            ("crf", "23"),
        ]),
        // libvpx is tuned for size by default. Without a bitrate or `crf` it uses CRF 32.
        "libvpx-vp9" => Some(&[("deadline", "realtime"), ("cpu-used", "5")]),
        _ => None,
    }
}

/// Resolve video options before opening the encoder or adjusting an x265 worker pool.
pub(super) fn video_codec_options<'a>(
    encoder: &str,
    options: &EncoderOptions<'a>,
) -> Option<&'a [(&'a str, &'a str)]> {
    if let Some(params) = options.codec_params {
        return Some(params);
    }

    // CRF takes precedence over the target bitrate in libx264 and libx265.
    // Keep it last in the defaults so we can omit just that option.
    let defaults = default_codec_options(encoder)?;
    Some(match defaults {
        [params @ .., ("crf", _)] if options.bitrate.is_some_and(|bps| bps > 0) => params,
        _ => defaults,
    })
}

#[test]
fn a_positive_bitrate_replaces_only_the_default_crf() {
    for encoder in ["libx264", "libx265"] {
        let mut options = EncoderOptions::default();
        let defaults = video_codec_options(encoder, &options).unwrap();
        assert!(defaults.contains(&("crf", "23")));
        options.bitrate = Some(0);
        assert_eq!(video_codec_options(encoder, &options).unwrap(), defaults);

        options.bitrate = Some(1_000_000);
        let mut expected = defaults.to_vec();
        expected.retain(|(key, _)| *key != "crf");
        assert_eq!(video_codec_options(encoder, &options).unwrap(), expected);

        let explicit = &[("crf", "27")];
        options.codec_params = Some(explicit);
        assert_eq!(video_codec_options(encoder, &options).unwrap(), explicit);
    }
}

unsafe fn encoder_name<'a>(codec: *const AVCodec) -> std::borrow::Cow<'a, str> {
    unsafe {
        if (*codec).name.is_null() {
            std::borrow::Cow::Borrowed("unknown")
        } else {
            CStr::from_ptr((*codec).name).to_string_lossy()
        }
    }
}

/// Opens the encoder with `options` and warns about the options that are not options of
/// this encoder: libav leaves them in the dictionary and goes on. A failure carries the
/// error line of libav.
unsafe fn open_encoder(
    c: *mut AVCodecContext,
    codec: *const AVCodec,
    options: &[(&str, &str)],
) -> RenderEncodingResult<()> {
    unsafe {
        let name = encoder_name(codec);
        for (option, value) in open_encoder_reporting(c, codec, options)? {
            crate::log::warn!(
                "the encoder {name} has no option \"{option}\": {option}={value} is ignored"
            );
        }
        Ok(())
    }
}

/// Opens the encoder and returns the options that are not options of it.
unsafe fn open_encoder_reporting(
    c: *mut AVCodecContext,
    codec: *const AVCodec,
    options: &[(&str, &str)],
) -> RenderEncodingResult<Vec<(String, String)>> {
    unsafe {
        let mut opts = AvDict::from_pairs(options)?;

        crate::media::libav_log::clear_last_error();
        let status = avcodec_open2(c, codec, opts.as_mut_ptr());
        if status < 0 {
            return Err(super::encoder::ffmpeg_error_with_cause(status));
        }

        Ok(opts.entries())
    }
}

/// The debug log of an encoder and what it is opened with (`-v`). A render opens one video
/// encoder per segment with the same options: those are logged once.
unsafe fn log_encoder(codec: *const AVCodec, options: impl FnOnce() -> String) {
    static LAST: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

    if !crate::log::debug_enabled(module_path!()) {
        return;
    }
    let name = unsafe { encoder_name(codec) };
    let message = format!("encoder {name}: {}", options());
    if let Ok(mut last) = LAST.lock() {
        if *last == message {
            return;
        }
        last.clone_from(&message);
    }
    crate::log::debug!("{message}");
}

/// `prores_ks` takes libav's `bit_rate` without using it for rate control.
fn ignores_bitrate(encoder: &str, options: &EncoderOptions) -> bool {
    encoder == "prores_ks"
        && options.bitrate.is_some_and(|rate| rate > 0)
        && !options
            .codec_params
            .unwrap_or_default()
            .iter()
            .any(|(key, _)| matches!(*key, "bits_per_mb" | "global_quality"))
}

#[test]
fn prores_ignores_a_bitrate_without_a_macroblock_budget() {
    let mut options = EncoderOptions {
        bitrate: Some(9_000),
        ..Default::default()
    };
    assert!(ignores_bitrate("prores_ks", &options));
    assert!(!ignores_bitrate("libx264", &options));
    options.codec_params = Some(&[("bits_per_mb", "1024")]);
    assert!(!ignores_bitrate("prores_ks", &options));
}

/// The encoder named `preferred_encoder`, otherwise the default encoder of `codec_id`.
pub(crate) unsafe fn find_encoder(
    preferred_encoder: Option<&str>,
    codec_id: AVCodecID,
    warn_about_fallback: bool,
) -> RenderEncodingResult<*const AVCodec> {
    unsafe {
        let mut codec = if let Some(encoder) = preferred_encoder {
            let codec_name = CString::new(encoder).map_err(RenderEncodingError::CStringError)?;

            avcodec_find_encoder_by_name(codec_name.as_ptr())
        } else {
            std::ptr::null()
        };

        if codec.is_null() {
            codec = avcodec_find_encoder(codec_id);

            if let Some(preferred_codec_name) = preferred_encoder
                && !codec.is_null()
                && warn_about_fallback
            {
                let found_encoder_name = CStr::from_ptr((*codec).name);

                crate::log::warn!(
                    "can not find the encoder {preferred_codec_name}, using {found_encoder_name}",
                    found_encoder_name =
                        found_encoder_name.to_str().unwrap_or("unknown codec name")
                );
            }
        }

        if codec.is_null() {
            return Err(RenderEncodingError::CannotLocateCodec);
        }

        Ok(codec)
    }
}

/// `prores_ks` takes frames with alpha for every profile, but only the 4444 ones store it.
/// `c` is open: only then it has the profile, which can be automatic.
unsafe fn discards_alpha(c: *const AVCodecContext, codec: *const AVCodec) -> bool {
    unsafe {
        encoder_name(codec) == "prores_ks"
            && (*c).profile < AV_PROFILE_PRORES_4444
            && av_pix_fmt_desc_get((*c).pix_fmt)
                .as_ref()
                .is_some_and(|format| format.flags & AV_PIX_FMT_FLAG_ALPHA as u64 != 0)
    }
}

/// Configures the context of a video encoder for `input` and opens it.
pub(super) unsafe fn open_video_encoder(
    c: *mut AVCodecContext,
    codec: *const AVCodec,
    (width, height, fps): (i32, i32, EncoderRate),
    global_header: bool,
    encoder_options: &EncoderOptions,
    input: &EncoderInput,
    thread_count: i32,
) -> RenderEncodingResult<()> {
    unsafe {
        (*c).codec_id = (*codec).id;
        (*c).width = width;
        (*c).height = height;
        // avcodec_open2 applies codec_params afterwards, so an explicit `threads`
        // option still overrides this default (including `threads=0` for auto).
        (*c).thread_count = thread_count;
        (*c).time_base = fps.time_base();
        if matches!(fps, EncoderRate::Explicit(_)) {
            (*c).framerate = fps.as_av_rate();
        }

        if !is_pixel_format_supported(codec, input.pixel_format) {
            return Err(RenderEncodingError::InvalidPixFmt(input.pixel_format));
        }

        (*c).pix_fmt = input.pixel_format;
        // The encoder shares the frame pool (and with it the device) the backend
        // renders into.
        if let Some(frames) = &input.hw_frames_ctx {
            (*c).hw_frames_ctx = frames.new_ref();
        }
        if let Some(device) = &input.hw_device_ctx {
            (*c).hw_device_ctx = device.new_ref();
        }
        // Every RGBA to YUV path (the built-in yuv420 converter, swscale and
        // the GPU converters of the backends) produces limited range with
        // `input.color_matrix`. Say so: an untagged HD stream is decoded as
        // BT.709, shifting the colors of a BT.601 one. Hardware encoders that
        // are fed RGB surfaces convert with the matrix they are told here.
        let pix_fmt_desc = av_pix_fmt_desc_get(input.pixel_format);
        if !pix_fmt_desc.is_null() && (*pix_fmt_desc).flags & AV_PIX_FMT_FLAG_RGB as u64 == 0 {
            (*c).color_range = AVColorRange::AVCOL_RANGE_MPEG;
            match input.color_matrix {
                YuvMatrix::Bt601 => (*c).colorspace = AVColorSpace::AVCOL_SPC_SMPTE170M,
                // The frames are sRGB, whose primaries are BT.709's. Players treat
                // the BT.709 transfer of an SDR stream as sRGB's display.
                YuvMatrix::Bt709 => {
                    (*c).colorspace = AVColorSpace::AVCOL_SPC_BT709;
                    (*c).color_primaries = AVColorPrimaries::AVCOL_PRI_BT709;
                    (*c).color_trc = AVColorTransferCharacteristic::AVCOL_TRC_BT709;
                }
            }
        }
        (*c).gop_size = encoder_options.gop_size;
        (*c).qmin = encoder_options.qmin;
        // Most devices have no maximum quantizer in VideoToolbox, and libav logs that it
        // ignores the value. The default of `EncoderOptions` is no request for one.
        if !(encoder_name(codec).ends_with("_videotoolbox")
            && encoder_options.qmax == EncoderOptions::default().qmax)
        {
            (*c).qmax = encoder_options.qmax;
        }
        (*c).qcompress = encoder_options.qcompress;
        (*c).max_qdiff = encoder_options.max_qdiff;
        (*c).bit_rate_tolerance = encoder_options.bitrate_tolerance;

        if let Some(video_bitrate) = encoder_options.bitrate {
            (*c).bit_rate = video_bitrate;
        }

        if global_header {
            (*c).flags |= AV_CODEC_FLAG_GLOBAL_HEADER as i32;
        }

        let codec_options = video_codec_options(&encoder_name(codec), encoder_options);

        log_encoder(codec, || {
            let AVRational { num, den } = fps.as_av_rate();
            format!(
                "{width}x{height} at {num}/{den} fps, {:?} ({:?}), {}, threads {thread_count}, bitrate {}, gop {}, q {}..{}, options {:?}",
                input.pixel_format,
                input.color_matrix,
                if input.hw_frames_ctx.is_some() {
                    "hardware frames"
                } else {
                    "software frames"
                },
                encoder_options.bitrate.map_or_else(
                    || "of the encoder".to_owned(),
                    |bitrate| bitrate.to_string()
                ),
                (*c).gop_size,
                (*c).qmin,
                (*c).qmax,
                codec_options.unwrap_or(&[]),
            )
        });

        open_encoder(c, codec, codec_options.unwrap_or(&[]))?;
        if discards_alpha(c, codec) {
            crate::log::warn!(
                "this prores_ks profile discards the alpha channel, use the profile 4444 or 4444xq"
            );
        }
        Ok(())
    }
}

impl Stream {
    /// Can't implement this as a trait cause it needs to be called in specific order
    pub fn free(&mut self) {
        unsafe {
            // in case encoder is not needed (remux) we won't allocate the encoder
            if !self.enc.is_null() {
                avcodec_free_context(&raw mut self.enc);
            }
        }
    }

    pub unsafe fn get_frames_in_stream(&self) -> i64 {
        unsafe { (*self.st).nb_frames }
    }

    unsafe fn prepare_stream_codec(
        preferred_encoder: Option<&str>,
        codec_id: AVCodecID,
        oc: *mut AVFormatContext,
    ) -> RenderEncodingResult<(*const AVCodec, *mut AVStream, PendingCodec)> {
        unsafe {
            let codec = find_encoder(preferred_encoder, codec_id, true)?;

            let st = avformat_new_stream(oc, std::ptr::null_mut());
            if st.is_null() {
                return Err(RenderEncodingError::CantAllocate(
                    "output stream".to_owned(),
                ));
            }
            (*st).id = ((*oc).nb_streams - 1) as i32;
            let c = avcodec_alloc_context3(codec);
            if c.is_null() {
                return Err(RenderEncodingError::CantAllocate(
                    "encoding context".to_owned(),
                ));
            }

            Ok((codec, st, PendingCodec(c)))
        }
    }

    pub(super) unsafe fn make_video(
        width: i32,
        height: i32,
        fps: EncoderRate,
        oc: *mut AVFormatContext,
        encoder_options: &EncoderOptions,
        input: &EncoderInput,
        thread_count: i32,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            let (codec, st, mut context) = Self::prepare_stream_codec(
                encoder_options.preferred_encoder,
                encoder_options
                    .codec
                    .unwrap_or((*(*oc).oformat).video_codec),
                oc,
            )?;
            let c = context.0;

            (*st).time_base = fps.time_base();
            if matches!(fps, EncoderRate::Explicit(_)) {
                (*st).avg_frame_rate = fps.as_av_rate();
            }
            open_video_encoder(
                c,
                codec,
                (width, height, fps),
                (*(*oc).oformat).flags & AVFMT_GLOBALHEADER != 0,
                encoder_options,
                input,
                thread_count,
            )?;
            // `time_base` in `codec_params` would retime the video.
            let base = (*c).time_base;
            if let EncoderRate::Explicit(rate) = fps
                && FrameRate::new(base.den, base.num) != Some(rate)
            {
                return Err(RenderEncodingError::InvalidArgument(format!(
                    "encoder time_base={}/{} for {rate} fps",
                    base.num, base.den
                )));
            }
            ffmpeg_loggable_action!(avcodec_parameters_from_context((*st).codecpar, c));

            if let Some((tag, options)) = encoder_options.tag.zip((*st).codecpar.as_mut()) {
                options.codec_tag = tag as u32;
            }

            if ignores_bitrate(&encoder_name(codec), encoder_options) {
                crate::log::warn!(
                    "prores_ks ignores the requested bitrate, set bits_per_mb in codec_params instead"
                );
            }

            Ok(Stream {
                st,
                enc: std::mem::take(&mut context.0),
                variant: StreamVariant::Video,
            })
        }
    }

    pub(crate) unsafe fn make_audio(
        oc: *mut AVFormatContext,
        encoder_options: &EncoderOptions,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            let (codec, st, mut context) = Self::prepare_stream_codec(
                encoder_options.preferred_encoder,
                encoder_options
                    .codec
                    .unwrap_or((*(*oc).oformat).audio_codec),
                oc,
            )?;
            let c = context.0;

            let sample_rate = encoder_options.sample_rate as i32;
            let validated_sample_rate = validate_sample_rate_fits_codec(codec, sample_rate);
            if validated_sample_rate != sample_rate {
                crate::log::warn!(
                    "the audio encoder does not support the sample rate {sample_rate}, using {validated_sample_rate}",
                );
            }

            (*c).sample_fmt = fit_sample_format(codec, encoder_options.sample_format);
            (*c).sample_rate = validated_sample_rate;
            (*c).bit_rate = encoder_options.bitrate.unwrap_or(192_000);
            (*st).time_base = AVRational {
                num: 1,
                den: validated_sample_rate,
            };

            (*c).ch_layout = STEREO_CH_LAYOUT;

            log_encoder(codec, || {
                format!(
                    "{validated_sample_rate} Hz stereo, {:?}, bitrate {}, options {:?}",
                    (*c).sample_fmt,
                    (*c).bit_rate,
                    encoder_options.codec_params.unwrap_or(&[]),
                )
            });

            open_encoder(c, codec, encoder_options.codec_params.unwrap_or(&[]))?;
            ffmpeg_loggable_action!(avcodec_parameters_from_context((*st).codecpar, c));

            if let Some((tag, options)) = encoder_options.tag.zip((*st).codecpar.as_mut()) {
                options.codec_tag = tag as u32;
            }

            Ok(Stream {
                st,
                enc: std::mem::take(&mut context.0),
                variant: StreamVariant::Audio,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requested_video_codec_replaces_the_one_of_the_container() {
        let options = EncoderOptions {
            codec: Some(AVCodecID::AV_CODEC_ID_FFV1),
            ..Default::default()
        };
        let info = crate::VideoEncoderInfo::for_output("out.mkv".as_ref(), (64, 48, 30), &options)
            .unwrap();
        assert_eq!(info.name(), "ffv1");

        unsafe {
            let mut oc = std::ptr::null_mut();
            let format = c"matroska".as_ptr();
            avformat_alloc_output_context2(&raw mut oc, std::ptr::null(), format, std::ptr::null());
            let input = EncoderInput::for_options(&options);
            let mut stream =
                Stream::make_video(64, 48, EncoderRate::Integer(30), oc, &options, &input, 1)
                    .unwrap();
            assert_eq!((*stream.enc).codec_id, AVCodecID::AV_CODEC_ID_FFV1);
            stream.free();
            avformat_free_context(oc);
        }
    }

    #[test]
    fn only_prores_4444_keeps_alpha() {
        for (profile, discards) in [("hq", true), ("auto", false), ("4444", false)] {
            let options = EncoderOptions {
                pixel_format: AVPixelFormat::AV_PIX_FMT_YUVA444P10LE,
                codec_params: Some(&[("profile", profile)]),
                ..Default::default()
            };
            let input = EncoderInput::for_options(&options);
            unsafe {
                let codec = avcodec_find_encoder_by_name(c"prores_ks".as_ptr());
                let c = PendingCodec(avcodec_alloc_context3(codec));
                open_video_encoder(
                    c.0,
                    codec,
                    (64, 64, EncoderRate::Integer(24)),
                    false,
                    &options,
                    &input,
                    1,
                )
                .unwrap();
                assert_eq!(discards_alpha(c.0, codec), discards, "{profile}");
            }
        }
    }

    #[test]
    fn make_audio_preserves_codec_tag_after_copying_context_parameters() {
        unsafe {
            let mut oc: *mut AVFormatContext = std::ptr::null_mut();
            let ret = avformat_alloc_output_context2(
                &raw mut oc,
                std::ptr::null(),
                c"mp4".as_ptr(),
                std::ptr::null(),
            );
            assert!(ret >= 0 && !oc.is_null());

            let options = EncoderOptions {
                tag: Some(0x6134_706d), // "mp4a"
                ..Default::default()
            };
            let mut stream = Stream::make_audio(oc, &options).expect("audio stream opens");
            assert_eq!((*(*stream.st).codecpar).codec_tag, 0x6134_706d);

            stream.free();
            avformat_free_context(oc);
        }
    }

    #[test]
    fn a_requested_audio_codec_replaces_the_one_of_the_container() {
        let options = EncoderOptions {
            codec: Some(AVCodecID::AV_CODEC_ID_PCM_F32LE),
            ..Default::default()
        };
        unsafe {
            let mut oc = std::ptr::null_mut();
            let format = c"matroska".as_ptr();
            avformat_alloc_output_context2(&raw mut oc, std::ptr::null(), format, std::ptr::null());
            let mut stream = Stream::make_audio(oc, &options).unwrap();
            assert_eq!((*stream.enc).codec_id, AVCodecID::AV_CODEC_ID_PCM_F32LE);
            stream.free();
            avformat_free_context(oc);
        }
    }
}

#[cfg(all(test, feature = "h264"))]
mod open_encoder_tests {
    use super::*;

    /// Opens libx264 for a 64x64 stream with `options`: the options it does not have.
    fn open(options: &[(&str, &str)]) -> RenderEncodingResult<Vec<(String, String)>> {
        open_with("libx264", AVCodecID::AV_CODEC_ID_H264, options)
    }

    fn open_with(
        encoder: &str,
        codec_id: AVCodecID,
        options: &[(&str, &str)],
    ) -> RenderEncodingResult<Vec<(String, String)>> {
        unsafe {
            let codec = find_encoder(Some(encoder), codec_id, false)
                .unwrap_or_else(|err| panic!("{encoder}: {err}"));
            assert_eq!(encoder_name(codec), encoder);
            let mut c = avcodec_alloc_context3(codec);
            (*c).width = 64;
            (*c).height = 64;
            (*c).time_base = AVRational { num: 1, den: 30 };
            (*c).pix_fmt = AVPixelFormat::AV_PIX_FMT_YUV420P;

            let ignored = open_encoder_reporting(c, codec, options);
            avcodec_free_context(&raw mut c);
            ignored
        }
    }

    #[test]
    fn options_the_encoder_does_not_have_are_reported() {
        // `g` and `bf` are options of every encoder (the GOP size and the B-frames).
        let ignored = open(&[("g", "12"), ("no_such_option", "2"), ("bf", "0")])
            .unwrap_or_else(|err| panic!("open: {err}"));
        assert_eq!(ignored, [("no_such_option".to_owned(), "2".to_owned())]);

        let ignored = open(&[("g", "12"), ("bf", "0")]).unwrap_or_else(|err| panic!("open: {err}"));
        assert!(ignored.is_empty(), "{ignored:?}");
    }

    #[test]
    fn libx264_takes_the_default_options() {
        let ignored = open(default_codec_options("libx264").unwrap())
            .unwrap_or_else(|err| panic!("open: {err}"));
        assert!(ignored.is_empty(), "{ignored:?}");
    }

    #[cfg(feature = "h265")]
    #[test]
    fn libx265_takes_the_default_options() {
        let ignored = open_with(
            "libx265",
            AVCodecID::AV_CODEC_ID_HEVC,
            default_codec_options("libx265").unwrap(),
        )
        .unwrap_or_else(|err| panic!("open: {err}"));
        assert!(ignored.is_empty(), "{ignored:?}");
    }

    #[test]
    fn a_failure_names_the_cause_libav_logged() {
        let error = open(&[("crf", "23"), ("g", "not-a-number")])
            .expect_err("a GOP size that is no number")
            .to_string();
        assert!(error.contains("not-a-number"), "{error}");
    }
}
