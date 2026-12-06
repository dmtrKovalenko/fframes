use super::{
    encoder::Encoder,
    encoder_frame::EncoderFrame,
    renderer_error::{RenderEncodingError, RenderEncodingResult},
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

unsafe fn open_file_stream(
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

unsafe fn create_encoder_copy_from_file(
    file: &Path,
    output: &Path,
    render_options: &RenderOptions,
) -> Result<Encoder, RenderEncodingError> {
    unsafe {
        let mut input_format_ctx: *mut AVFormatContext = std::ptr::null_mut();
        let mut output_format_ctx: *mut AVFormatContext = std::ptr::null_mut();

        let output_file = CString::new(output.to_string_lossy().as_ref())
            .map_err(RenderEncodingError::CStringError)?;
        let input_video_stream =
            open_file_stream(file, &mut input_format_ctx, AVMediaType::AVMEDIA_TYPE_VIDEO)?;
        let output_error = |code| {
            RenderEncodingError::FFmpegError(
                code,
                format!(
                    "Cannot open output file {}: {}",
                    output.display(),
                    crate::renderer::encoder::av_error_to_string(code)
                ),
            )
        };
        let status = avformat_alloc_output_context2(
            &raw mut output_format_ctx,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            output_file.as_ptr(),
        );

        if status < 0 {
            avformat_close_input(&raw mut input_format_ctx);
            return Err(output_error(status));
        }
        let output_video_stream = avformat_new_stream(output_format_ctx, std::ptr::null_mut());
        let mut audio_stream =
            match Stream::make_audio(output_format_ctx, &render_options.audio_encoder_options) {
                Ok(audio_stream) => audio_stream,
                Err(err) => {
                    avformat_close_input(&raw mut input_format_ctx);
                    avformat_free_context(output_format_ctx);
                    return Err(err);
                }
            };

        avcodec_parameters_copy(
            (*output_video_stream).codecpar,
            (*input_video_stream).codecpar,
        );
        (*output_video_stream).time_base = (*input_video_stream).time_base;

        avformat_close_input(&raw mut input_format_ctx);
        let status = avio_open(
            &raw mut (*output_format_ctx).pb,
            output_file.as_ptr(),
            AVIO_FLAG_WRITE,
        );

        // `Encoder::drop` writes the trailer, which libavformat only allows
        // after a successful header write, so the encoder is only built once
        // the header is out and a failed header releases the context by hand.
        let result = if status < 0 {
            Err(output_error(status))
        } else {
            crate::renderer::encoder::write_header(output_format_ctx, true)
        };
        if let Err(err) = result {
            audio_stream.free();
            if !(*output_format_ctx).pb.is_null() {
                avio_closep(&raw mut (*output_format_ctx).pb);
            }
            avformat_free_context(output_format_ctx);
            return Err(err);
        }

        Ok(Encoder {
            video_stream: Stream {
                st: output_video_stream,
                enc: std::ptr::null_mut(),
                variant: StreamVariant::Video,
            },
            audio_stream: Some(audio_stream),
            oc: output_format_ctx,
        })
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

    /// Count video frames across segments. `WebM` and Matroska packets can have zero
    /// duration, so the last PTS plus duration can fall one frame short.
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

                let mut frame_shift = None;
                let input_time_base = (*input_video_stream).time_base;
                let start = (*input_video_stream).start_time;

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

                            // Round both timestamps to frames before subtracting. A difference
                            // of two rounded millisecond timestamps can be off by a frame.
                            av_packet_rescale_ts(packet.get(), input_time_base, frame_time_base);
                            let video = packet.get_mut();
                            let shift = *frame_shift.get_or_insert_with(|| {
                                let first = if start == AV_NOPTS_VALUE {
                                    video.pts
                                } else {
                                    av_rescale_q(start, input_time_base, frame_time_base)
                                };
                                frames_written - first
                            });
                            video.pts += shift;
                            if video.dts != AV_NOPTS_VALUE {
                                video.dts += shift;
                            }
                            // B-frames can arrive out of presentation order.
                            let next = video.pts + 1;
                            frames_written = frames_written.max(next);
                            av_packet_rescale_ts(video, frame_time_base, output_time_base);
                            if video.duration == 0 {
                                video.duration =
                                    av_rescale_q(next, frame_time_base, output_time_base)
                                        - video.pts;
                            }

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

    const SEGMENT_FRAMES: i64 = 7;

    struct Packet {
        pts: i64,
        dts: i64,
        duration: i64,
        data: Vec<u8>,
    }

    fn read_packets(path: &Path) -> (AVRational, Vec<Packet>) {
        unsafe {
            let mut input = std::ptr::null_mut();
            let stream =
                open_file_stream(path, &mut input, AVMediaType::AVMEDIA_TYPE_VIDEO).unwrap();
            let mut packet = AvPacketAutoFree::new();
            let mut packets = Vec::new();
            while av_read_frame(input, packet.get()) >= 0 {
                if (*packet.get()).stream_index == (*stream).index {
                    let raw = packet.get_mut();
                    packets.push(Packet {
                        pts: raw.pts,
                        dts: raw.dts,
                        duration: raw.duration,
                        data: std::slice::from_raw_parts(raw.data, raw.size as usize).to_vec(),
                    });
                }
                av_packet_unref(packet.get());
            }
            let time_base = (*stream).time_base;
            avformat_close_input(&raw mut input);
            (time_base, packets)
        }
    }

    fn check_remux(codec_name: &'static str, extension: &str, fps: i32) {
        let directory = temp_directory();
        let codec_params: &[(&str, &str)] = match codec_name {
            "libx264" => &[("preset", "veryfast"), ("threads", "1"), ("bf", "2")],
            "mpeg4" => &[("threads", "1"), ("bf", "0")],
            _ => &[("threads", "1")],
        };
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
                    fps,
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
            expected_data.extend(read_packets(&path).1.into_iter().map(|packet| packet.data));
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
                codec_name == "libx264" && extension == "mp4"
            );
            avformat_close_input(&raw mut input);
            encoder.fill_streams_from_files(&files, fps).unwrap();
        }

        let (time_base, packets) = read_packets(&output);
        let frame_time_base = AVRational { num: 1, den: fps };
        // Compare raw timestamps to a single uninterrupted encode, including rounding
        // at fractional millisecond boundaries. B-frames may arrive out of order.
        let mut pts: Vec<_> = packets.iter().map(|p| p.pts).collect();
        if codec_name == "libx264" {
            pts.sort_unstable();
        }
        let expected: Vec<_> = (0..3 * SEGMENT_FRAMES)
            .map(|frame| unsafe { av_rescale_q(frame, frame_time_base, time_base) })
            .collect();
        assert_eq!(pts, expected);
        // The first Matroska B-frames can have no decoding timestamp.
        let dts: Vec<_> = packets
            .iter()
            .map(|p| p.dts)
            .filter(|&d| d != AV_NOPTS_VALUE)
            .collect();
        assert!(dts.windows(2).all(|pair| pair[0] < pair[1]), "{dts:?}");
        if extension == "mp4" {
            assert_eq!(dts.len(), packets.len());
            assert!(
                packets
                    .iter()
                    .all(|p| unsafe { av_rescale_q(p.duration, time_base, frame_time_base) } == 1)
            );
        }
        assert_eq!(
            packets.into_iter().map(|p| p.data).collect::<Vec<_>>(),
            expected_data
        );
        std::fs::remove_dir_all(directory).unwrap();
    }

    fn temp_directory() -> PathBuf {
        let directory =
            std::env::temp_dir().join(format!("fframes-remux-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    #[test]
    fn remux_preserves_packets_and_timing_with_b_frames() {
        check_remux("libx264", "mp4", 60);
        check_remux("mpeg4", "mp4", 60);
    }

    #[test]
    fn remux_keeps_matroska_segments_apart_with_b_frames() {
        check_remux("libx264", "mkv", 60);
    }

    #[test]
    fn remux_rounds_matroska_timestamps_before_subtracting_the_start() {
        // Frames 13, 14, 15 become 16, 18, 19 ms. Subtracting 16 ms first
        // would turn these into frames 0, 2, 2 instead of 0, 1, 2.
        check_remux("libx264", "mkv", 800);
    }

    #[cfg(all(feature = "vpx", feature = "opus"))]
    #[test]
    fn remux_keeps_webm_segments_apart() {
        check_remux("libvpx-vp9", "webm", 60);
    }
}
