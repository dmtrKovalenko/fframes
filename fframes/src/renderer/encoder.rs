use super::{
    FFramesLogger,
    frame_export::{EncoderInput, VideoFrame},
    renderer_error::{self, RenderEncodingError},
    stream,
    stream::Stream,
};
pub use super::{
    encoder_frame::EncoderFrame, pix_fmt::YuvMatrix, renderer_error::RenderEncodingResult,
};
use crate::ffmpeg_sys_fframes::*;
use crate::{FrameRate, RenderOptions, ffmpeg_action};
use std::ops::Range;
use std::path::Path;
use std::{
    ffi::{CStr, CString},
    os::raw::c_char,
    sync::Arc,
};

pub use crate::media::ffmpeg_sys_fframes::{AVPixelFormat, MKTAG};

#[inline(always)]
#[allow(non_snake_case)]
pub const fn FFMPEG_AVERROR(e: std::os::raw::c_int) -> std::os::raw::c_int {
    -e
}

/// Writes the container header. With `faststart`, MP4, M4V, MOV and 3GP files get the
/// `moov` atom moved to the front (`movflags +faststart`, a second pass over
/// the file when the trailer is written) so browsers and NLEs can start
/// playback before the whole file is downloaded.
pub(crate) unsafe fn write_header(
    encoder: &mut Encoder,
    faststart: bool,
) -> Result<(), renderer_error::RenderEncodingError> {
    unsafe {
        let oc = encoder.oc;
        let format_name_ptr = (*(*oc).oformat).name;
        let format_name = if format_name_ptr.is_null() {
            std::borrow::Cow::Borrowed("")
        } else {
            CStr::from_ptr(format_name_ptr).to_string_lossy()
        };

        let mut opts: *mut AVDictionary = std::ptr::null_mut();
        // "ipod" is the muxer of .m4v files.
        if faststart
            && ["mp4", "mov", "3gp", "ipod"]
                .iter()
                .any(|container| format_name.contains(container))
        {
            let key = CString::new("movflags").unwrap();
            let value = CString::new("+faststart").unwrap();
            av_dict_set(&raw mut opts, key.as_ptr(), value.as_ptr(), 0);
        }

        if needs_mpeg4_colr(&format_name, &*(*encoder.video_stream.st).codecpar) {
            let key = c"movflags".as_ptr();
            // libav calls the flag experimental, and an unknown one fails the header.
            let flag = av_opt_find((*oc).priv_data, c"write_colr".as_ptr(), key, 0, 0);
            if !flag.is_null() {
                av_dict_set(&raw mut opts, key, c"+write_colr".as_ptr(), AV_DICT_APPEND);
            }
        }

        crate::media::libav_log::clear_last_error();
        let status = avformat_write_header(oc, &raw mut opts);
        av_dict_free(&raw mut opts);

        if status < 0 {
            return Err(ffmpeg_error_with_cause(status));
        }

        encoder.header_written = true;
        Ok(())
    }
}

/// MPEG-4 Visual has no matrix in its bitstream, and libav leaves out the `colr` atom unless
/// primaries and transfer are set too. Segments need it as well: the final file takes its
/// parameters from the first one.
fn needs_mpeg4_colr(format: &str, par: &AVCodecParameters) -> bool {
    matches!(format, "mp4" | "mov")
        && par.codec_id == AVCodecID::AV_CODEC_ID_MPEG4
        && par.color_space == AVColorSpace::AVCOL_SPC_SMPTE170M
}

/// The error of a failed libav call: what the code means and the last error line libav
/// logged on this thread, which names the cause (an option, a size, a missing device).
/// Call `libav_log::clear_last_error` before the libav call, or the line is of another call.
pub(crate) fn ffmpeg_error_with_cause(code: i32) -> RenderEncodingError {
    let description = av_error_to_string(code);
    RenderEncodingError::FFmpegError(
        code,
        match crate::media::libav_log::take_last_error() {
            Some(cause) => format!("{description}: {cause}"),
            None => description,
        },
    )
}

pub fn av_error_to_string(errnum: i32) -> String {
    let mut errbuf = [0 as c_char; AV_ERROR_MAX_STRING_SIZE];
    unsafe {
        if av_strerror(errnum, errbuf.as_mut_ptr(), AV_ERROR_MAX_STRING_SIZE) < 0 {
            return "Unknown error".to_string();
        }

        CStr::from_ptr(errbuf.as_ptr())
            .to_string_lossy()
            .to_string()
    }
}

