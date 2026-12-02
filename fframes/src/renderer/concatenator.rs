use super::{
    encoder::{Encoder, EncoderOptions},
    encoder_frame::EncoderFrame,
    frame_export::{EncoderInput, VideoEncoderInfo},
    renderer_error::{OutputProblem, RenderEncodingError, RenderEncodingResult},
    stream::Stream,
    stream::StreamVariant,
};
pub use crate::ffmpeg_action;
use crate::{AudioTimelineSamples, AudioTimelineUnit, FFramesContext, ResolvedAudioMap};
use crate::{RenderOptions, ffmpeg_sys_fframes::*};
use std::{
    ffi::CString,
    path::{Path, PathBuf},
    sync::Arc,
};

pub struct AvPacketAutoFree {
    av_packet: *mut AVPacket,
}

impl Default for AvPacketAutoFree {
    fn default() -> Self {
        Self::new()
    }
}

impl AvPacketAutoFree {
    pub fn new() -> Self {
        unsafe {
            AvPacketAutoFree {
                av_packet: av_packet_alloc(),
            }
        }
    }

    pub fn get(&mut self) -> *mut AVPacket {
        self.av_packet
    }

    pub fn get_mut(&mut self) -> &mut AVPacket {
        unsafe { &mut *self.av_packet }
    }
}

unsafe impl Send for AvPacketAutoFree {}

impl Drop for AvPacketAutoFree {
    fn drop(&mut self) {
        unsafe {
            av_packet_free(&raw mut self.av_packet);
        }
    }
}

pub(super) unsafe fn open_file_stream(
    filename: &Path,
    input_format_ctx: &mut *mut AVFormatContext,
    codec_type: AVMediaType,
) -> RenderEncodingResult<*mut AVStream> {
    unsafe {
        let input_file = CString::new(filename.to_string_lossy().as_ref())
            .map_err(RenderEncodingError::CStringError)?;

        ffmpeg_action!(
            avformat_open_input(
                input_format_ctx,
                input_file.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ),
            RenderEncodingError::CantOpenFile(filename.to_owned())
        );

        ffmpeg_action!(
            avformat_find_stream_info(*input_format_ctx, std::ptr::null_mut()),
            RenderEncodingError::CantOpenFile(filename.to_owned())
        );

        let streams = std::slice::from_raw_parts_mut(
            (*(*input_format_ctx)).streams,
            (*(*input_format_ctx)).nb_streams as usize,
        );

        let mut input_stream = std::ptr::null_mut();
        for stream in streams {
            let codec = (*stream.to_owned()).codecpar;

            if (*codec).codec_type == codec_type {
                input_stream = *stream;
                break;
            }
        }

        if input_stream.is_null() {
            Err(RenderEncodingError::MissingVideoStreamInFile(
                filename.to_owned(),
            ))
        } else {
            Ok(input_stream)
        }
    }
}

/// Subsequent H.264/HEVC MP4 segments can be copied using their sample tables.
/// The first segment is still probed to obtain the complete output codec parameters.
unsafe fn can_copy_segment_from_header(
    input: *const AVFormatContext,
    output_video: *const AVStream,
) -> bool {
    unsafe {
        if (*input).iformat != av_find_input_format(c"mov".as_ptr()) || (*input).nb_streams != 1 {
            return false;
        }

        let stream = &**(*input).streams;
        let codec = &*stream.codecpar;
        let output_codec = &*(*output_video).codecpar;
        codec.codec_type == AVMediaType::AVMEDIA_TYPE_VIDEO
            && matches!(
                codec.codec_id,
                AVCodecID::AV_CODEC_ID_H264 | AVCodecID::AV_CODEC_ID_HEVC
            )
            && codec.codec_id == output_codec.codec_id
            && codec.width == output_codec.width
            && codec.height == output_codec.height
            && codec.extradata_size > 0
            && stream.time_base.num > 0
            && stream.time_base.den > 0
            && stream.start_time != AV_NOPTS_VALUE
            && stream.nb_frames > 0
    }
}

/// The step of opening the final file that failed.
enum OutputStage {
    Container,
    VideoStream,
    AudioEncoder,
    File,
    Header,
}

/// Where the video stream of the final file takes its parameters from.
enum FinalVideo<'a> {
    /// An encoded segment whose packets are copied into the file.
    Segment(*const AVStream),
    /// An encoder opened like the encoders of the segments, before a segment exists.
    Encoder {
        size: (i32, i32, i32),
        options: &'a EncoderOptions<'a>,
        input: &'a EncoderInput,
    },
    /// No video stream at all.
    None,
}

