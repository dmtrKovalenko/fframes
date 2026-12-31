use crate::{
    AudioData, AudioMap, AudioTimestamp, Duration, DynamicMediaProvider, EncoderOptions,
    FFramesContext, FFramesLoggerVariant, Frame, RenderOptions, Svgr, Video,
    cpu::CpuRenderingBackend, media::PreloadedAudioData,
};

struct WithAudio;

impl Video for WithAudio {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const FPS: usize = 24;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(4)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([(
            "signal.wav",
            AudioTimestamp::Second(0.)..AudioTimestamp::Eof,
        )])
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"></svg>)
    }
}

#[test]
fn incompatible_webm_audio_preserves_the_existing_file() {
    let media = DynamicMediaProvider::default().with_audio(
        "signal.wav",
        AudioData::Preloaded(PreloadedAudioData {
            samples: vec![0.25; 44100].into(),
            right: None,
            sample_rate: 44100,
        }),
    );
    let options = RenderOptions {
        media: Some(&media),
        logger: FFramesLoggerVariant::Silent,
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("libvpx-vp9"),
            ..Default::default()
        },
        audio_encoder_options: EncoderOptions {
            preferred_encoder: Some("aac"),
            ..Default::default()
        },
        ..Default::default()
    };
    let path = std::env::temp_dir().join(format!("fframes-{}.webm", uuid::Uuid::new_v4()));
    std::fs::write(&path, b"previous output").unwrap();
    let error = crate::render(&path, &WithAudio, CpuRenderingBackend::default(), &options)
        .unwrap_err()
        .to_string();
    assert!(error.contains("WebM does not support aac"), "{error}");
    assert_eq!(std::fs::read(&path).unwrap(), b"previous output");
    std::fs::remove_file(path).unwrap();
}