/// Copies the colors the encoder context is tagged with onto `frame`.
///
/// Some encoders write them into the bitstream from the frame, not from the context:
/// `prores_ks` puts primaries, transfer and matrix into every frame header, and `FFmpeg`
/// converts an untagged frame with BT.601 whatever the stream says. Pooled frames are
/// reused, so this runs on every send.
unsafe fn tag_frame_colors(enc: *const AVCodecContext, frame: *mut AVFrame) {
    unsafe {
        if (*enc).color_range != AVColorRange::AVCOL_RANGE_UNSPECIFIED {
            (*frame).color_range = (*enc).color_range;
        }
        if (*enc).colorspace != AVColorSpace::AVCOL_SPC_UNSPECIFIED {
            (*frame).colorspace = (*enc).colorspace;
        }
        if (*enc).color_primaries != AVColorPrimaries::AVCOL_PRI_UNSPECIFIED {
            (*frame).color_primaries = (*enc).color_primaries;
        }
        if (*enc).color_trc != AVColorTransferCharacteristic::AVCOL_TRC_UNSPECIFIED {
            (*frame).color_trc = (*enc).color_trc;
        }
    }
}

#[derive(Debug, Clone)]
pub struct EncoderOptions<'a> {
    /// The codec of the stream, the default one of the container if not set. An available
    /// `preferred_encoder` takes precedence, whatever codec it encodes.
    pub codec: Option<AVCodecID>,
    /// If several encoders available for the specified codec and/or container format here you can
    /// specify the ffmpeg-compatible name of the encoder that should be used. If nothing provided
    /// fallback toe the first available encoder for the specified output format.
    pub preferred_encoder: Option<&'a str>,
    /// Pixel format used to store encoded frames. A format the encoder does not take is an error.
    /// An explicit `profile` in [`Self::codec_params`] has to support it.
    ///
    /// Ignored for audio streams.
    /// @default `AV_PIX_FMT_YUV420P`
    pub pixel_format: AVPixelFormat,
    /// The matrix the rendered RGB is converted to YUV with, and the colors the stream is
    /// tagged with. `YuvMatrix::Bt709` is the usual choice for HD video.
    ///
    /// Ignored for audio streams and for pixel formats that are not YUV.
    /// @default `YuvMatrix::Bt601`
    pub color_matrix: YuvMatrix,
    /// Sample format used to store encoded audio frame. By default equals to `AvSampleFormat::AV_SAMPLE_FMT_FLTP`
    /// Ignored for video streams.
    ///
    /// @default `AV_SAMPLE_FMT_FLTP`
    pub sample_format: AVSampleFormat,
    /// Target audio bitrate in bits,
    /// For video streams sometimes may not be needed and set dynamically based on the other codec
    /// params, like crf for libx264 and libx265.
    /// If not provided 192kb used for audios streams and set dynamically for video streams.
    pub bitrate: Option<i64>,
    /// Number of bits the bitstream is allowed to diverge from the reference.
    /// @default 0
    pub bitrate_tolerance: i32,
    /// Minimum quantizer
    /// @default 10
    pub qmin: i32,
    /// Maximum quantizer
    /// @default 51
    pub qmax: i32,
    ///  amount of qscale change between easy & hard scenes (0.0-1.0)
    pub qcompress: f32,
    /// maximum quantizer difference between frames
    /// @default 4
    pub max_qdiff: i32,
    /// Maximum group of pictures (GOP) size in frames.
    ///
    /// The built-in `libx265` settings use closed GOPs so readers seeking just
    /// before a keyframe can still reach the preceding frames. This can reduce
    /// compression efficiency. Setting [`Self::codec_params`] replaces these
    /// settings. Include `("flags", "+cgop")` to keep closed GOPs or
    /// `("x265-params", "open-gop=1")` to request open GOPs.
    /// @default 24
    pub gop_size: i32,
    /// The shortest part of the video encoded as a separate encoder run (see
    /// [`EncoderOptions::min_segment_frames`]). `None` keeps parts at most a second long so
    /// they encode in parallel.
    ///
    /// Every part is a fresh encoder: rate control that spans frames, such as an x264
    /// bitrate cap (`maxrate` + `bufsize`), starts over in each one, so a cap holds only
    /// within a part. Set this to the video's length in frames (or more) to encode it in
    /// one run when a cap must hold across the whole file.
    /// @default `None`
    pub segment_frames: Option<usize>,
    /// Specify the resulting sample rate of the audio stream (ignored for video streams)
    /// @default 44100
    pub sample_rate: usize,
    /// Dynamic set of options specific to encoder. Every encoder accepts its own purely dynamic set of options, e.g.
    /// the most popular example for h264 & h265 codecs are options like `-crf 18 -tune animation -preset ultrafast`.
    ///
    /// Intermediate segments encode in parallel and default to one codec thread each.
    /// Override this with `("threads", "N")`, or `("threads", "0")` for automatic sizing.
    /// libvpx-vp9 segments share the threads of the machine when there are fewer segments
    /// than threads. The encoded video is the same with any number of threads.
    /// On the CPU backend, eight or more concurrent libx265 encoders also default
    /// to four row workers per encoder. An explicit `threads` or `x265-params`
    /// setting for the pool takes precedence.
    ///
    /// `prores_ks` ignores [`EncoderOptions::bitrate`], set `("bits_per_mb", "1024")` instead.
    ///
    /// You can pass this set of options like:
    /// ```rust
    /// let encoder_options = fframes_renderer::EncoderOptions { codec_params: Some(&[("crf", "23"), ("tune", "animation"), ("preset", "ultrafast")]),
    ///     ..Default::default()
    /// };
    /// ```
    ///
    /// Find available set of options for your codec using
    /// ```sh
    /// ffmpeg -h encoder={your_codec_name} -v quiet
    /// ```
    ///
    /// ## Safety
    /// ### Libav can have segmentation fault if some options are invalid or the value is not correct.
    /// ### So it is very important to validate the function parameters before usage
    /// ### because segfaults **won't be caught** by fframes.
    pub codec_params: Option<&'a [(&'a str, &'a str)]>,
    /// Tag used to identify the stream in the output file. It does not select an encoder.
    /// To create a tag use the `MKTAG!` macro, e.g. for HEVC that Apple players take:
    ///
    /// ```rust
    /// use fframes::{EncoderOptions, MKTAG, ffmpeg_sys_fframes::AVCodecID};
    ///
    /// let video_encoder_options = EncoderOptions {
    ///     codec: Some(AVCodecID::AV_CODEC_ID_HEVC),
    ///     tag: Some(MKTAG!('h', 'v', 'c', '1')),
    ///     ..Default::default()
    /// };
    /// ```
    pub tag: Option<isize>,
}

