use crate::FFramesMediaError;
use crate::error::Result;
use ffmpeg_sys_fframes::*;
use std::ffi::CString;
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;

/// How the decoder maps the file's channels to the output.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMode {
    /// Everything is downmixed to one channel.
    Mono,
    /// Mono stays mono, stereo stays stereo, anything larger is downmixed to stereo.
    KeepStereo,
}

/// The longest silence put before audio that starts after the video. A later start is taken
/// as a broken timestamp.
const MAX_LEADING_SILENCE_SECONDS: f64 = 3600.;

pub struct AudioDecoder {
    out_channels: usize,
    fmt_context: *mut AVFormatContext,
    decoding_ctx: *mut AVCodecContext,
    swr_ctx: *mut SwrContext,
    avpkt: *mut AVPacket,
    frame: *mut AVFrame,
    stream_idx: i32,
    out_sample_rate: u32,
    /// The first frame was decoded, and the silence before it written.
    started: bool,
}

impl AudioDecoder {
    pub fn new(filename: impl AsRef<Path>, sample_rate: Option<u32>) -> Result<Self> {
        Self::new_with_channels(filename, sample_rate, ChannelMode::Mono)
    }

    pub fn new_with_channels(
        filename: impl AsRef<Path>,
        sample_rate: Option<u32>,
        channel_mode: ChannelMode,
    ) -> Result<Self> {
        crate::libav_log::install();
        let filename = filename.as_ref();
        // FFmpeg passes the original path bytes to the OS on Unix and takes UTF-8 on Windows.
        #[cfg(unix)]
        let filename = CString::new(filename.as_os_str().as_bytes())?;
        #[cfg(not(unix))]
        let filename = CString::new(filename.to_string_lossy().as_ref())?;

        unsafe {
            let mut fmt_context = avformat_alloc_context();
            if fmt_context.is_null() {
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not allocate format context".to_string(),
                ));
            }

            let ret = avformat_open_input(
                &raw mut fmt_context,
                filename.as_ptr(),
                ptr::null_mut(),
                ptr::null_mut(),
            );