/// Opens the final file: the container for `output`, the video stream, the audio encoder
/// and the file itself, then writes the header. The render and the check before it
/// ([`preflight_output`]) both open the file here, so the check finds what the render
/// would run into.
unsafe fn open_final_output(
    output: &Path,
    render_options: &RenderOptions,
    video: FinalVideo<'_>,
    warn: bool,
) -> Result<Encoder, (OutputStage, RenderEncodingError)> {
    unsafe {
        let output_file = CString::new(output.to_string_lossy().as_ref())
            .map_err(|err| (OutputStage::File, RenderEncodingError::CStringError(err)))?;
        let mut oc: *mut AVFormatContext = std::ptr::null_mut();
        let status = avformat_alloc_output_context2(
            &raw mut oc,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            output_file.as_ptr(),
        );
        if status < 0 || oc.is_null() {
            return Err((
                OutputStage::Container,
                RenderEncodingError::UnknownExtension(output.to_owned()),
            ));
        }

        let video_stream = match video {
            FinalVideo::Segment(segment) => {
                let st = avformat_new_stream(oc, std::ptr::null_mut());
                if st.is_null() {
                    Err(RenderEncodingError::CantAllocate("video stream".to_owned()))
                } else {
                    let status = avcodec_parameters_copy((*st).codecpar, (*segment).codecpar);
                    (*st).time_base = (*segment).time_base;
                    if status < 0 {
                        Err(RenderEncodingError::FFmpegError(
                            status,
                            crate::renderer::encoder::av_error_to_string(status),
                        ))
                    } else {
                        Ok(Stream {
                            st,
                            enc: std::ptr::null_mut(),
                            variant: StreamVariant::Video,
                        })
                    }
                }
            }
            FinalVideo::Encoder {
                size: (width, height, fps),
                options,
                input,
            } => Stream::make_video(width, height, fps, oc, options, input, 1),
            FinalVideo::None => Ok(Stream {
                st: std::ptr::null_mut(),
                enc: std::ptr::null_mut(),
                variant: StreamVariant::Video,
            }),
        };
        let mut video_stream = match video_stream {
            Ok(video_stream) => video_stream,
            Err(err) => {
                avformat_free_context(oc);
                return Err((OutputStage::VideoStream, err));
            }
        };

        let mut audio_stream =
            match Stream::make_audio(oc, &render_options.audio_encoder_options, warn) {
                Ok(audio_stream) => audio_stream,
                Err(err) => {
                    video_stream.free();
                    avformat_free_context(oc);
                    return Err((OutputStage::AudioEncoder, err));
                }
            };

        let status = avio_open(&raw mut (*oc).pb, output_file.as_ptr(), AVIO_FLAG_WRITE);
        // `Encoder::drop` writes the trailer, which libavformat only allows
        // after a successful header write, so the encoder is only built once
        // the header is out and a failure before that releases the context by hand.
        let result = if status < 0 {
            Err((
                OutputStage::File,
                RenderEncodingError::CantCreateFile(
                    output.to_owned(),
                    crate::renderer::encoder::av_error_to_string(status),
                ),
            ))
        } else {
            crate::renderer::encoder::write_header(oc, true)
                .map_err(|err| (OutputStage::Header, err))
        };
        if let Err(err) = result {
            video_stream.free();
            audio_stream.free();
            if !(*oc).pb.is_null() {
                avio_closep(&raw mut (*oc).pb);
            }
            avformat_free_context(oc);
            return Err(err);
        }

        Ok(Encoder {
            video_stream,
            audio_stream: Some(audio_stream),
            oc,
        })
    }
}

unsafe fn create_encoder_copy_from_file(
    file: &Path,
    output: &Path,
    render_options: &RenderOptions,
) -> Result<Encoder, RenderEncodingError> {
    unsafe {
        let mut input_format_ctx: *mut AVFormatContext = std::ptr::null_mut();
        let input_video_stream =
            open_file_stream(file, &mut input_format_ctx, AVMediaType::AVMEDIA_TYPE_VIDEO);
        let encoder = input_video_stream.and_then(|segment| {
            open_final_output(output, render_options, FinalVideo::Segment(segment), true)
                .map_err(|(_, err)| err)
        });
        if !input_format_ctx.is_null() {
            avformat_close_input(&raw mut input_format_ctx);
        }

        encoder
    }
}