impl EncoderOptions<'_> {
    /// Split video for concurrent rendering taking into account the GOP size
    /// to make sure that individual chunks are never less than 2xGOP size.
    /// The shortest part of a video the renderers encode separately. Every part starts
    /// with a keyframe, so it is never shorter than a GOP or than a second of video,
    /// whichever is smaller, unless [`EncoderOptions::segment_frames`] sets it.
    pub fn min_segment_frames(&self, fps: usize) -> usize {
        match self.segment_frames {
            Some(frames) => frames.max(1),
            None => (self.gop_size.max(1) as usize).min(fps.max(1)),
        }
    }

    pub fn split_gop_chunks(
        &self,
        duration_in_frames: usize,
        concurrency: usize,
    ) -> Vec<Range<usize>> {
        let gop_size = self.gop_size as usize;
        let min_chunk = 2 * gop_size;

        if duration_in_frames < min_chunk {
            #[allow(clippy::single_range_in_vec_init)]
            return vec![0..duration_in_frames];
        }

        let max_possible_chunks = duration_in_frames / min_chunk;
        let actual_chunks = concurrency.min(max_possible_chunks).max(1);
        let chunk_size = duration_in_frames.div_ceil(actual_chunks);

        let mut chunks = vec![];
        let mut prev_chunk = 0;

        while prev_chunk < duration_in_frames {
            let remaining = duration_in_frames - prev_chunk;
            if remaining > chunk_size {
                chunks.push(prev_chunk..prev_chunk + chunk_size);
                prev_chunk += chunk_size;
            } else {
                chunks.push(prev_chunk..prev_chunk + remaining);
                prev_chunk += remaining;
            }
        }
        chunks
    }
}

impl Default for EncoderOptions<'_> {
    fn default() -> Self {
        Self {
            bitrate: None,
            bitrate_tolerance: 0,
            codec: None,
            color_matrix: YuvMatrix::Bt601,
            codec_params: None,
            gop_size: 24,
            segment_frames: None,
            max_qdiff: 4,
            pixel_format: AVPixelFormat::AV_PIX_FMT_YUV420P,
            preferred_encoder: None,
            qcompress: 0.6,
            qmax: 60,
            qmin: 15,
            sample_format: AVSampleFormat::AV_SAMPLE_FMT_FLTP,
            sample_rate: 44100,
            tag: None,
        }
    }
}

