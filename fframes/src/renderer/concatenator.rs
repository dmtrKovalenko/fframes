use super::{
    encoder::{Encoder, write_header},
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
    audio: Option<&super::EncoderOptions>,
) -> Result<Encoder, RenderEncodingError> {
    unsafe {
        let mut input_format_ctx: *mut AVFormatContext = std::ptr::null_mut();
        let mut output_format_ctx: *mut AVFormatContext = std::ptr::null_mut();

        let output_file = CString::new(output.to_string_lossy().as_ref())
            .map_err(RenderEncodingError::CStringError)?;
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

        let input_video_stream =
            open_file_stream(file, &mut input_format_ctx, AVMediaType::AVMEDIA_TYPE_VIDEO)
                .inspect_err(|_| avformat_close_input(&raw mut input_format_ctx))?;
        (*output_video_stream).time_base = (*input_video_stream).time_base;
        crate::media::libav_log::clear_last_error();
        let status = avcodec_parameters_copy(
            (*output_video_stream).codecpar,
            (*input_video_stream).codecpar,
        );
        avformat_close_input(&raw mut input_format_ctx);
        if status < 0 {
            return Err(super::encoder::ffmpeg_error_with_cause(status));
        }
        if let Some(options) = audio {
            encoder.audio_stream = Some(Stream::make_audio(output_format_ctx, options)?);
        }
        ffmpeg_action!(
            avio_open(
                &raw mut (*output_format_ctx).pb,
                output_file.as_ptr(),
                AVIO_FLAG_WRITE,
            ),
            RenderEncodingError::CantOpenFile(output.to_owned())
        );
        // Faststart reopens the file for reading to move the index. A write-only
        // destination can still receive a valid file with the index at the end.
        #[cfg(unix)]
        let faststart = rustix::fs::access(output, rustix::fs::Access::READ_OK)
            != Err(rustix::io::Errno::ACCESS);
        #[cfg(not(unix))]
        let faststart = true;
        write_header(&mut encoder, faststart)?;
        Ok(encoder)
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

    unsafe fn fill_streams_from_files(&self, files: &[PathBuf]) -> Result<(), RenderEncodingError> {
        unsafe {
            let mut last_video_mux_dts: Option<i64> = None;
            let mut next_video_start = 0i64;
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

                let mut video_shift: Option<i64> = None;
                let mut file_video_end = next_video_start;

                let read_status = loop {
                    let res = av_read_frame(input_format_ctx, packet.get());
                    if res < 0 {
                        break res;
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

                            av_packet_rescale_ts(
                                packet.get(),
                                (*input_video_stream).time_base,
                                (*self.video_stream.st).time_base,
                            );

                            // Every file continues exactly where the previous one ended.
                            // Its own start is not reliable: mp4 stores a non zero start
                            // in an edit list with millisecond precision.
                            let shift = *video_shift.get_or_insert_with(|| {
                                let start = if (*input_video_stream).start_time == AV_NOPTS_VALUE {
                                    (*packet.get()).pts
                                } else {
                                    av_rescale_q(
                                        (*input_video_stream).start_time,
                                        (*input_video_stream).time_base,
                                        (*self.video_stream.st).time_base,
                                    )
                                };
                                next_video_start - start
                            });
                            packet.get_mut().pts += shift;
                            packet.get_mut().dts += shift;
                            file_video_end =
                                file_video_end.max((*packet.get()).pts + (*packet.get()).duration);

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
                };

                avformat_close_input(&raw mut input_format_ctx);
                if read_status != AVERROR_EOF {
                    return Err(RenderEncodingError::FFmpegError(
                        read_status,
                        super::encoder::av_error_to_string(read_status),
                    ));
                }
                next_video_start = file_video_end;
            }

            Ok(())
        }
    }
}

#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> std::io::Result<bool> {
    use std::os::unix::fs::MetadataExt;
    let a = a.metadata()?;
    let b = b.metadata()?;
    Ok((a.dev(), a.ino()) == (b.dev(), b.ino()))
}

#[cfg(not(unix))]
use same_file::is_same_file as same_file;