/// Removes the file the check wrote, also when the check fails.
struct RemoveOnDrop(PathBuf);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn c_name(name: *const std::ffi::c_char) -> Option<String> {
    (!name.is_null()).then(|| {
        unsafe { std::ffi::CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned()
    })
}

/// Opens the final file the way [`concat_video_files_with_audio`] will after the last
/// frame, and removes it again. A render that can not deliver its file fails here in a
/// few milliseconds and not after every frame is rendered: a directory that is missing or
/// not writable, an audio encoder that is not available or does not open, a video encoder
/// that does not open with its options and pixel format, or streams that the container
/// rejects when its header is written.
///
/// The file is written as a hidden file next to `output` with the same extension, so the
/// same directory and the same muxer are checked. `output` itself is not touched.
///
/// `encoder` and `input` are the video encoder of the render and what the backend
/// negotiated for it.
pub fn preflight_output(
    output: &Path,
    render_options: &RenderOptions,
    encoder: &VideoEncoderInfo<'_>,
    input: &EncoderInput,
) -> RenderEncodingResult<()> {
    let extension = output
        .extension()
        .ok_or_else(|| RenderEncodingError::UnknownExtension(output.to_owned()))?
        .to_string_lossy();
    let probe = output.with_file_name(format!(
        ".fframes-preflight-{}.{extension}",
        uuid::Uuid::new_v4()
    ));
    let _remove_probe = RemoveOnDrop(probe.clone());

    unsafe {
        let probe_name = CString::new(probe.to_string_lossy().as_ref())
            .map_err(RenderEncodingError::CStringError)?;
        let format = av_guess_format(std::ptr::null(), probe_name.as_ptr(), std::ptr::null());
        let describe = |problem: String| {
            let audio_encoder = (!format.is_null())
                .then(|| {
                    super::stream::find_encoder(
                        render_options.audio_encoder_options.preferred_encoder,
                        (*format).audio_codec,
                        false,
                    )
                    .ok()
                })
                .flatten()
                .and_then(|codec| c_name((*codec).name));
            RenderEncodingError::OutputNotUsable(Box::new(OutputProblem {
                output: output.to_owned(),
                problem,
                container: (!format.is_null())
                    .then(|| c_name((*format).name))
                    .flatten()
                    .unwrap_or_else(|| "unknown".to_owned()),
                video_encoder: encoder.name().to_owned(),
                pixel_format: c_name(av_get_pix_fmt_name(input.pixel_format))
                    .unwrap_or_else(|| format!("{:?}", input.pixel_format)),
                audio_encoder,
            }))
        };

        // An encoder for hardware frames needs the device and the frame pool of the
        // backend, and a hardware encoder opens a session with the driver. Backends that
        // offer hardware frames have opened the encoder already while they negotiated
        // (`VideoEncoderInfo::try_open`). So it is not opened a second time here. The
        // file is checked without a video stream, and the container is only asked
        // whether it stores the codec.
        let hardware = encoder.is_hardware()
            || super::frame_export::is_hardware_pixel_format(input.pixel_format)
            || input.hw_frames_ctx.is_some()
            || input.hw_device_ctx.is_some();
        let video = if hardware {
            if !format.is_null()
                && avformat_query_codec(format, (*encoder.as_ptr()).id, FF_COMPLIANCE_NORMAL) == 0
            {
                return Err(describe(
                    "the container does not store video of this encoder".to_owned(),
                ));
            }
            FinalVideo::None
        } else {
            FinalVideo::Encoder {
                size: (encoder.width, encoder.height, encoder.fps),
                options: encoder.options,
                input,
            }
        };

        match open_final_output(&probe, render_options, video, false) {
            Ok(encoder) => {
                encoder.discard();
                Ok(())
            }
            Err((stage, err)) => Err(describe(match stage {
                OutputStage::Container => {
                    "no container is known for this file extension".to_owned()
                }
                OutputStage::VideoStream => {
                    format!("the video encoder can not be opened: {err}")
                }
                OutputStage::AudioEncoder => {
                    format!("the audio encoder can not be opened: {err}")
                }
                OutputStage::File => {
                    let reason = match err {
                        RenderEncodingError::CantCreateFile(_, reason) => reason,
                        err => err.to_string(),
                    };
                    let directory = match output.parent() {
                        Some(parent) if !parent.as_os_str().is_empty() => parent,
                        _ => Path::new("."),
                    };
                    format!(
                        "no file can be created in {}: {reason}",
                        directory.to_string_lossy()
                    )
                }
                OutputStage::Header => {
                    format!("the container does not accept these streams: {err}")
                }
            })),
        }
    }
}

// This function is replicating the logic of validating non-monotous dts from ffmpeg
// https://github.com/FFmpeg/FFmpeg/blob/ea3d24bbe3c58b171e55fe2151fc7ffaca3ab3d2/fftools/ffmpeg_mux.c#L108-L126
//
// Make sure that logic is basically adding 1 to the max decoding timestamp which is the last muxed
// packet dts. Which is likely not safe enough.
unsafe fn validate_non_monotous_dts(
    packet: *mut AVPacket,
    last_mux_dts: &mut i64,
    av_format_context: *mut AVFormatContext,
) {
    unsafe {
        let max: i64 = *last_mux_dts
            + i64::from((*(*av_format_context).oformat).flags & AVFMT_TS_NONSTRICT == 0);

        if (*packet).dts < max {
            if (*packet).pts >= (*packet).dts {
                (*packet).pts = (*packet).pts.max(max);
            }

            (*packet).dts = max;
        }
    }
}

impl Encoder {
    pub unsafe fn fill_audio_stream(
        &self,
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        ctx: &FFramesContext,
        frame_range: std::ops::Range<usize>,
        mix_options: crate::AudioMixOptions,
        logger: &Arc<dyn super::fframes_logger::FFramesLogger>,
    ) -> Result<(), RenderEncodingError> {
        unsafe {
            if let (Some(audio_map), Some(audio_stream)) = (audio_map, self.audio_stream.as_ref()) {
                // The encoder may run at another rate than requested (Opus is 48 kHz only);
                // mix at the rate it actually encodes.
                let output_time_base = crate::TimeBase {
                    fps: ctx.time_base.fps,
                    sample_rate: (*audio_stream.enc).sample_rate as usize,
                };
                let first_sample =
                    AudioTimelineSamples::from_frames(frame_range.start, &output_time_base)
                        .as_usize();
                let end_sample =
                    AudioTimelineSamples::from_frames(frame_range.end, &output_time_base)
                        .as_usize();
                let total_samples =
                    AudioTimelineSamples::from_frames(ctx.duration_in_frames, &output_time_base)
                        .as_usize();
                let stream_samples = end_sample - first_sample;

                // Already done by `render`; other callers get the files decoded here.
                crate::AudioMixer::decode_tracks(Some(audio_map), ctx.media_source)?;
                let mut mixer = crate::AudioMixer::new_rescaled(
                    Some(audio_map),
                    ctx.time_base.sample_rate,
                    ctx.media_source,
                    output_time_base.sample_rate,
                    first_sample..end_sample,
                    total_samples,
                    mix_options,
                );
                for file in mixer.missing_files() {
                    logger.warn(&format!(
                        "audio \"{file}\" is in the audio map but not in the media provider"
                    ));
                }

                let mut audio_frame = EncoderFrame::new(audio_stream)?;
                let capabilities = (*(*audio_stream.enc).codec).capabilities;
                let variable_frame_size =
                    capabilities & AV_CODEC_CAP_VARIABLE_FRAME_SIZE as i32 != 0;
                let small_last_frame =
                    variable_frame_size || capabilities & AV_CODEC_CAP_SMALL_LAST_FRAME as i32 != 0;
                // Variable frame size encoders (pcm) report 0, the frame buffer holds 10000.
                let frame_size = match (*audio_stream.enc).frame_size as usize {
                    0 => 4096,
                    size => size,
                };

                // Progress reporting must never abort the encoding itself.
                let _ = logger.init_audio_encoding(stream_samples.div_ceil(frame_size));

                let mut left = vec![0.; frame_size];
                let mut right = vec![0.; frame_size];
                let mut audio_frame_pts = 0usize;
                while audio_frame_pts < stream_samples {
                    let remaining = stream_samples - audio_frame_pts;
                    let samples = if small_last_frame {
                        remaining.min(frame_size)
                    } else {
                        frame_size
                    };

                    left.fill(0.);
                    right.fill(0.);
                    let mixed = remaining.min(samples);
                    mixer.render(
                        first_sample + audio_frame_pts,
                        &mut left[..mixed],
                        &mut right[..mixed],
                    );

                    audio_frame.fill_from_stereo(
                        audio_frame_pts as i64,
                        &left[..samples],
                        &right[..samples],
                    )?;
                    self.send_frame(audio_stream, &audio_frame)?;

                    logger.log_audio_frame();
                    audio_frame_pts += samples;
                }
                self.flush_stream(audio_stream)?;

                // The encoder holds back its last frames (AAC has a 1024 sample delay).
                self.flush_stream(audio_stream)?;
                logger.finish_audio_encoding();
            }

            Ok(())
        }
    }

