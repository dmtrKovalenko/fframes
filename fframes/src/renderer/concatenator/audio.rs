use std::{
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

use super::{
    AvPacketAutoFree, Encoder, RenderEncodingError, Stream, allocate_output,
    concat_rendered_segments, copy_segments,
};
use crate::ffmpeg_sys_fframes::*;
use crate::renderer::{
    EncoderFrame, FFramesLogger, FFramesRendererError, FFramesRendererResult, RenderEncodingResult,
};
use crate::{
    AbortSignal, AudioMixOptions, AudioMixer, AudioTimelineSamples, AudioTimelineUnit,
    FFramesContext, RenderOptions, ResolvedAudioMap,
};

/// A sequential mix, in the actual encoder's sample rate. It can pause between
/// frames without resetting the limiter, track effects or presentation clock.
struct AudioFrames<'m> {
    mixer: AudioMixer<'m>,
    frame: EncoderFrame,
    left: Vec<f32>,
    right: Vec<f32>,
    first_sample: usize,
    stream_samples: usize,
    pts: usize,
    small_last_frame: bool,
}

impl<'m> AudioFrames<'m> {
    unsafe fn new(
        audio_stream: &Stream,
        audio_map: &ResolvedAudioMap<AudioTimelineSamples>,
        ctx: &FFramesContext<'_, 'm>,
        frame_range: Range<usize>,
        mix_options: AudioMixOptions,
        logger: &dyn FFramesLogger,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            // The encoder may run at another rate than requested (Opus is 48 kHz only);
            // mix at the rate it actually encodes.
            let output_time_base = crate::TimeBase {
                fps: ctx.time_base.fps,
                sample_rate: (*audio_stream.enc).sample_rate as usize,
            };
            let sample_at =
                |frame| AudioTimelineSamples::from_frames(frame, &output_time_base).as_usize();
            let first_sample = sample_at(frame_range.start);
            let end_sample = sample_at(frame_range.end);
            let stream_samples = end_sample - first_sample;

            let mixer = AudioMixer::new_rescaled(
                Some(audio_map),
                ctx.time_base.sample_rate,
                ctx.media_source,
                output_time_base.sample_rate,
                first_sample..end_sample,
                sample_at(ctx.duration_in_frames),
                mix_options,
            );
            for file in mixer.missing_files() {
                logger.warn(&format!(
                    "audio \"{file}\" is in the audio map but not in the media provider"
                ));
            }

            let frame = EncoderFrame::new(audio_stream)?;
            let capabilities = (*(*audio_stream.enc).codec).capabilities;
            let variable_frame_size = capabilities & AV_CODEC_CAP_VARIABLE_FRAME_SIZE as i32 != 0;
            let small_last_frame =
                variable_frame_size || capabilities & AV_CODEC_CAP_SMALL_LAST_FRAME as i32 != 0;
            // Variable frame size encoders (pcm) report 0, the frame buffer holds 10000.
            let frame_size = match (*audio_stream.enc).frame_size as usize {
                0 => 4096,
                size => size,
            };

            // Progress reporting must never abort the encoding itself.
            let _ = logger.init_audio_encoding(stream_samples.div_ceil(frame_size));

            Ok(Self {
                mixer,
                frame,
                left: vec![0.; frame_size],
                right: vec![0.; frame_size],
                first_sample,
                stream_samples,
                pts: 0,
                small_last_frame,
            })
        }
    }

    fn next(&mut self) -> RenderEncodingResult<Option<&EncoderFrame>> {
        if self.pts >= self.stream_samples {
            return Ok(None);
        }
        let size = self.left.len();
        let mixed = (self.stream_samples - self.pts).min(size);
        let samples = if self.small_last_frame { mixed } else { size };
        self.left[mixed..samples].fill(0.);
        self.right[mixed..samples].fill(0.);
        self.mixer.render(
            self.first_sample + self.pts,
            &mut self.left[..mixed],
            &mut self.right[..mixed],
        );
        unsafe {
            self.frame.fill_from_stereo(
                self.pts as i64,
                &self.left[..samples],
                &self.right[..samples],
            )?;
        }
        self.pts += samples;
        Ok(Some(&self.frame))
    }
}

impl Encoder {
    unsafe fn finish_audio(
        &self,
        stream: &Stream,
        frames: Option<AudioFrames<'_>>,
        logger: &dyn FFramesLogger,
    ) -> RenderEncodingResult<()> {
        unsafe {
            if let Some(mut frames) = frames {
                while let Some(frame) = frames.next()? {
                    self.send_frame(stream, frame)?;
                    logger.log_audio_frame();
                }
            }
            // AAC holds back its last frames. Drain them only after all
            // preceding packets have been written to the output stream.
            self.flush_stream(stream)?;
        }
        logger.finish_audio_encoding();
        Ok(())
    }

