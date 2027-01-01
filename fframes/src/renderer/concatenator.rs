use super::{
    encoder::{Encoder, write_header},
    ffmpeg_helper::c_path,
    renderer_error::{RenderEncodingError, RenderEncodingResult},
    stream::Stream,
    stream::StreamVariant,
};
pub use crate::ffmpeg_action;
use crate::{AudioTimelineSamples, EncoderOptions, FFramesContext, ResolvedAudioMap};
use crate::{RenderOptions, ffmpeg_sys_fframes::*};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

mod audio;
#[cfg(feature = "cpu_renderer")]
pub(super) use audio::PreparedAudio;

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

/// The video stream to copy: the first one that is not cover art. The parameters and the
/// packets of the output come from the same one.
unsafe fn video_stream(input: *const AVFormatContext) -> Option<*mut AVStream> {
    unsafe {
        std::slice::from_raw_parts((*input).streams, (*input).nb_streams as usize)
            .iter()
            .copied()
            .find(|&stream| {
                (*(*stream).codecpar).codec_type == AVMediaType::AVMEDIA_TYPE_VIDEO
                    && (*stream).disposition & AV_DISPOSITION_ATTACHED_PIC == 0
            })
    }
}

unsafe fn open_video_stream(
    filename: &Path,
    input_format_ctx: &mut *mut AVFormatContext,
) -> RenderEncodingResult<*mut AVStream> {
    unsafe {
        let input_file = c_path(filename)?;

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

        video_stream(*input_format_ctx)
            .ok_or_else(|| RenderEncodingError::MissingVideoStreamInFile(filename.to_owned()))
    }
}

/// MP4 has sample tables. For VP9 in `WebM` we have the project's frame clock.
/// The first segment is still probed to obtain the complete output codec parameters.
unsafe fn can_copy_segment_from_header(
    input: *const AVFormatContext,
    output_video: *const AVStream,
) -> bool {
    unsafe {
        if (*input).nb_streams != 1 {
            return false;
        }

        let stream = &**(*input).streams;
        let codec = &*stream.codecpar;
        let output_codec = &*(*output_video).codecpar;
        if codec.codec_type != AVMediaType::AVMEDIA_TYPE_VIDEO
            || codec.codec_id != output_codec.codec_id
            || codec.width != output_codec.width
            || codec.height != output_codec.height
            || stream.time_base.num <= 0
            || stream.time_base.den <= 0
        {
            return false;
        }
        match codec.codec_id {
            AVCodecID::AV_CODEC_ID_H264 | AVCodecID::AV_CODEC_ID_HEVC => {
                (*input).iformat == av_find_input_format(c"mov".as_ptr())
                    && codec.extradata_size > 0
                    && stream.start_time != AV_NOPTS_VALUE
                    && stream.nb_frames > 0
            }
            AVCodecID::AV_CODEC_ID_VP9 => {
                (*input).iformat == av_find_input_format(c"matroska".as_ptr())
                    && (*output_video).avg_frame_rate.num > 0
            }
            _ => false,
        }
    }
}

/// Sets up the output streams without opening or truncating the file.
unsafe fn allocate_output(
    output: &Path,
    audio_options: Option<&EncoderOptions>,
) -> RenderEncodingResult<Encoder> {
    unsafe {
        let mut output_format_ctx: *mut AVFormatContext = std::ptr::null_mut();

        let output_file = c_path(output)?;
        ffmpeg_action!(
            avformat_alloc_output_context2(
                &raw mut output_format_ctx,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                output_file.as_ptr(),
            ),
            RenderEncodingError::UnknownExtension(output.to_owned())
        );

        let output_video_stream = avformat_new_stream(output_format_ctx, std::ptr::null_mut());
        let mut encoder = Encoder {
            video_stream: Stream {
                st: output_video_stream,
                enc: std::ptr::null_mut(),
                variant: StreamVariant::Video,
            },
            audio_stream: None,
            oc: output_format_ctx,
            header_written: false,
        };
        if output_video_stream.is_null() {
            return Err(RenderEncodingError::CantAllocate(
                "output stream".to_owned(),
            ));
        }

        if let Some(options) = audio_options {
            encoder.audio_stream = Some(Stream::make_audio(output_format_ctx, options)?);
        }
        Ok(encoder)
    }
}