    /// Copies the packets of the segment `files` into the output, one after another.
    ///
    /// The video timestamps are counted in frames of `fps`: a packet keeps its frame
    /// position inside its segment, and a segment starts at the number of frames written
    /// before it. Packet durations are not used for this. Matroska and `WebM` do not store
    /// them, so their packets come back with duration 0.
    unsafe fn fill_streams_from_files(
        &self,
        files: &[PathBuf],
        fps: i32,
    ) -> Result<(), RenderEncodingError> {
        unsafe {
            let frame_time_base = AVRational {
                num: 1,
                den: fps.max(1),
            };
            let output_time_base = (*self.video_stream.st).time_base;
            let mut last_video_mux_dts: Option<i64> = None;
            let mut frames_written = 0i64;
            let mut last_audio_mux_dts: Option<i64> = None;
            let mut packet = AvPacketAutoFree::new();

            for file in files {
                let mut input_format_ctx = std::ptr::null_mut();

                // Open the file once and find both video and audio streams
                let input_file = CString::new(file.to_string_lossy().as_ref())
                    .map_err(RenderEncodingError::CStringError)?;

                ffmpeg_action!(
                    avformat_open_input(
                        &raw mut input_format_ctx,
                        input_file.as_ptr(),
                        std::ptr::null_mut(),
                        std::ptr::null_mut(),
                    ),
                    RenderEncodingError::CantOpenFile(file.to_owned())
                );

                // Probing decodes frames even though these segments are only remuxed.
                // MP4 already provides packet timing; other inputs retain full probing.
                if !can_copy_segment_from_header(input_format_ctx, self.video_stream.st) {
                    ffmpeg_action!(
                        avformat_find_stream_info(input_format_ctx, std::ptr::null_mut()),
                        RenderEncodingError::CantOpenFile(file.to_owned())
                    );
                }

                let streams = std::slice::from_raw_parts_mut(
                    (*input_format_ctx).streams,
                    (*input_format_ctx).nb_streams as usize,
                );

                let mut input_video_stream = std::ptr::null_mut();
                let mut input_audio_stream = std::ptr::null_mut();

                // Find video and audio streams
                for stream in streams {
                    let codec = (*stream.to_owned()).codecpar;
                    match (*codec).codec_type {
                        AVMediaType::AVMEDIA_TYPE_VIDEO => input_video_stream = *stream,
                        AVMediaType::AVMEDIA_TYPE_AUDIO => input_audio_stream = *stream,
                        _ => {}
                    }
                }

                if input_video_stream.is_null() {
                    avformat_close_input(&raw mut input_format_ctx);
                    return Err(RenderEncodingError::MissingVideoStreamInFile(
                        file.to_owned(),
                    ));
                }

                // The first timestamp of the file, in its own time base.
                let mut video_start: Option<i64> = None;
                let mut file_frames = 0i64;

                loop {
                    let res = av_read_frame(input_format_ctx, packet.get());
                    if res < 0 {
                        break;
                    }

                    let packet_stream_index = (*packet.get()).stream_index;
                    let input_streams = std::slice::from_raw_parts(
                        (*input_format_ctx).streams,
                        (*input_format_ctx).nb_streams as usize,
                    );
                    let input_stream = input_streams[packet_stream_index as usize];
                    let codec_type = (*(*input_stream).codecpar).codec_type;

                    match codec_type {
                        AVMediaType::AVMEDIA_TYPE_VIDEO => {
                            // Handle video packet (preserve original keyframe flags)
                            packet.get_mut().stream_index = (*self.video_stream.st).index;

                            // Every file continues exactly where the previous one ended.
                            // Its own start is not reliable: mp4 stores a non zero start
                            // in an edit list with millisecond precision.
                            let input_time_base = (*input_video_stream).time_base;
                            let start = *video_start.get_or_insert_with(|| {
                                if (*input_video_stream).start_time == AV_NOPTS_VALUE {
                                    (*packet.get()).pts
                                } else {
                                    (*input_video_stream).start_time
                                }
                            });
                            // A timestamp of the file as a timestamp of the output: its
                            // frame in the file, then its frame in the video. A time base
                            // coarser than a frame (1 ms in Matroska) is rounded once,
                            // like in a file that was encoded in one piece.
                            let on_timeline = |timestamp: i64| {
                                let frame = av_rescale_q(
                                    timestamp - start,
                                    input_time_base,
                                    frame_time_base,
                                );
                                (
                                    frame,
                                    av_rescale_q(
                                        frames_written + frame,
                                        frame_time_base,
                                        output_time_base,
                                    ),
                                )
                            };
                            let (frame, pts) = on_timeline((*packet.get()).pts);
                            let dts = match (*packet.get()).dts {
                                AV_NOPTS_VALUE => AV_NOPTS_VALUE,
                                dts => on_timeline(dts).1,
                            };
                            let duration = match (*packet.get()).duration {
                                // one frame, so that the stream ends after its last frame
                                0 => {
                                    av_rescale_q(
                                        frames_written + frame + 1,
                                        frame_time_base,
                                        output_time_base,
                                    ) - pts
                                }
                                duration => {
                                    av_rescale_q(duration, input_time_base, output_time_base)
                                }
                            };
                            packet.get_mut().pts = pts;
                            packet.get_mut().dts = dts;
                            packet.get_mut().duration = duration;
                            file_frames = file_frames.max(frame + 1);

                            if let Some(last_mux_dts) = last_video_mux_dts.as_mut() {
                                validate_non_monotous_dts(packet.get(), last_mux_dts, self.oc);
                            }
                            last_video_mux_dts = Some((*packet.get()).dts);

                            let ret = av_interleaved_write_frame(self.oc, packet.get());
                            if ret < 0 {
                                avformat_close_input(&raw mut input_format_ctx);
                                let error_description =
                                    crate::renderer::encoder::av_error_to_string(ret);
                                return Err(RenderEncodingError::CantWriteFrame(error_description));
                            }
                        }
                        AVMediaType::AVMEDIA_TYPE_AUDIO => {
                            // Handle audio packet if we have an audio stream
                            if !input_audio_stream.is_null()
                                && let Some(audio_stream) = self.audio_stream.as_ref()
                            {
                                packet.get_mut().stream_index = (*audio_stream.st).index;

                                // Apply DTS validation for audio packets too
                                if let Some(last_mux_dts) = last_audio_mux_dts.as_mut() {
                                    validate_non_monotous_dts(packet.get(), last_mux_dts, self.oc);
                                }
                                last_audio_mux_dts = Some((*packet.get()).dts);

                                av_packet_rescale_ts(
                                    packet.get(),
                                    (*input_audio_stream).time_base,
                                    (*audio_stream.st).time_base,
                                );
                                let ret = av_interleaved_write_frame(self.oc, packet.get());
                                if ret < 0 {
                                    avformat_close_input(&raw mut input_format_ctx);
                                    let error_description =
                                        crate::renderer::encoder::av_error_to_string(ret);

                                    return Err(RenderEncodingError::CantWriteFrame(
                                        error_description,
                                    ));
                                }
                            }
                        }
                        _ => {
                            // Skip other types of packets
                        }
                    }
                }

                avformat_close_input(&raw mut input_format_ctx);
                frames_written += file_frames;
            }

            Ok(())
        }
    }
}

pub unsafe fn concat_video_files_with_audio(
    files: &[PathBuf],
    output: &Path,
    audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
    render_options: &RenderOptions,
    ctx: &FFramesContext,
    logger: &Arc<dyn super::fframes_logger::FFramesLogger>,
) -> Result<(), RenderEncodingError> {
    unsafe {
        let encoder = create_encoder_copy_from_file(&files[0], output, render_options)?;

        // `ctx.time_base.fps` is the rate the frames were rendered and encoded at
        // (`RenderOptions::override_fps` included).
        encoder.fill_streams_from_files(files, ctx.time_base.fps as i32)?;

        if encoder.audio_stream.is_some() {
            encoder.fill_audio_stream(
                audio_map,
                ctx,
                render_options.output_frame_range(ctx.duration_in_frames),
                render_options.audio_mix,
                logger,
            )?;
        }

        Ok(())
    }
}

#[cfg(all(test, feature = "h264"))]
mod tests {
    use super::*;
    use crate::renderer::encoder::EncoderOutput;
    use crate::renderer::fframes_logger::make_logger;
    use crate::{EncoderOptions, FFramesLoggerVariant};