    pub unsafe fn fill_audio_stream(
        &self,
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        ctx: &FFramesContext,
        frame_range: Range<usize>,
        mix_options: AudioMixOptions,
        logger: &Arc<dyn FFramesLogger>,
    ) -> RenderEncodingResult<()> {
        unsafe {
            if let (Some(map), Some(stream)) = (audio_map, &self.audio_stream) {
                let frames =
                    AudioFrames::new(stream, map, ctx, frame_range, mix_options, logger.as_ref())?;
                self.finish_audio(stream, Some(frames), logger.as_ref())?;
            }
        }
        Ok(())
    }
}

/// Mix on the caller while the video workers run. The returned function
/// opens the destination and muxes the completed segments on that same thread.
/// Call it only after every worker and any segment retries have succeeded.
pub fn prepare_render_audio(
    output: &Path,
    map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
    options: &RenderOptions,
    ctx: &FFramesContext,
    logger: &Arc<dyn FFramesLogger>,
    failed: &AtomicBool,
    workers: usize,
) -> FFramesRendererResult<impl FnOnce(&[PathBuf]) -> FFramesRendererResult<()>> {
    let prepared = map
        .filter(|_| workers > 1)
        .map(|map| {
            PreparedAudio::prepare(
                output,
                map,
                options,
                ctx,
                logger.as_ref(),
                failed,
                PreparedAudio::PACKET_BUDGET,
            )
        })
        .transpose()
        .map_err(|err| match err {
            RenderEncodingError::Aborted => FFramesRendererError::Aborted,
            err => FFramesRendererError::ConcatChunkError(err),
        })?;

    Ok(move |files: &[PathBuf]| {
        if let Some(audio) = prepared {
            audio.finish(files, output, ctx.time_base.fps as i32, logger.as_ref())
        } else {
            // Single-worker renders mix here. Without a map the output is video-only.
            unsafe { concat_rendered_segments(files, output, map, options, ctx, logger) }
        }
        .map_err(FFramesRendererError::ConcatChunkError)
    })
}

struct PreparedAudio<'m> {
    encoder: Encoder,
    frames: Option<AudioFrames<'m>>,
    packets: Vec<AvPacketAutoFree>,
}

impl<'m> PreparedAudio<'m> {
    // Stop between audio frames. The final frame can emit several packets.
    // Count packet headers as well so runs of very small packets stay bounded.
    const PACKET_BUDGET: usize = 16 * 1024 * 1024;

    fn prepare(
        output: &Path,
        audio_map: &ResolvedAudioMap<AudioTimelineSamples>,
        options: &RenderOptions,
        ctx: &FFramesContext<'_, 'm>,
        logger: &dyn FFramesLogger,
        failed: &AtomicBool,
        mut budget: usize,
    ) -> RenderEncodingResult<Self> {
        unsafe {
            let encoder = allocate_output(output, Some(&options.audio_encoder_options))?;
            let stream = encoder
                .audio_stream
                .as_ref()
                .ok_or(RenderEncodingError::CannotLocateCodec)?;
            let mut frames = AudioFrames::new(
                stream,
                audio_map,
                ctx,
                options.output_frame_range(ctx.duration_in_frames),
                options.audio_mix,
                logger,
            )?;
            let mut packets = Vec::new();
            while budget > 0 {
                if failed.load(std::sync::atomic::Ordering::Relaxed)
                    || ctx.abort_signal.is_some_and(AbortSignal::is_aborted)
                {
                    return Err(RenderEncodingError::Aborted);
                }
                let Some(frame) = frames.next()? else { break };
                encoder.send_customizable_frame_packet(stream, frame, |packet| {
                    let mut owned = AvPacketAutoFree::new();
                    if owned.get().is_null() {
                        return crate::renderer::FFMPEG_AVERROR(ENOMEM);
                    }
                    budget = budget.saturating_sub(size_of::<AVPacket>() + (*packet).size as usize);
                    for i in 0..(*packet).side_data_elems {
                        let side = &*(*packet).side_data.add(i as usize);
                        budget = budget.saturating_sub(size_of_val(side) + side.size);
                    }
                    // Transfer the reference, including skip-samples side data.
                    // The encoder can reuse its scratch packet on the next call.
                    av_packet_move_ref(owned.get(), packet);
                    packets.push(owned);
                    0
                })?;
                logger.log_audio_frame();
            }
            // Drop completed mixers early, especially tracks with effects.
            let frames = (frames.pts < frames.stream_samples).then_some(frames);
            Ok(Self {
                encoder,
                frames,
                packets,
            })
        }
    }