            if ret < 0 {
                avformat_free_context(fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not open file".to_string(),
                )));
            }

            let ret = avformat_find_stream_info(fmt_context, ptr::null_mut());
            if ret < 0 {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not find stream info".to_string(),
                )));
            }

            let stream_idx = av_find_best_stream(
                fmt_context,
                AVMediaType::AVMEDIA_TYPE_AUDIO,
                -1,
                -1,
                ptr::null_mut(),
                0,
            );

            if stream_idx < 0 {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    stream_idx,
                    "Could not find fitting audio stream in the media file".to_string(),
                )));
            }

            let streams = std::slice::from_raw_parts_mut(
                (*fmt_context).streams,
                (*fmt_context).nb_streams as usize,
            );
            let audio_stream = *streams[stream_idx as usize];
            let codec_id = (*audio_stream.codecpar).codec_id;

            let codec = avcodec_find_decoder(codec_id);
            if codec.is_null() {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not find encoder".to_string(),
                ));
            }

            let mut decoding_ctx = avcodec_alloc_context3(codec);
            if decoding_ctx.is_null() {
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Error while parsing".to_string(),
                ));
            }

            avcodec_parameters_to_context(decoding_ctx, audio_stream.codecpar);
            // Lets libav move the time of a frame by the samples it skips (Opus, AAC).
            (*decoding_ctx).pkt_timebase = audio_stream.time_base;
            let ret = avcodec_open2(decoding_ctx, codec, ptr::null_mut());
            if ret < 0 {
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Could not open codec".to_string(),
                )));
            }

            let out_sample_rate = sample_rate.unwrap_or((*decoding_ctx).sample_rate as u32);

            let swr_ctx = swr_alloc();
            av_opt_set_int(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("in_sample_rate")?.as_ptr(),
                i64::from((*decoding_ctx).sample_rate),
                0,
            );
            av_opt_set_int(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("out_sample_rate")?.as_ptr(),
                i64::from(out_sample_rate),
                0,
            );

            // Some containers leave the layout unspecified, swr needs a real one.
            let mut in_layout = (*decoding_ctx).ch_layout;
            if in_layout.order == AVChannelOrder::AV_CHANNEL_ORDER_UNSPEC {
                av_channel_layout_default(&raw mut in_layout, in_layout.nb_channels.max(1));
            }

            let out_channels = match channel_mode {
                ChannelMode::KeepStereo if in_layout.nb_channels >= 2 => 2,
                _ => 1,
            };

            av_opt_set_chlayout(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("in_chlayout")?.as_ptr(),
                &raw const in_layout,
                0,
            );

            av_opt_set_chlayout(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("out_chlayout")?.as_ptr(),
                if out_channels == 2 {
                    &STEREO_CH_LAYOUT
                } else {
                    &MONO_CH_LAYOUT
                },
                0,
            );

            av_opt_set_sample_fmt(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("in_sample_fmt")?.as_ptr(),
                (*decoding_ctx).sample_fmt,
                0,
            );
            av_opt_set_sample_fmt(
                swr_ctx.cast::<std::ffi::c_void>(),
                CString::new("out_sample_fmt")?.as_ptr(),
                AVSampleFormat::AV_SAMPLE_FMT_FLTP,
                0,
            );

            let ret = swr_init(swr_ctx);
            if ret < 0 {
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Failed to initialize the resampler context".to_string(),
                )));
            }

            let mut avpkt = av_packet_alloc();
            if avpkt.is_null() {
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not allocate packet".to_string(),
                ));
            }

            let frame = av_frame_alloc();
            if frame.is_null() {
                av_packet_free(&raw mut avpkt);
                avcodec_free_context(&raw mut decoding_ctx);
                avformat_close_input(&raw mut fmt_context);
                return Err(FFramesMediaError::AudioDecodingError(
                    "Could not allocate frame".to_string(),
                ));
            }

            Ok(Self {
                out_channels,
                fmt_context,
                decoding_ctx,
                swr_ctx,
                avpkt,
                frame,
                stream_idx,
                out_sample_rate,
                started: false,
            })
        }
    }

    /// Output samples between the start of the file's video and the decoded frame, the first
    /// one of the audio. 0 for a file without video and for audio that starts first.
    unsafe fn leading_silence(&self) -> usize {
        unsafe {
            let video_idx = crate::video_decoder::best_video_stream(self.fmt_context);
            if video_idx < 0 {
                return 0;
            }

            let video = *(*self.fmt_context).streams.add(video_idx as usize);
            let audio = *(*self.fmt_context).streams.add(self.stream_idx as usize);
            let audio_start = (*self.frame).best_effort_timestamp;
            if (*video).start_time == AV_NOPTS_VALUE || audio_start == AV_NOPTS_VALUE {
                return 0;
            }

            let seconds = audio_start as f64 * av_q2d((*audio).time_base)
                - (*video).start_time as f64 * av_q2d((*video).time_base);
            if !(0. ..=MAX_LEADING_SILENCE_SECONDS).contains(&seconds) {
                return 0;
            }
            (seconds * f64::from(self.out_sample_rate)).round() as usize
        }
    }

    /// Appends `max_samples` of swr output to every channel buffer. `input` is null to drain.
    unsafe fn convert_into(
        &mut self,
        channels: &mut [Vec<f32>],
        max_samples: i32,
        input: *mut *const u8,
        input_samples: i32,
    ) -> Result<()> {
        unsafe {
            let lengths: Vec<usize> = channels.iter().map(Vec::len).collect();
            let mut planes: Vec<*mut u8> = channels
                .iter_mut()
                .zip(&lengths)
                .map(|(channel, len)| {
                    channel.reserve(max_samples.max(0) as usize);
                    channel.as_mut_ptr().add(*len).cast::<u8>()
                })
                .collect();

            let ret = swr_convert(
                self.swr_ctx,
                planes.as_mut_ptr(),
                max_samples,
                input,
                input_samples,
            );
            if ret < 0 {
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Error while resampling".to_string(),
                )));
            }

            for (channel, len) in channels.iter_mut().zip(lengths) {
                channel.set_len(len + ret as usize);
            }

            Ok(())
        }
    }

    unsafe fn decode_packet(
        &mut self,
        channels: &mut [Vec<f32>],
        on_samples: &mut impl FnMut(&mut [Vec<f32>]),
    ) -> Result<()> {
        unsafe {
            let mut ret;

            ret = avcodec_send_packet(self.decoding_ctx, self.avpkt);
            if ret < 0 {
                return Err(FFramesMediaError::LibAVAudioDecodingError((
                    ret,
                    "Error submitting packet to decoder".to_string(),
                )));
            }

            while ret >= 0 {
                ret = avcodec_receive_frame(self.decoding_ctx, self.frame);

                match ret {
                    AVERROR_EOF => {
                        return Ok(());
                    }
                    ret if ret == FFMPEG_AVERROR(EAGAIN) => {
                        return Ok(());
                    }
                    ret if ret < 0 => {
                        return Err(FFramesMediaError::LibAVAudioDecodingError((
                            ret,
                            "Error during decoding".to_string(),
                        )));
                    }
                    _ => (),
                }

                if !self.started {
                    self.started = true;
                    // A late audio track can need up to an hour of silence. Send it
                    // through the same bounded buffers as the actual audio.
                    let mut silence = self.leading_silence();
                    while silence > 0 {
                        let count = silence.min(16_384);
                        for channel in channels.iter_mut() {
                            channel.resize(channel.len() + count, 0.);
                        }
                        on_samples(channels);
                        silence -= count;
                    }
                }

                let nb_samples = av_rescale_rnd(
                    swr_get_delay(self.swr_ctx, (*self.decoding_ctx).sample_rate.into())
                        + i64::from((*self.frame).nb_samples),
                    i64::from(self.out_sample_rate),
                    (*self.decoding_ctx).sample_rate.into(),
                    AVRounding::AV_ROUND_UP,
                );

                self.convert_into(
                    channels,
                    nb_samples as i32,
                    (*self.frame).extended_data.cast::<*const u8>(),
                    (*self.frame).nb_samples,
                )?;
                on_samples(channels);
            }

            Ok(())
        }
    }

    /// Decodes the whole file into one mono channel (see `ChannelMode`). Sample 0 is the start
    /// of the file: audio that starts after the video of the file has silence before it.
    pub fn decode_all_samples(&mut self) -> Result<(u32, Vec<f32>)> {
        let (sample_rate, mut channels) = self.decode_all_channels()?;
        Ok((sample_rate, channels.swap_remove(0)))
    }

    /// Decodes the whole file, one buffer per output channel.
    pub fn decode_all_channels(&mut self) -> Result<(u32, Vec<Vec<f32>>)> {
        self.decode_channels_with(|_| {})
    }

    /// The directory importer can move completed samples out of the buffers.
    /// Both consumers use the same packet, damaged-prefix and flush handling.
    pub(crate) fn decode_channels_with(
        &mut self,
        mut on_samples: impl FnMut(&mut [Vec<f32>]),
    ) -> Result<(u32, Vec<Vec<f32>>)> {
        unsafe {
            let mut samples = vec![Vec::new(); self.out_channels];

            while av_read_frame(self.fmt_context, self.avpkt) >= 0 {
                if (*self.avpkt).stream_index == self.stream_idx
                    && self.decode_packet(&mut samples, &mut on_samples).is_err()
                {
                    // Trailing garbage (ID3 tags, truncated downloads) is
                    // common; keep what decoded so far instead of failing
                    // the whole file.
                    av_packet_unref(self.avpkt);
                    break;
                }

                av_packet_unref(self.avpkt);
            }

            // Flush the decoder
            self.decode_packet(&mut samples, &mut on_samples)?;
            av_frame_unref(self.frame);

            // Drain samples the resampler still buffers.
            let delay = swr_get_delay(self.swr_ctx, i64::from(self.out_sample_rate));
            if delay > 0 {
                self.convert_into(&mut samples, delay as i32, std::ptr::null_mut(), 0)?;
                on_samples(&mut samples);
            }

            Ok((self.out_sample_rate, samples))
        }
    }
}