    const FPS: i32 = 60;
    const SEGMENT_FRAMES: i64 = 7;

    fn read_packets(path: &Path) -> Vec<(i64, i64, i64, Vec<u8>)> {
        unsafe {
            let mut input = std::ptr::null_mut();
            let stream =
                open_file_stream(path, &mut input, AVMediaType::AVMEDIA_TYPE_VIDEO).unwrap();
            let mut packet = AvPacketAutoFree::new();
            let mut packets = Vec::new();
            while av_read_frame(input, packet.get()) >= 0 {
                if (*packet.get()).stream_index == (*stream).index {
                    av_packet_rescale_ts(
                        packet.get(),
                        (*stream).time_base,
                        AVRational { num: 1, den: FPS },
                    );
                    let raw = packet.get_mut();
                    packets.push((
                        raw.pts,
                        raw.dts,
                        raw.duration,
                        std::slice::from_raw_parts(raw.data, raw.size as usize).to_vec(),
                    ));
                }
                av_packet_unref(packet.get());
            }
            avformat_close_input(&raw mut input);
            packets
        }
    }

    /// Encodes three segments and copies them into one file. Returns the output and the
    /// packet data of the segments.
    fn remux_segments(
        directory: &Path,
        codec_name: &'static str,
        codec_params: &'static [(&'static str, &'static str)],
        extension: &str,
        expect_header_copy: bool,
    ) -> (PathBuf, Vec<Vec<u8>>) {
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let options = RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some(codec_name),
                codec_params: Some(codec_params),
                gop_size: SEGMENT_FRAMES as i32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut files = Vec::new();
        let mut expected_data = Vec::new();
        for segment in 0..3 {
            let path = directory.join(format!("{segment}-{codec_name}.{extension}"));
            unsafe {
                let encoder = Encoder::new(
                    EncoderOutput::IntermediateChunk,
                    64,
                    48,
                    FPS,
                    &path,
                    &options,
                    &logger,
                )
                .unwrap();
                let mut frame = EncoderFrame::new(&encoder.video_stream).unwrap();
                for index in 0..SEGMENT_FRAMES {
                    frame.fill_from_rgba_pixmap(&[64 + segment as u8 * 40; 64 * 48 * 4]);
                    // Nonzero starts and fractional-second segment boundaries.
                    frame.set_pts(13 + segment * SEGMENT_FRAMES + index);
                    encoder.send_frame(&encoder.video_stream, &frame).unwrap();
                }
                encoder.flush_stream(&encoder.video_stream).unwrap();
            }
            expected_data.extend(read_packets(&path).into_iter().map(|packet| packet.3));
            files.push(path);
        }

        let output = directory.join(format!("out-{codec_name}.{extension}"));
        unsafe {
            let encoder = create_encoder_copy_from_file(&files[0], &output, &options).unwrap();
            let filename = CString::new(files[0].to_str().unwrap()).unwrap();
            let mut input = std::ptr::null_mut();
            assert_eq!(
                avformat_open_input(
                    &raw mut input,
                    filename.as_ptr(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                ),
                0
            );
            assert_eq!(
                can_copy_segment_from_header(input, encoder.video_stream.st),
                expect_header_copy
            );
            avformat_close_input(&raw mut input);
            encoder.fill_streams_from_files(&files, FPS).unwrap();
        }

        (output, expected_data)
    }

    fn temp_directory() -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("fframes-remux-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn remux_preserves_packets_and_timing_with_b_frames() {
        let directory = temp_directory();
        // H.264 uses the header fast path; MPEG-4 retains stream probing.
        for (codec_name, header_copy) in [("libx264", true), ("mpeg4", false)] {
            let codec_params: &[(&str, &str)] = if header_copy {
                &[("preset", "veryfast"), ("threads", "1"), ("bf", "2")]
            } else {
                &[("threads", "1"), ("bf", "0")]
            };
            let (output, expected_data) =
                remux_segments(&directory, codec_name, codec_params, "mp4", header_copy);

            let packets = read_packets(&output);
            assert_eq!(packets.len(), (3 * SEGMENT_FRAMES) as usize);
            assert!(packets.windows(2).all(|pair| pair[0].1 < pair[1].1));
            assert!(packets.iter().all(|packet| packet.2 == 1));
            let mut pts: Vec<_> = packets.iter().map(|packet| packet.0).collect();
            pts.sort_unstable();
            assert_eq!(pts, (0..3 * SEGMENT_FRAMES).collect::<Vec<_>>());
            assert_eq!(
                packets
                    .into_iter()
                    .map(|packet| packet.3)
                    .collect::<Vec<_>>(),
                expected_data
            );
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    /// Timestamps of the video packets in the time base of the file.
    fn read_raw_timestamps(path: &Path) -> (AVRational, Vec<(i64, i64)>) {
        unsafe {
            let mut input = std::ptr::null_mut();
            let stream =
                open_file_stream(path, &mut input, AVMediaType::AVMEDIA_TYPE_VIDEO).unwrap();
            let mut packet = AvPacketAutoFree::new();
            let mut timestamps = Vec::new();
            while av_read_frame(input, packet.get()) >= 0 {
                timestamps.push(((*packet.get()).pts, (*packet.get()).dts));
                av_packet_unref(packet.get());
            }
            let time_base = (*stream).time_base;
            avformat_close_input(&raw mut input);
            (time_base, timestamps)
        }
    }

    /// Matroska and `WebM` store no packet durations and a 1 ms time base: the segments
    /// must still follow each other frame by frame.
    fn assert_matroska_remux(codec_name: &'static str, extension: &str, b_frames: bool) {
        let directory = temp_directory();
        let codec_params: &[(&str, &str)] = if b_frames {
            &[("preset", "veryfast"), ("threads", "1"), ("bf", "2")]
        } else {
            &[("threads", "1")]
        };
        let (output, expected_data) =
            remux_segments(&directory, codec_name, codec_params, extension, false);

        let packets = read_packets(&output);
        assert_eq!(packets.len(), (3 * SEGMENT_FRAMES) as usize);
        let mut pts: Vec<_> = packets.iter().map(|packet| packet.0).collect();
        pts.sort_unstable();
        // no frame shares a timestamp with another one and the last is frame N - 1
        assert_eq!(pts, (0..3 * SEGMENT_FRAMES).collect::<Vec<_>>());
        assert_eq!(
            packets
                .into_iter()
                .map(|packet| packet.3)
                .collect::<Vec<_>>(),
            expected_data
        );

        // The same in the time base of the file: every frame is at its own rounded time,
        // as if the file was encoded in one piece.
        let (time_base, timestamps) = read_raw_timestamps(&output);
        let frame_time_base = AVRational { num: 1, den: FPS };
        let mut raw_pts: Vec<_> = timestamps.iter().map(|(pts, _)| *pts).collect();
        raw_pts.sort_unstable();
        let expected: Vec<_> = (0..3 * SEGMENT_FRAMES)
            .map(|frame| unsafe { av_rescale_q(frame, frame_time_base, time_base) })
            .collect();
        assert_eq!(raw_pts, expected);
        // Matroska stores no dts. The demuxer derives it, and with B-frames it has none
        // for the first packets.
        let dts: Vec<_> = timestamps
            .iter()
            .map(|(_, dts)| *dts)
            .filter(|dts| *dts != AV_NOPTS_VALUE)
            .collect();
        assert!(
            dts.windows(2).all(|pair| pair[0] < pair[1]),
            "dts must increase: {timestamps:?}"
        );
        if !b_frames {
            assert!(
                timestamps.windows(2).all(|pair| pair[0].0 < pair[1].0),
                "pts must increase: {timestamps:?}"
            );
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn preflight(output: &Path, video_encoder: &'static str) -> RenderEncodingResult<()> {
        let options = RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some(video_encoder),
                ..Default::default()
            },
            ..Default::default()
        };
        let encoder =
            VideoEncoderInfo::for_output(output, (64, 48, FPS), &options.video_encoder_options)?;
        preflight_output(
            output,
            &options,
            &encoder,
            &EncoderInput::for_options(&options.video_encoder_options),
        )
    }

    fn output_problem(result: RenderEncodingResult<()>) -> OutputProblem {
        match result {
            Err(RenderEncodingError::OutputNotUsable(problem)) => *problem,
            other => panic!("expected an output problem, got {other:?}"),
        }
    }

    #[test]
    fn preflight_accepts_a_writable_output_and_leaves_no_file() {
        let directory = temp_directory();
        let started = std::time::Instant::now();
        preflight(&directory.join("out.mp4"), "libx264").unwrap();
        println!("preflight of libx264 in mp4: {:?}", started.elapsed());
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn preflight_names_a_directory_that_can_not_be_written() {
        let directory = temp_directory();
        let missing = directory.join("missing");
        let problem = output_problem(preflight(&missing.join("out.mp4"), "libx264"));
        assert!(problem.problem.contains("no file can be created"));
        assert!(problem.problem.contains(missing.to_str().unwrap()));
        assert_eq!(problem.output, missing.join("out.mp4"));
        assert_eq!(problem.container, "mp4");
        assert_eq!(problem.video_encoder, "libx264");
        assert_eq!(problem.pixel_format, "yuv420p");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let read_only = directory.join("read-only");
            std::fs::create_dir(&read_only).unwrap();
            std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o555)).unwrap();
            // root writes anywhere
            if std::fs::File::create(read_only.join("probe")).is_err() {
                let problem = output_problem(preflight(&read_only.join("out.mp4"), "libx264"));
                assert!(problem.problem.contains("no file can be created"));
            }
            std::fs::set_permissions(&read_only, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn preflight_names_the_container_and_the_encoder_it_rejects() {
        let directory = temp_directory();
        // WebM stores VP8, VP9 and AV1 only
        let problem = output_problem(preflight(&directory.join("out.webm"), "libx264"));
        assert_eq!(problem.container, "webm");
        assert_eq!(problem.video_encoder, "libx264");
        let message = problem.to_string();
        assert!(message.contains("webm") && message.contains("libx264"));
        assert!(message.contains("yuv420p"));
        // the file that was written for the check is gone
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 0);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn remux_keeps_matroska_segments_apart_with_b_frames() {
        assert_matroska_remux("libx264", "mkv", true);
    }

    #[cfg(feature = "vpx")]
    #[test]
    fn remux_keeps_webm_segments_apart() {
        assert_matroska_remux("libvpx-vp9", "webm", false);
    }
}