    fn finish(
        mut self,
        files: &[PathBuf],
        output: &Path,
        fps: i32,
        logger: &dyn FFramesLogger,
    ) -> RenderEncodingResult<()> {
        unsafe {
            copy_segments(
                &mut self.encoder,
                files,
                output,
                fps,
                super::SegmentTiming::Rendered,
            )?;
            let stream = self
                .encoder
                .audio_stream
                .as_ref()
                .ok_or(RenderEncodingError::CannotLocateCodec)?;
            for mut packet in self.packets {
                let status = self.encoder.write_packet(stream, packet.get());
                if status < 0 {
                    return Err(RenderEncodingError::CantWriteFrame(
                        crate::renderer::av_error_to_string(status),
                    ));
                }
            }
            self.encoder.finish_audio(stream, self.frames, logger)
        }
    }
}

#[cfg(all(test, feature = "cpu_renderer", feature = "h264"))]
mod tests {
    use std::{borrow::Cow, fs, sync::atomic::AtomicBool};

    use super::*;
    use crate::{
        AudioData, AudioMap,
        AudioTimestamp::Second,
        DynamicMediaProvider, EncoderOptions, FFramesLoggerVariant, FFramesMode, TimeBase,
        VideoSize,
        media::PreloadedAudioData,
        renderer::{EncoderOutput, concatenator::concat_video_files_with_audio, make_logger},
    };

    #[test]
    fn pausing_audio_at_the_packet_limit_preserves_the_entire_file() {
        let dir = std::env::temp_dir().join(format!("fframes-audio-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        let files = [dir.join("input.mp4")];
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let options = RenderOptions {
            frame_range: Some(3..16),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                ..Default::default()
            },
            ..Default::default()
        };
        let media = DynamicMediaProvider::default().with_audio(
            "tone.wav",
            AudioData::Preloaded(PreloadedAudioData {
                samples: Cow::Owned((0..48000).map(|i| 0.2 * (i as f32 * 0.08).sin()).collect()),
                right: None,
                sample_rate: 48000,
            }),
        );
        let ctx = FFramesContext {
            mode: FFramesMode::Renderer,
            time_base: TimeBase {
                fps: 24,
                sample_rate: 44100,
            },
            duration_in_frames: 24,
            current_video_size: VideoSize {
                width: 64,
                height: 48,
            },
            scenes: None,
            media_source: Some(&media),
            font_source: None,
            abort_signal: None,
        };
        let map = AudioMap::from([("tone.wav", Second(0.)..Second(1.))]);
        let map = map.resolve_with_ctx(&ctx).unwrap().unwrap();
        unsafe {
            let encoder = Encoder::new(
                EncoderOutput::IntermediateChunk,
                64,
                48,
                24,
                &files[0],
                &options,
                &logger,
            )
            .unwrap();
            let mut frame = EncoderFrame::new(&encoder.video_stream).unwrap();
            for i in 0..13 {
                frame.fill_from_rgba_pixmap(&[i * 10; 64 * 48 * 4]);
                frame.set_pts(i64::from(i));
                encoder.send_frame(&encoder.video_stream, &frame).unwrap();
            }
            encoder.flush_stream(&encoder.video_stream).unwrap();
        }
        let serial = dir.join("serial.mp4");
        unsafe {
            concat_video_files_with_audio(&files, &serial, Some(&map), &options, &ctx, &logger)
                .unwrap();
        }
        let expected = fs::read(&serial).unwrap();
        for budget in [1, PreparedAudio::PACKET_BUDGET] {
            let output = dir.join(format!("{budget}.mp4"));
            let prepared = PreparedAudio::prepare(
                &output,
                &map,
                &options,
                &ctx,
                logger.as_ref(),
                &AtomicBool::new(false),
                budget,
            )
            .unwrap();
            assert!(!output.exists());
            assert!(!prepared.packets.is_empty());
            assert_eq!(prepared.frames.is_some(), budget == 1);
            prepared
                .finish(&files, &output, 24, logger.as_ref())
                .unwrap();
            assert!(
                fs::read(output).unwrap() == expected,
                "packet budget {budget}"
            );
        }
        assert!(matches!(
            PreparedAudio::prepare(
                &serial,
                &map,
                &options,
                &ctx,
                logger.as_ref(),
                &AtomicBool::new(true),
                1,
            ),
            Err(RenderEncodingError::Aborted)
        ));
        assert!(
            fs::read(serial).unwrap() == expected,
            "abort changed the file"
        );
        fs::remove_dir_all(dir).unwrap();
    }
}