/// The `WebM` muxer refuses a codec only after the output file was truncated. Other muxers
/// take codecs that their query rejects, so they are left alone.
unsafe fn check_webm_codecs(encoder: &Encoder) -> RenderEncodingResult<()> {
    unsafe {
        let oc = &*encoder.oc;
        if oc.oformat != av_guess_format(c"webm".as_ptr(), std::ptr::null(), std::ptr::null()) {
            return Ok(());
        }
        for stream in std::iter::once(&encoder.video_stream).chain(&encoder.audio_stream) {
            let id = (*(*stream.st).codecpar).codec_id;
            if avformat_query_codec(oc.oformat, id, oc.strict_std_compliance) == 0 {
                let codec = std::ffi::CStr::from_ptr(avcodec_get_name(id)).to_string_lossy();
                return Err(RenderEncodingError::Internal(format!(
                    "WebM does not support {codec}. Use VP8, VP9 or AV1 with Opus or Vorbis, or another container."
                )));
            }
        }
        Ok(())
    }
}

enum SegmentTiming {
    Rendered,
    Source,
}

unsafe fn copy_segments(
    encoder: &mut Encoder,
    files: &[PathBuf],
    output: &Path,
    fps: i32,
    timing: SegmentTiming,
) -> RenderEncodingResult<()> {
    let file = files
        .first()
        .ok_or_else(|| RenderEncodingError::InvalidArgument("no video segments".to_owned()))?;
    unsafe {
        let output_file = c_path(output)?;
        let output_video_stream = encoder.video_stream.st;
        let mut input_format_ctx = std::ptr::null_mut();
        let input_video_stream = open_video_stream(file, &mut input_format_ctx)
            .inspect_err(|_| avformat_close_input(&raw mut input_format_ctx))?;
        (*output_video_stream).time_base = (*input_video_stream).time_base;
        crate::media::libav_log::clear_last_error();
        let mut status = avcodec_parameters_copy(
            (*output_video_stream).codecpar,
            (*input_video_stream).codecpar,
        );
        // Rendered segments have the project's frame rate. External files may not.
        // Preserve the existing VP9 clock and header-only path in both cases.
        let matroska = (*input_format_ctx).iformat == av_find_input_format(c"matroska".as_ptr());
        let rendered_matroska = matroska && matches!(timing, SegmentTiming::Rendered);
        if rendered_matroska
            || (matroska
                && (*(*input_video_stream).codecpar).codec_id == AVCodecID::AV_CODEC_ID_VP9)
        {
            (*output_video_stream).avg_frame_rate = AVRational { num: fps, den: 1 };
        }
        // WebM stores VP8/VP9 alpha in packet side data. The decoder reports
        // YUV420P for the color stream, so codec parameters alone lose the
        // track flag that tells players to read the alpha plane.
        if status >= 0 {
            let alpha = av_dict_get(
                (*input_video_stream).metadata,
                c"alpha_mode".as_ptr(),
                std::ptr::null(),
                0,
            );
            if !alpha.is_null() {
                status = av_dict_set(
                    &raw mut (*output_video_stream).metadata,
                    c"alpha_mode".as_ptr(),
                    (*alpha).value,
                    0,
                );
            }
        }
        avformat_close_input(&raw mut input_format_ctx);
        if status < 0 {
            return Err(super::encoder::ffmpeg_error_with_cause(status));
        }
        check_webm_codecs(encoder)?;
        ffmpeg_action!(
            avio_open(
                &raw mut (*encoder.oc).pb,
                output_file.as_ptr(),
                AVIO_FLAG_WRITE,
            ),
            RenderEncodingError::CantOpenFile(output.to_owned())
        );
        write_header(encoder, true)?;
        encoder.fill_streams_from_files(
            files,
            rendered_matroska.then_some(AVRational { num: 1, den: fps }),
        )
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
    unsafe fn fill_streams_from_files(
        &self,
        files: &[PathBuf],
        matroska_frame_base: Option<AVRational>,
    ) -> Result<(), RenderEncodingError> {
        unsafe {
            let mut last_video_mux_dts: Option<i64> = None;
            let mut next_video_start = 0i64;
            let mut last_audio_mux_dts: Option<i64> = None;
            let mut packet = AvPacketAutoFree::new();
            let mut frame_index = 0;

            for file in files {
                let mut input_format_ctx = std::ptr::null_mut();

                // Open the file once and find both video and audio streams
                let input_file = c_path(file)?;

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
                // Only skip it when we can recover the timing without decoding.
                if !can_copy_segment_from_header(input_format_ctx, self.video_stream.st) {
                    ffmpeg_action!(
                        avformat_find_stream_info(input_format_ctx, std::ptr::null_mut()),
                        RenderEncodingError::CantOpenFile(file.to_owned())
                    );
                }

                let Some(input_video_stream) = video_stream(input_format_ctx) else {
                    avformat_close_input(&raw mut input_format_ctx);
                    return Err(RenderEncodingError::MissingVideoStreamInFile(
                        file.to_owned(),
                    ));
                };

                let mut video_shift: Option<i64> = None;
                let mut file_video_end = next_video_start;
                let rate = (*self.video_stream.st).avg_frame_rate;
                let webm_vp9 = (*(*input_video_stream).codecpar).codec_id
                    == AVCodecID::AV_CODEC_ID_VP9
                    && rate.num > 0
                    && (*input_format_ctx).iformat == av_find_input_format(c"matroska".as_ptr());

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
                        AVMediaType::AVMEDIA_TYPE_VIDEO if input_stream == input_video_stream => {
                            // Handle video packet (preserve original keyframe flags)
                            packet.get_mut().stream_index = (*self.video_stream.st).index;

                            let output_base = (*self.video_stream.st).time_base;
                            if webm_vp9 {
                                // Our VP9 segments emit one packet per displayed frame.
                                // WebM often gives it no duration. Round the absolute
                                // endpoint so segment boundaries cannot lose a frame
                                // or accumulate millisecond rounding at e.g. 60 fps.
                                frame_index += 1;
                                let end = av_rescale_q(
                                    frame_index,
                                    AVRational {
                                        num: rate.den,
                                        den: rate.num,
                                    },
                                    output_base,
                                );
                                let raw = packet.get_mut();
                                raw.pts = file_video_end;
                                raw.dts = file_video_end;
                                raw.duration = end - file_video_end;
                            } else if let Some(frame_base) = matroska_frame_base {
                                // Packet order is decode order, not presentation order. Convert
                                // the PTS and origin separately before subtracting: the difference
                                // between two rounded millisecond times can be off by a frame.
                                let input = &*input_video_stream;
                                let frame = |t| av_rescale_q(t, input.time_base, frame_base);
                                let timestamp = |i| av_rescale_q(i, frame_base, output_base);
                                let raw = packet.get_mut();
                                if raw.pts == AV_NOPTS_VALUE {
                                    avformat_close_input(&raw mut input_format_ctx);
                                    return Err(RenderEncodingError::CantWriteFrame(
                                        "Matroska video packet has no presentation timestamp"
                                            .into(),
                                    ));
                                }
                                let shift = *video_shift.get_or_insert_with(|| {
                                    let start = match input.start_time {
                                        AV_NOPTS_VALUE => raw.pts,
                                        t => t,
                                    };
                                    frame_index - frame(start)
                                });
                                let pts = frame(raw.pts) + shift;
                                raw.pts = timestamp(pts);
                                raw.duration = timestamp(pts + 1) - raw.pts;
                                // The first packets of each segment may have no DTS. Use the
                                // probed reorder delay instead of shifting the missing sentinel.
                                raw.dts = timestamp(match raw.dts {
                                    AV_NOPTS_VALUE => {
                                        frame_index - i64::from((*input.codecpar).video_delay)
                                    }
                                    t => frame(t) + shift,
                                });
                                frame_index += 1;
                            } else {
                                let input_base = (*input_video_stream).time_base;
                                av_packet_rescale_ts(packet.get(), input_base, output_base);

                                // MP4 stores a nonzero start in an edit list with
                                // millisecond precision. Preserve B-frame reordering.
                                let shift = *video_shift.get_or_insert_with(|| {
                                    let start = match (*input_video_stream).start_time {
                                        AV_NOPTS_VALUE => (*packet.get()).pts,
                                        t => av_rescale_q(t, input_base, output_base),
                                    };
                                    next_video_start - start
                                });
                                packet.get_mut().pts += shift;
                                if (*packet.get()).dts != AV_NOPTS_VALUE {
                                    packet.get_mut().dts += shift;
                                }
                            }
                            file_video_end =
                                file_video_end.max((*packet.get()).pts + (*packet.get()).duration);

                            if (*packet.get()).dts != AV_NOPTS_VALUE {
                                if let Some(last_mux_dts) = last_video_mux_dts.as_mut() {
                                    validate_non_monotous_dts(packet.get(), last_mux_dts, self.oc);
                                }
                                last_video_mux_dts = Some((*packet.get()).dts);
                            }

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
                            if let Some(audio_stream) = self.audio_stream.as_ref() {
                                packet.get_mut().stream_index = (*audio_stream.st).index;

                                // Apply DTS validation for audio packets too
                                if let Some(last_mux_dts) = last_audio_mux_dts.as_mut() {
                                    validate_non_monotous_dts(packet.get(), last_mux_dts, self.oc);
                                }
                                last_audio_mux_dts = Some((*packet.get()).dts);

                                av_packet_rescale_ts(
                                    packet.get(),
                                    (*input_stream).time_base,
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
                        _ => av_packet_unref(packet.get()),
                    }
                }

                avformat_close_input(&raw mut input_format_ctx);
                next_video_start = file_video_end;
            }

            Ok(())
        }
    }
}

/// [`concat_video_files_with_audio`] for the segments of a render. They have no audio of
/// their own, so without an audio map the output gets no audio stream. An empty map, such as
/// the one of silent scenes, still gives a silent track.
#[doc(hidden)]
pub unsafe fn concat_rendered_segments(
    files: &[PathBuf],
    output: &Path,
    audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
    render_options: &RenderOptions,
    ctx: &FFramesContext,
    logger: &Arc<dyn super::fframes_logger::FFramesLogger>,
) -> Result<(), RenderEncodingError> {
    unsafe {
        let audio_options = audio_map.map(|_| &render_options.audio_encoder_options);
        let mut encoder = allocate_output(output, audio_options)?;
        copy_segments(
            &mut encoder,
            files,
            output,
            ctx.time_base.fps as i32,
            SegmentTiming::Rendered,
        )?;
        encoder.fill_audio_stream(
            audio_map,
            ctx,
            render_options.output_frame_range(ctx.duration_in_frames),
            render_options.audio_mix,
            logger,
        )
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
        let mut encoder = allocate_output(output, Some(&render_options.audio_encoder_options))?;
        copy_segments(
            &mut encoder,
            files,
            output,
            ctx.time_base.fps as i32,
            SegmentTiming::Source,
        )?;
        encoder.fill_audio_stream(
            audio_map,
            ctx,
            render_options.output_frame_range(ctx.duration_in_frames),
            render_options.audio_mix,
            logger,
        )
    }
}

#[cfg(all(test, feature = "h264"))]
mod tests {
    use super::*;
    use crate::FFramesLoggerVariant;
    use crate::renderer::encoder::{EncoderFrame, EncoderOutput};
    use crate::renderer::fframes_logger::make_logger;

    const FPS: i32 = 60;
    const SEGMENT_FRAMES: i64 = 7;

    fn context(fps: usize) -> FFramesContext<'static, 'static> {
        FFramesContext {
            mode: crate::FFramesMode::Renderer,
            time_base: crate::TimeBase {
                fps,
                sample_rate: 44100,
            },
            duration_in_frames: 1,
            current_video_size: crate::VideoSize {
                width: 4,
                height: 2,
            },
            scenes: None,
            media_source: None,
            font_source: None,
            abort_signal: None,
        }
    }

    fn read_packets(path: &Path, ticks_per_second: i32) -> Vec<(i64, i64, i64, Vec<u8>)> {
        unsafe {
            let mut input = std::ptr::null_mut();
            let stream = open_video_stream(path, &mut input).unwrap();
            let mut packet = AvPacketAutoFree::new();
            let mut packets = Vec::new();
            while av_read_frame(input, packet.get()) >= 0 {
                if (*packet.get()).stream_index == (*stream).index {
                    av_packet_rescale_ts(
                        packet.get(),
                        (*stream).time_base,
                        AVRational {
                            num: 1,
                            den: ticks_per_second,
                        },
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

    #[test]
    fn remux_preserves_packets_and_timing_with_b_frames() {
        let directory =
            std::env::temp_dir().join(format!("fframes-remux-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let logger = make_logger(FFramesLoggerVariant::Silent);
        for (codec_name, extension, fps) in [
            ("libx264", "mp4", FPS),
            ("mpeg4", "mp4", FPS),
            ("libx264", "mkv", FPS),
            // Frames 13, 14 and 15 land at 16, 18 and 19 ms. Rounding the
            // differences from 16 ms to frames would give indices 0, 2, 2.
            ("libx264", "mkv", 800),
            ("ffv1", "mkv", FPS),
            #[cfg(feature = "vpx")]
            ("libvpx-vp9", "webm", FPS),
        ] {
            let header_copy =
                (codec_name == "libx264" && extension == "mp4") || codec_name == "libvpx-vp9";
            let codec_params: &[(&str, &str)] = match codec_name {
                // Make the B-frame pattern independent of x264's scene analysis.
                "libx264" => &[
                    ("preset", "veryfast"),
                    ("threads", "1"),
                    ("bf", "2"),
                    ("x264-params", "b-adapt=0:scenecut=0"),
                ],
                "mpeg4" => &[("threads", "1"), ("bf", "0")],
                _ => &[("threads", "1")],
            };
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
            let mut expected_packets = Vec::new();
            let ticks = if extension == "mp4" { fps } else { 1000 };
            let timestamp = |frame| unsafe {
                av_rescale_q(
                    frame,
                    AVRational { num: 1, den: fps },
                    AVRational { num: 1, den: ticks },
                )
            };
            for segment in 0..3 {
                let path = directory.join(format!("{segment}-{codec_name}-{fps}.{extension}"));
                unsafe {
                    let encoder = Encoder::new(
                        EncoderOutput::IntermediateChunk,
                        64,
                        48,
                        fps,
                        &path,
                        &options,
                        &logger,
                    )
                    .unwrap();
                    let mut frame = EncoderFrame::new(&encoder.video_stream).unwrap();
                    for index in 0..SEGMENT_FRAMES {
                        let shade = 64 + segment as u8 * 40 + index as u8 * 4;
                        frame.fill_from_rgba_pixmap(&[shade; 64 * 48 * 4]);
                        // Nonzero starts and fractional-second segment boundaries.
                        frame.set_pts(13 + segment * SEGMENT_FRAMES + index);
                        encoder.send_frame(&encoder.video_stream, &frame).unwrap();
                    }
                    encoder.flush_stream(&encoder.video_stream).unwrap();
                }
                let packets = read_packets(&path, fps);
                if codec_name == "libx264" {
                    assert!(packets.windows(2).any(|pair| pair[0].0 > pair[1].0));
                }
                // Keep the PTS with its payload. Sorting alone would miss
                // assigning presentation timestamps in decode order.
                expected_packets.extend(
                    packets
                        .into_iter()
                        .map(|(pts, _, _, bytes)| (timestamp(pts - 13), bytes)),
                );
                files.push(path);
            }

            let output = directory.join(format!("out-{codec_name}-{fps}.{extension}"));
            unsafe {
                let mut encoder = allocate_output(&output, None).unwrap();
                copy_segments(&mut encoder, &files, &output, fps, SegmentTiming::Rendered).unwrap();
                let filename = c_path(&files[0]).unwrap();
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
                    header_copy
                );
                avformat_close_input(&raw mut input);
            }

            if codec_name == "ffv1" {
                // Imported clips can have a different frame rate from the project.
                let imported = directory.join("imported.mkv");
                let source = read_packets(&files[0], 1000);
                let origin = source[0].0;
                unsafe {
                    concat_video_files_with_audio(
                        &files[..1],
                        &imported,
                        None,
                        &options,
                        &context(30),
                        &logger,
                    )
                    .unwrap();
                }
                let copied = read_packets(&imported, 1000);
                assert!(
                    copied
                        .iter()
                        .map(|p| p.0)
                        .eq(source.iter().map(|p| p.0 - origin))
                );
            }

            let packets = read_packets(&output, ticks);
            assert_eq!(packets.len(), (3 * SEGMENT_FRAMES) as usize);
            if extension != "mp4" {
                // Matroska demuxers can report a rounded or missing packet duration.
                // Check the actual file end as well as the presentation timestamps.
                let duration = unsafe {
                    let mut input = std::ptr::null_mut();
                    open_video_stream(&output, &mut input).unwrap();
                    let duration = (*input).duration;
                    avformat_close_input(&raw mut input);
                    duration
                };
                assert_eq!(duration, timestamp(3 * SEGMENT_FRAMES) * 1000);
            }
            let dts: Vec<_> = packets
                .iter()
                .map(|p| p.1)
                .filter(|&dts| dts != AV_NOPTS_VALUE)
                .collect();
            assert!(dts.windows(2).all(|pair| pair[0] < pair[1]));
            if extension == "mp4" {
                assert_eq!(dts.len(), packets.len());
                assert!(packets.iter().all(|packet| packet.2 == 1));
            }
            let mut pts: Vec<_> = packets.iter().map(|packet| packet.0).collect();
            pts.sort_unstable();
            assert_eq!(
                pts,
                (0..3 * SEGMENT_FRAMES).map(timestamp).collect::<Vec<_>>(),
                "{codec_name} {extension} {fps} fps"
            );
            assert_eq!(
                packets
                    .into_iter()
                    .map(|packet| (packet.0, packet.3))
                    .collect::<Vec<_>>(),
                expected_packets
            );
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn concat_copies_packets_only_from_the_first_video() {
        use std::ptr::{null, null_mut};

        let dir = std::env::temp_dir().join(format!("fframes-tracks-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let input = dir.join("two.mov");
        let output = dir.join("one.mov");
        let name = std::ffi::CString::new(input.to_str().unwrap()).unwrap();

        // Two 4x2 RGB tracks with one distinct uncompressed picture each.
        unsafe {
            let mut oc = null_mut();
            let status = avformat_alloc_output_context2(&raw mut oc, null(), null(), name.as_ptr());
            assert_eq!(status, 0);
            for den in [60_000, 30_000] {
                let st = avformat_new_stream(oc, null());
                assert!(!st.is_null());
                (*st).time_base = AVRational { num: 1, den };
                let codec = &mut *(*st).codecpar;
                codec.codec_type = AVMediaType::AVMEDIA_TYPE_VIDEO;
                codec.codec_id = AVCodecID::AV_CODEC_ID_RAWVIDEO;
                codec.format = AVPixelFormat::AV_PIX_FMT_RGB24 as i32;
                codec.width = 4;
                codec.height = 2;
            }
            let status = avio_open(&raw mut (*oc).pb, name.as_ptr(), AVIO_FLAG_WRITE);
            assert_eq!(status, 0);
            assert!(avformat_write_header(oc, null_mut()) >= 0);
            let mut packet = AvPacketAutoFree::new();
            for (index, gray) in [32, 192].into_iter().enumerate() {
                let p = packet.get_mut();
                assert_eq!(av_new_packet(p, 24), 0);
                std::ptr::write_bytes(p.data, gray, 24);
                p.stream_index = index as i32;
                p.flags = AV_PKT_FLAG_KEY;
                p.pts = 0;
                p.dts = 0;
                p.duration = 1_000;
                assert_eq!(av_interleaved_write_frame(oc, p), 0);
            }
            assert_eq!(av_write_trailer(oc), 0);
            avio_closep(&raw mut (*oc).pb);
            avformat_free_context(oc);
        }

        let ctx = context(FPS as usize);
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let options = RenderOptions::default();
        unsafe {
            concat_video_files_with_audio(&[input], &output, None, &options, &ctx, &logger)
                .unwrap();
        }
        let packets = read_packets(&output, FPS);
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0].2, 1); // 1,000 ticks at 60,000 ticks per second.
        assert_eq!(packets[0].3, [32; 24]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