pub(super) fn check_silent_path(
    output: &Path,
    silent: &Path,
    files: &[PathBuf],
) -> RenderEncodingResult<()> {
    let collision = || {
        RenderEncodingError::Internal(format!(
            "Silent output {} must be distinct from the main output and video segments",
            silent.display()
        ))
    };
    if output == silent {
        return Err(collision());
    }
    // Some muxers (e.g. Matroska with AAC) shift video timestamps to compensate for
    // audio encoder padding, so the two passes would start at different times.
    let supported = ["mp4", "mov"].iter().any(|ext| {
        [output, silent].iter().all(|path| {
            path.extension()
                .is_some_and(|value| value.eq_ignore_ascii_case(ext))
        })
    });
    if !supported {
        return Err(RenderEncodingError::Internal(
            "Both outputs must use the same extension (.mp4 or .mov)".into(),
        ));
    }
    // FFmpeg opens UTF-8 filenames and interprets URL schemes as protocols.
    for path in [output, silent] {
        if path.to_str().is_none() || (path.is_relative() && path.to_string_lossy().contains(':')) {
            return Err(RenderEncodingError::CantOpenFile(path.to_owned()));
        }
    }
    let exists = |path: &Path| {
        let invalid = || RenderEncodingError::CantOpenFile(path.to_owned());
        match path.metadata() {
            Ok(meta) if meta.is_file() => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && !path.is_symlink() => Ok(false),
            _ => Err(invalid()),
        }
    };
    let primary_exists = exists(output)?;
    if exists(silent)? {
        for path in std::iter::once(output)
            .filter(|_| primary_exists)
            .chain(files.iter().map(PathBuf::as_path))
        {
            if same_file(path, silent)
                .map_err(|_| RenderEncodingError::CantOpenFile(path.to_owned()))?
            {
                return Err(collision());
            }
        }
    } else if !primary_exists && output.file_name() == silent.file_name() {
        // The files do not exist yet, but their parents can be aliases.
        let parent = |p: &Path| {
            p.parent()
                .filter(|dir| !dir.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .canonicalize()
                .map_err(|_| RenderEncodingError::CantOpenFile(p.to_owned()))
        };
        if parent(output)? == parent(silent)? {
            return Err(collision());
        }
    }
    Ok(())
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
        // Finish the primary file first. Each muxer applies the same timestamp
        // adjustments to the original segments, without encoding video again.
        let mux = |path: &Path, audio: Option<&super::EncoderOptions>| {
            let encoder = create_encoder_copy_from_file(&files[0], path, audio)?;
            encoder.fill_streams_from_files(files)?;
            if encoder.audio_stream.is_some() {
                encoder.fill_audio_stream(
                    audio_map,
                    ctx,
                    render_options.output_frame_range(ctx.duration_in_frames),
                    render_options.audio_mix,
                    logger,
                )?;
            }
            encoder.finish()
        };
        mux(output, Some(&render_options.audio_encoder_options))?;
        if let Some(silent) = &render_options.also_silent {
            check_silent_path(output, silent, files)
                .and_then(|()| mux(silent, None))
                .map_err(|error| RenderEncodingError::SilentCopy {
                    primary: output.to_owned(),
                    silent: silent.clone(),
                    error: Box::new(error),
                })?;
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

    #[test]
    fn silent_output_cannot_overwrite_the_primary_or_a_segment() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let output = dir.join("out.mp4");
        let alias = dir.join("alias.mp4");
        assert!(check_silent_path(&output, &output, &[]).is_err());
        assert!(check_silent_path(&output, &dir.join("silent.mov"), &[]).is_err());
        assert!(check_silent_path(&dir.join("out.ts"), &dir.join("silent.ts"), &[]).is_err());
        assert!(check_silent_path(&dir.join("out.mkv"), &dir.join("silent.mkv"), &[]).is_err());
        assert!(check_silent_path(&output, &dir.join("silent.MP4"), &[]).is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&dir, dir.join("link")).unwrap();
            assert!(check_silent_path(&output, &dir.join("link/out.mp4"), &[]).is_err());
        }
        std::fs::write(&output, b"existing").unwrap();
        std::fs::hard_link(&output, &alias).unwrap();
        assert!(check_silent_path(&output, &alias, &[]).is_err());
        assert!(check_silent_path(&dir.join("other.mp4"), &alias, &[output]).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(feature = "cli")]
    #[test]
    fn render_also_silent_copies_only_video_packets() {
        use crate::cli::{self, Cli, NoArgs};
        use crate::media::PreloadedAudioData;
        use crate::{
            AudioData, AudioMap, AudioTimestamp::Second, Duration, DynamicMediaProvider, Frame,
            Svgr, Video,
        };
        use clap::Parser;

        struct Clip;
        impl Video for Clip {
            const FPS: usize = 60;
            const WIDTH: usize = 64;
            const HEIGHT: usize = 48;

            fn duration(&self) -> Duration<'_> {
                Duration::Seconds(1.)
            }
            fn audio(&self) -> AudioMap<'_> {
                AudioMap::from([("tone", Second(0.)..Second(1.))])
            }
            fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
                crate::svgr!(<svg width="64" height="48"><rect width="64" height="48" fill="red"/></svg>)
            }
        }

        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let output = dir.join("out.mp4");
        // This would be the first segment's name with a shared numbered prefix.
        let silent = dir.join("0000000000.mp4");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(&silent, b"old copy").unwrap();
            std::fs::set_permissions(&silent, std::fs::Permissions::from_mode(0o244)).unwrap();
        }
        let media = DynamicMediaProvider::default().with_audio(
            "tone",
            AudioData::Preloaded(PreloadedAudioData {
                samples: vec![0.2; 44100].into(),
                sample_rate: 44100,
                right: None,
            }),
        );
        let args = Cli::<NoArgs>::try_parse_from([
            "video",
            "render",
            "0.5s..1s",
            "-o",
            output.to_str().unwrap(),
            "--also-silent",
            silent.to_str().unwrap(),
        ])
        .unwrap();
        let status = cli::new(
            &Clip,
            RenderOptions {
                media: Some(&media),
                tmp_files_directory: Some(&dir),
                video_encoder_options: EncoderOptions {
                    preferred_encoder: Some("libx264"),
                    gop_size: 7,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .args(args)
        .run();
        assert_eq!(status, std::process::ExitCode::SUCCESS);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&silent, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let packets = read_packets(&output);
        assert_eq!(packets.len(), 30);
        assert_eq!(packets, read_packets(&silent));
        assert!(
            !PreloadedAudioData::decode_raw_file(None, &output)
                .unwrap()
                .samples
                .is_empty()
        );
        assert!(PreloadedAudioData::decode_raw_file(None, &silent).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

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

    #[test]
    fn remux_preserves_packets_and_timing_with_b_frames() {
        let directory =
            std::env::temp_dir().join(format!("fframes-remux-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let logger = make_logger(FFramesLoggerVariant::Silent);
        // H.264 uses the header fast path; MPEG-4 retains stream probing.
        for (codec_name, header_copy) in [("libx264", true), ("mpeg4", false)] {
            let codec_params: &[(&str, &str)] = if header_copy {
                &[("preset", "veryfast"), ("threads", "1"), ("bf", "2")]
            } else {
                &[("threads", "1"), ("bf", "0")]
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
            let mut expected_data = Vec::new();
            for segment in 0..3 {
                let path = directory.join(format!("{segment}-{codec_name}.mp4"));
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

            let output = directory.join(format!("out-{codec_name}.mp4"));
            let remux = || unsafe {
                let encoder = create_encoder_copy_from_file(
                    &files[0],
                    &output,
                    Some(&options.audio_encoder_options),
                )
                .unwrap();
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
                    header_copy
                );
                avformat_close_input(&raw mut input);
                encoder.fill_streams_from_files(&files).unwrap();
                encoder
            };
            remux().finish().unwrap();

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
            #[cfg(unix)]
            {
                // Faststart must reopen the output while writing the trailer.
                let encoder = remux();
                std::fs::remove_file(&output).unwrap();
                assert!(encoder.finish().is_err());
            }
        }
        std::fs::remove_dir_all(directory).unwrap();
    }
}