pub struct Encoder {
    pub video_stream: stream::Stream,
    pub audio_stream: Option<stream::Stream>,
    pub(crate) oc: *mut AVFormatContext,
    pub(crate) header_written: bool,
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            if !self.oc.is_null() {
                // Nothing is flushed here (and `Stream::free` sends no end of stream):
                // `flush_stream` already wrote every packet of a finished stream, and for an
                // unfinished one (a render that failed) libx264 would encode its whole
                // lookahead only to throw it away.
                // An encoder can fail after the device session opened. Release
                // it on every exit, but never write a trailer without a header.
                if self.header_written {
                    av_write_trailer(self.oc);
                }
                self.video_stream.free();

                if let Some(mut audio_stream) = self.audio_stream.take() {
                    audio_stream.free();
                }

                if !(*self.oc).metadata.is_null() {
                    av_dict_free(&raw mut (*self.oc).metadata);
                }

                if !(*self.oc).pb.is_null() {
                    avio_closep(&raw mut (*self.oc).pb);
                }

                avformat_free_context(self.oc);
            }
        }
    }
}

/// What an [`Encoder`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncoderOutput {
    /// The file the user asked for.
    Final { with_audio: bool },
    /// A per-thread chunk that is concatenated into the final file later.
    /// It never carries audio and skips the `faststart` rewrite pass.
    IntermediateChunk,
}

