use crate::{
    AudioData, AudioMap, AudioTimestamp, AudioTrack, Duration, DynamicMediaProvider,
    EncoderOptions, FFramesContext, FFramesLoggerVariant, Frame, RenderOptions, Svgr, Video,
    cpu::CpuRenderingBackend,
    ffmpeg_sys_fframes::AVERROR_STREAM_NOT_FOUND,
    media::{FFramesMediaError, PreloadedAudioData},
};

enum Clip {
    Silent,
    EmptyMap,
    Muted,
}

impl Video for Clip {
    const FPS: usize = 10;
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(4)
    }

    fn audio(&self) -> AudioMap<'_> {
        match self {
            Self::Silent => AudioMap::none(),
            Self::EmptyMap => AudioMap(Some(Vec::new())),
            Self::Muted => AudioMap::from([AudioTrack::new(
                "signal.wav",
                AudioTimestamp::Second(0.)..AudioTimestamp::Eof,
            )
            .volume(0.)]),
        }
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"></svg>)
    }
}

fn render_audio(clip: Clip, workers: usize, audio_encoder: &str) -> Option<usize> {
    let media = DynamicMediaProvider::default().with_audio(
        "signal.wav",
        AudioData::Preloaded(PreloadedAudioData {
            samples: vec![0.25; 44100].into(),
            right: None,
            sample_rate: 44100,
        }),
    );
    // Matroska keeps even an audio stream with no packets in its header.
    let path = std::env::temp_dir().join(format!("fframes-tracks-{}.mkv", uuid::Uuid::new_v4()));
    crate::render(
        &path,
        &clip,
        CpuRenderingBackend {
            concurrency: workers,
            ..Default::default()
        },
        &RenderOptions {
            media: Some(&media),
            logger: FFramesLoggerVariant::Silent,
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("ffv1"),
                segment_frames: Some(2),
                ..Default::default()
            },
            audio_encoder_options: EncoderOptions {
                preferred_encoder: Some(audio_encoder),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();

    let audio = PreloadedAudioData::decode_raw_file(None, &path);
    std::fs::remove_file(path).unwrap();
    match audio {
        Err(FFramesMediaError::LibAVAudioDecodingError((AVERROR_STREAM_NOT_FOUND, _))) => None,
        Ok(audio) => {
            assert!(audio.samples.iter().all(|sample| *sample == 0.));
            Some(audio.samples.len())
        }
        Err(err) => panic!("failed to decode output audio: {err:?}"),
    }
}

#[test]
fn video_only_exports_skip_the_audio_encoder() {
    for workers in [1, 2] {
        assert_eq!(render_audio(Clip::Silent, workers, "pcm_s16le"), None);
        // Silent scenes can resolve to Some(empty). Opening this encoder would fail.
        assert_eq!(
            render_audio(Clip::EmptyMap, workers, "invalid\0encoder"),
            None
        );
    }
}

#[test]
fn a_muted_track_still_creates_an_audio_stream() {
    for workers in [1, 2] {
        assert_eq!(
            render_audio(Clip::Muted, workers, "pcm_s16le"),
            Some(4 * 44100 / Clip::FPS)
        );
    }
}