impl Drop for AudioDecoder {
    fn drop(&mut self) {
        unsafe {
            if !self.decoding_ctx.is_null() {
                avcodec_free_context(&raw mut self.decoding_ctx);
            }
            if !self.fmt_context.is_null() {
                avformat_close_input(&raw mut self.fmt_context);
            }
            if !self.avpkt.is_null() {
                av_packet_free(&raw mut self.avpkt);
            }
            if !self.frame.is_null() {
                av_frame_free(&raw mut self.frame);
            }
            if !self.swr_ctx.is_null() {
                swr_free(&raw mut self.swr_ctx);
            }
        }
    }
}

#[inline(always)]
#[allow(non_snake_case)]
pub const fn FFMPEG_AVERROR(e: std::os::raw::c_int) -> std::os::raw::c_int {
    -e
}

const STEREO_CH_LAYOUT: AVChannelLayout = AVChannelLayout {
    order: AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
    nb_channels: 2,
    u: AVChannelLayout__bindgen_ty_1 {
        mask: AV_CH_LAYOUT_STEREO,
    },
    opaque: std::ptr::null_mut(),
};

const MONO_CH_LAYOUT: AVChannelLayout = AVChannelLayout {
    order: AVChannelOrder::AV_CHANNEL_ORDER_NATIVE,
    nb_channels: 1,
    u: AVChannelLayout__bindgen_ty_1 {
        mask: AV_CH_LAYOUT_MONO,
    },
    opaque: std::ptr::null_mut(),
};

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn test_audio_decoding_mp3() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.mp3"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 926_100);
    }

    #[test]
    fn test_audio_decoding_flac() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.flac"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 926_100);
    }

    #[test]
    fn test_audio_decoding_wav() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.wav"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 926_100);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn decodes_audio_from_non_utf8_filename() {
        use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt};

        // A mono, 8 kHz, 16-bit PCM WAV containing four samples.
        let wav = b"RIFF\x2c\0\0\0WAVE\
            fmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0\
            data\x08\0\0\0\0\x10\0\xf0\0\x20\0\0";
        let dir = std::env::temp_dir().join(format!("fframes-audio-path-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let control = dir.join("audio.wav");
        let non_utf8 = dir.join(OsStr::from_bytes(b"audio\xff.wav"));
        fs::write(&control, wav).unwrap();
        fs::write(&non_utf8, wav).unwrap();

        let expected = crate::PreloadedAudioData::decode_raw_file_stereo(None, &control);
        let actual = crate::PreloadedAudioData::decode_raw_file_stereo(None, &non_utf8);
        fs::remove_dir_all(&dir).unwrap();

        let expected = expected.expect("the UTF-8 control must decode");
        assert_eq!(expected.samples.as_ref(), &[0.125, -0.125, 0.25, 0.0]);
        let actual = actual.expect("the same WAV must decode through its original path");
        assert_eq!(actual.sample_rate, expected.sample_rate);
        assert_eq!(actual.samples, expected.samples);
    }

    #[test]
    fn test_audio_decoding_aac() {
        let mut decoder = AudioDecoder::new(PathBuf::from("test_audio/audio.aac"), None).unwrap();
        let result = decoder.decode_all_samples();
        assert_eq!(result.unwrap().1.len(), 927_744);
    }

    #[test]
    fn keeps_stereo_channels() {
        let mut decoder = AudioDecoder::new_with_channels(
            PathBuf::from("test_audio/audio.wav"),
            None,
            ChannelMode::KeepStereo,
        )
        .unwrap();
        let (_, channels) = decoder.decode_all_channels().unwrap();
        let mut mono = AudioDecoder::new(PathBuf::from("test_audio/audio.wav"), None).unwrap();
        let (_, mono) = mono.decode_all_samples().unwrap();

        assert_eq!(channels.len(), 2, "the test files are stereo");
        assert!(channels.iter().all(|c| c.len() == mono.len()));
    }
}