impl Encoder {
    pub unsafe fn new(
        output: EncoderOutput,
        width: i32,
        height: i32,
        fps: i32,
        filename: &Path,
        render_options: &RenderOptions,
        logger: &Arc<dyn FFramesLogger>,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            Self::new_with_input(
                output,
                width,
                height,
                fps,
                filename,
                render_options,
                &EncoderInput::for_options(&render_options.video_encoder_options),
                logger,
            )
        }
    }

    /// Like [`Self::new`] at an exact frame rate, for callers that supply the frames. The PTS
    /// of a frame is its index. MP4 and MOV store 1001/30000 s exactly, `WebM` rounds to
    /// milliseconds. [`crate::render`] and the audio timeline keep their integer rate, use
    /// [`FrameRate::sample_at`] to cut the audio.
    ///
    /// ```no_run
    /// use fframes::{Encoder, EncoderFrame, EncoderOutput, FFramesLoggerVariant,
    ///               FrameRate, RenderOptions, make_logger};
    ///
    /// let rate = FrameRate::new(24_000, 1_001).unwrap();
    /// let logger = make_logger(FFramesLoggerVariant::Silent);
    /// unsafe {
    ///     let encoder = Encoder::new_with_frame_rate(
    ///         EncoderOutput::Final { with_audio: false }, 64, 64, rate,
    ///         "out.mp4".as_ref(), &RenderOptions::default(), &logger,
    ///     ).unwrap();
    ///     let mut frame = EncoderFrame::new(&encoder.video_stream).unwrap();
    ///     for i in 0..24 {
    ///         frame.fill_from_rgba_pixmap(&[128; 64 * 64 * 4]);
    ///         frame.set_pts(i);
    ///         encoder.send_frame(&encoder.video_stream, &frame).unwrap();
    ///     }
    ///     encoder.flush_stream(&encoder.video_stream).unwrap();
    /// }
    /// ```
    pub unsafe fn new_with_frame_rate(
        output: EncoderOutput,
        width: i32,
        height: i32,
        frame_rate: FrameRate,
        filename: &Path,
        render_options: &RenderOptions,
        logger: &Arc<dyn FFramesLogger>,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            Self::open(
                output,
                (width, height, stream::EncoderRate::Explicit(frame_rate)),
                filename,
                render_options,
                &EncoderInput::for_options(&render_options.video_encoder_options),
                1,
                logger,
            )
        }
    }

    /// Like [`Self::new`] with the video encoder opened for the frames a rendering backend
    /// negotiated (`FFramesRenderBackend::negotiate_encoder_input`).
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn new_with_input(
        output: EncoderOutput,
        width: i32,
        height: i32,
        fps: i32,
        filename: &Path,
        render_options: &RenderOptions,
        input: &EncoderInput,
        logger: &Arc<dyn FFramesLogger>,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            Self::open(
                output,
                (width, height, stream::EncoderRate::Integer(fps)),
                filename,
                render_options,
                input,
                1,
                logger,
            )
        }
    }

    /// Like [`Self::new_with_input`], an intermediate chunk is encoded with `segment_threads`.
    pub(super) unsafe fn open(
        output: EncoderOutput,
        (width, height, fps): (i32, i32, stream::EncoderRate),
        filename: &Path,
        render_options: &RenderOptions,
        input: &EncoderInput,
        segment_threads: i32,
        logger: &Arc<dyn FFramesLogger>,
    ) -> RenderEncodingResult<Self> {
        crate::media::libav_log::install();
        crate::log::raise_libav_level(crate::media::libav_log::level_filter(
            logger.get_libav_log_level(),
        ));
        unsafe {
            let c_filename = super::ffmpeg_helper::c_path(filename)?;
            let mut oc: *mut AVFormatContext = std::ptr::null_mut();

            ffmpeg_action!(
                avformat_alloc_output_context2(
                    &raw mut oc,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    c_filename.as_ptr(),
                ),
                RenderEncodingError::UnknownExtension(filename.to_owned())
            );

            let video_stream = stream::Stream::make_video(
                width,
                height,
                fps,
                oc,
                &render_options.video_encoder_options,
                input,
                // Segments already encode in parallel. Letting each encoder auto-size
                // its own thread pool multiplies both threads and buffered frames.
                match output {
                    EncoderOutput::IntermediateChunk => segment_threads,
                    EncoderOutput::Final { .. } => 0,
                },
            )
            .inspect_err(|_| avformat_free_context(oc))?;
            if logger.should_dump_format_info() || av_log_get_level() >= AV_LOG_INFO {
                av_dump_format(oc, 0, c_filename.as_ptr(), 1);
            }

            let mut encoder = Encoder {
                video_stream,
                audio_stream: None,
                oc,
                header_written: false,
            };
            // `avio_open` truncates the file: open both encoders first.
            if matches!(output, EncoderOutput::Final { with_audio: true }) {
                encoder.audio_stream = Some(Stream::make_audio(
                    oc,
                    &render_options.audio_encoder_options,
                )?);
            }
            ffmpeg_action!(
                avio_open(&raw mut (*oc).pb, c_filename.as_ptr(), AVIO_FLAG_WRITE),
                RenderEncodingError::CantOpenFile(filename.to_owned())
            );
            write_header(&mut encoder, matches!(output, EncoderOutput::Final { .. }))?;
            Ok(encoder)
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub unsafe fn with_output<T, F: FnMut(&mut Encoder) -> RenderEncodingResult<T>>(
        output: EncoderOutput,
        width: i32,
        height: i32,
        fps: i32,
        filename: &Path,
        render_options: &RenderOptions,
        logger: &Arc<dyn FFramesLogger>,
        inner_fn: &mut F,
    ) -> RenderEncodingResult<T> {
        unsafe {
            let mut encoder =
                Encoder::new(output, width, height, fps, filename, render_options, logger)?;

            inner_fn(&mut encoder)
            // Encoder::drop() will be called here
        }
    }

    pub unsafe fn send_customizable_frame_packet<F: FnMut(*mut AVPacket) -> i32>(
        &self,
        stream: &stream::Stream,
        EncoderFrame {
            av_frame: frame,
            packet,
            ..
        }: &EncoderFrame,
        customize_frame: F,
    ) -> RenderEncodingResult<()> {
        unsafe { Self::send_raw_frame(stream, *frame, *packet, customize_frame) }
    }

    unsafe fn send_raw_frame<F: FnMut(*mut AVPacket) -> i32>(
        stream: &stream::Stream,
        frame: *mut AVFrame,
        packet: *mut AVPacket,
        mut customize_frame: F,
    ) -> RenderEncodingResult<()> {
        unsafe {
            if matches!(stream.variant, stream::StreamVariant::Video) {
                tag_frame_colors(stream.enc, frame);
            }

            let mut status = avcodec_send_frame(stream.enc, frame);

            if status < 0 {
                let error_description = av_error_to_string(status);

                return Err(renderer_error::RenderEncodingError::CantEncodeFrame {
                    error: error_description,
                    pts: Some((*frame).pts),
                });
            }

            while status >= 0 {
                status = avcodec_receive_packet(stream.enc, packet);

                if status == AVERROR_EOF || status == FFMPEG_AVERROR(EAGAIN) {
                    break;
                }

                if status < 0 {
                    let error_description = av_error_to_string(status);
                    return Err(renderer_error::RenderEncodingError::CantEncodeFrame {
                        error: format!("avcodec_receive_packet failed: {error_description}"),
                        pts: Some((*frame).pts),
                    });
                }

                let write_status = customize_frame(packet);
                if write_status < 0 {
                    let error_description = av_error_to_string(write_status);
                    return Err(renderer_error::RenderEncodingError::CantWriteFrame(
                        error_description,
                    ));
                }
                status = write_status;
            }

            Ok(())
        }
    }

    /// Writes a packet whose timestamps are still in the encoder's time base.
    pub(super) unsafe fn write_packet(&self, stream: &Stream, packet: *mut AVPacket) -> i32 {
        unsafe {
            // Some video encoders omit the duration. Even the last frame
            // needs one tick or an MP4 edit list can discard that picture.
            if matches!(stream.variant, stream::StreamVariant::Video) && (*packet).duration == 0 {
                (*packet).duration = 1;
            }
            av_packet_rescale_ts(packet, (*stream.enc).time_base, (*stream.st).time_base);
            (*packet).stream_index = (*stream.st).index;
            av_interleaved_write_frame(self.oc, packet)
        }
    }

    pub unsafe fn send_frame(
        &self,
        stream: &stream::Stream,
        frame: &EncoderFrame,
    ) -> RenderEncodingResult<()> {
        unsafe {
            self.send_customizable_frame_packet(stream, frame, |packet| {
                self.write_packet(stream, packet)
            })
        }
    }

    /// Encodes a frame of the video stream with `pts` in frames and writes the packets
    /// that are ready into the file. `packet` is scratch space that is reused between calls.
    pub unsafe fn send_video_frame(
        &self,
        frame: &VideoFrame,
        pts: i64,
        packet: *mut AVPacket,
    ) -> RenderEncodingResult<()> {
        unsafe {
            let stream = &self.video_stream;
            (*frame.as_ptr()).pts = pts;

            Self::send_raw_frame(stream, frame.as_ptr(), packet, |packet| {
                self.write_packet(stream, packet)
            })
        }
    }

    /// Signals the end of the stream to the codec and writes every packet it still
    /// holds (lookahead, frame threads, B-frames). The stream can not receive frames
    /// afterwards.
    pub unsafe fn flush_stream(&self, stream: &stream::Stream) -> RenderEncodingResult<()> {
        unsafe {
            let status = avcodec_send_frame(stream.enc, std::ptr::null());
            if status < 0 && status != AVERROR_EOF {
                return Err(renderer_error::RenderEncodingError::CantEncodeFrame {
                    error: av_error_to_string(status),
                    pts: None,
                });
            }

            let mut packet = av_packet_alloc();
            let result = loop {
                let status = avcodec_receive_packet(stream.enc, packet);
                if status == AVERROR_EOF || status == FFMPEG_AVERROR(EAGAIN) {
                    break Ok(());
                }
                if status < 0 {
                    break Err(renderer_error::RenderEncodingError::CantEncodeFrame {
                        error: format!(
                            "avcodec_receive_packet failed: {}",
                            av_error_to_string(status)
                        ),
                        pts: None,
                    });
                }

                let status = self.write_packet(stream, packet);
                if status < 0 {
                    break Err(renderer_error::RenderEncodingError::CantWriteFrame(
                        av_error_to_string(status),
                    ));
                }
            };
            av_packet_free(&raw mut packet);

            result
        }
    }

    /// Finishes the video stream, see [`Self::flush_stream`].
    pub unsafe fn submit_leftover_b_frames(
        &self,
        _frame: &EncoderFrame,
        stream: &stream::Stream,
        _expected_frames_in_stream: usize,
    ) -> RenderEncodingResult<()> {
        unsafe { self.flush_stream(stream) }
    }
}

unsafe impl Send for Encoder {}
unsafe impl Sync for Encoder {}

#[cfg(all(test, feature = "h264"))]
mod tests {
    use super::*;
    use crate::{FFramesLoggerVariant, renderer::fframes_logger::make_logger};

    #[test]
    fn an_audio_encoder_that_does_not_open_preserves_the_existing_output() {
        let path = std::env::temp_dir().join(format!("fframes-audio-{}.mkv", uuid::Uuid::new_v4()));
        std::fs::write(&path, b"existing output").unwrap();
        let options = RenderOptions {
            audio_encoder_options: EncoderOptions {
                codec: Some(AVCodecID::AV_CODEC_ID_NONE),
                ..Default::default()
            },
            ..Default::default()
        };
        let encoder = unsafe {
            Encoder::new(
                EncoderOutput::Final { with_audio: true },
                64,
                64,
                30,
                &path,
                &options,
                &make_logger(FFramesLoggerVariant::Silent),
            )
        };
        assert!(matches!(
            encoder,
            Err(RenderEncodingError::CannotLocateCodec)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), b"existing output");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn mp4_preserves_final_frame_duration() {
        let directory =
            std::env::temp_dir().join(format!("fframes-duration-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("out.mp4");
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let options = RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("preset", "medium"), ("threads", "1")]),
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            {
                let encoder = Encoder::new(
                    EncoderOutput::Final { with_audio: false },
                    64,
                    64,
                    30,
                    &path,
                    &options,
                    &logger,
                )
                .unwrap_or_else(|err| panic!("test encoder: {err}"));
                let mut frame = EncoderFrame::new(&encoder.video_stream)
                    .unwrap_or_else(|err| panic!("test frame: {err}"));
                for pts in 0..4 {
                    frame.fill_from_rgba_pixmap(&[128; 64 * 64 * 4]);
                    frame.set_pts(pts);
                    encoder
                        .send_frame(&encoder.video_stream, &frame)
                        .unwrap_or_else(|err| panic!("test encode: {err}"));
                }
                encoder
                    .flush_stream(&encoder.video_stream)
                    .unwrap_or_else(|err| panic!("test drain: {err}"));
            }
            let filename = CString::new(path.to_str().unwrap()).unwrap();
            let mut input = std::ptr::null_mut();
            assert_eq!(
                avformat_open_input(
                    &raw mut input,
                    filename.as_ptr(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut()
                ),
                0
            );
            assert!(avformat_find_stream_info(input, std::ptr::null_mut()) >= 0);
            let stream = *(*input).streams;
            let frames = av_rescale_q(
                (*stream).duration,
                (*stream).time_base,
                AVRational { num: 1, den: 30 },
            );
            let mut packet = av_packet_alloc();
            let mut count = 0;
            while av_read_frame(input, packet) >= 0 {
                assert_eq!((*packet).flags & AV_PKT_FLAG_DISCARD, 0);
                count += 1;
                av_packet_unref(packet);
            }
            av_packet_free(&raw mut packet);
            avformat_close_input(&raw mut input);
            assert_eq!(count, 4);
            assert_eq!(frames, 4);
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn m4v_index_is_ahead_of_the_media() {
        let path = std::env::temp_dir().join(format!("fframes-{}.m4v", uuid::Uuid::new_v4()));
        let options = RenderOptions::default();
        unsafe {
            let encoder = Encoder::new(
                EncoderOutput::Final { with_audio: false },
                64,
                48,
                30,
                &path,
                &options,
                &make_logger(FFramesLoggerVariant::Silent),
            )
            .unwrap();
            let mut frame = EncoderFrame::new(&encoder.video_stream).unwrap();
            frame.fill_from_rgba_pixmap(&[128; 64 * 48 * 4]);
            frame.set_pts(0);
            encoder.send_frame(&encoder.video_stream, &frame).unwrap();
            encoder.flush_stream(&encoder.video_stream).unwrap();
        }
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        let atom = |name| bytes.windows(4).position(|window| window == name).unwrap();
        assert!(atom(b"moov") < atom(b"mdat"));
    }

    #[test]
    fn dropping_an_unfinished_stream_does_not_encode_its_lookahead() {
        let directory =
            std::env::temp_dir().join(format!("fframes-unfinished-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        // In the first pass libx264 writes a line for every frame it encodes to the stats
        // file, so it shows whether dropping the encoder encoded the frames it was holding.
        let stats = directory.join("x264.stats");
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let options = RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                // `medium` holds 40 frames of lookahead before it encodes the first one
                codec_params: Some(&[
                    ("preset", "medium"),
                    ("threads", "1"),
                    ("flags", "+pass1"),
                    ("stats", stats.to_str().unwrap()),
                ]),
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let encoder = Encoder::new(
                EncoderOutput::IntermediateChunk,
                64,
                64,
                30,
                &directory.join("unfinished.mp4"),
                &options,
                &logger,
            )
            .unwrap_or_else(|err| panic!("test encoder: {err}"));
            let mut frame = EncoderFrame::new(&encoder.video_stream)
                .unwrap_or_else(|err| panic!("test frame: {err}"));
            for pts in 0..8 {
                frame.fill_from_rgba_pixmap(&[128; 64 * 64 * 4]);
                frame.set_pts(pts);
                encoder
                    .send_frame(&encoder.video_stream, &frame)
                    .unwrap_or_else(|err| panic!("test encode: {err}"));
            }
            // a render that failed drops its unfinished segments like this
            drop(encoder);
        }

        let stats = std::fs::read_to_string(&stats).unwrap();
        let encoded = stats.lines().filter(|line| !line.starts_with('#'));
        assert_eq!(encoded.count(), 0);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn parallel_segments_limit_codec_threads_and_allow_overrides() {
        let directory =
            std::env::temp_dir().join(format!("fframes-threads-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let logger = make_logger(FFramesLoggerVariant::Silent);

        for (index, (params, expected)) in [
            (vec![("preset", "veryfast")], 1),
            (vec![("preset", "veryfast"), ("threads", "2")], 2),
        ]
        .into_iter()
        .enumerate()
        {
            let options = RenderOptions {
                video_encoder_options: EncoderOptions {
                    preferred_encoder: Some("libx264"),
                    codec_params: Some(&params),
                    ..Default::default()
                },
                ..Default::default()
            };
            let encoder = unsafe {
                Encoder::new(
                    EncoderOutput::IntermediateChunk,
                    64,
                    64,
                    30,
                    &directory.join(format!("{index}.mp4")),
                    &options,
                    &logger,
                )
            }
            .unwrap_or_else(|err| panic!("failed to open test encoder: {err}"));
            assert_eq!(
                unsafe { (*encoder.video_stream.enc).thread_count },
                expected
            );
        }

        std::fs::remove_dir_all(directory).unwrap();
    }
}

#[cfg(all(test, feature = "h265"))]
mod hevc_tests {
    use super::*;
    use crate::{FFramesLoggerVariant, concatenator::AvPacketAutoFree, make_logger};

    #[test]
    fn default_x265_keyframes_have_no_leading_pictures() {
        let path = std::env::temp_dir().join(format!("fframes-gop-{}.mp4", uuid::Uuid::new_v4()));
        let options = RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx265"),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut packets = Vec::new();
        unsafe {
            {
                let encoder = Encoder::new(
                    EncoderOutput::IntermediateChunk,
                    64,
                    64,
                    24,
                    &path,
                    &options,
                    &make_logger(FFramesLoggerVariant::Silent),
                )
                .unwrap();
                let stream = &encoder.video_stream;
                assert_eq!((*stream.enc).codec_id, AVCodecID::AV_CODEC_ID_HEVC);
                assert_ne!((*stream.enc).flags & AV_CODEC_FLAG_GLOBAL_HEADER as i32, 0);
                let mut frame = EncoderFrame::new(stream).unwrap();
                frame.fill_from_rgba_pixmap(&[128; 64 * 64 * 4]);
                for pts in 0..48 {
                    frame.set_pts(pts);
                    encoder.send_frame(stream, &frame).unwrap();
                }
                encoder.flush_stream(stream).unwrap();
            }
            let filename = CString::new(path.to_str().unwrap()).unwrap();
            let mut input = std::ptr::null_mut();
            assert_eq!(
                avformat_open_input(
                    &raw mut input,
                    filename.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut()
                ),
                0
            );
            let mut packet = AvPacketAutoFree::new();
            while av_read_frame(input, packet.get()) >= 0 {
                let p = packet.get_mut();
                packets.push((p.pts, p.flags & AV_PKT_FLAG_KEY != 0));
                av_packet_unref(p);
            }
            avformat_close_input(&raw mut input);
        }
        std::fs::remove_file(path).unwrap();

        // Seeking just before a keyframe can skip pictures decoded after it.
        assert_eq!(packets.len(), 48);
        let mut keyframes = 0;
        let mut key_pts = 0;
        for (pts, key) in packets {
            if key {
                keyframes += 1;
                key_pts = pts;
            }
            assert!(
                pts >= key_pts,
                "packet PTS {pts} precedes keyframe PTS {key_pts}"
            );
        }
        assert_eq!(keyframes, 2);
    }
}
