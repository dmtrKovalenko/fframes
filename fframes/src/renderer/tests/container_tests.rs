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
            segment_frames: Some(2),
            ..Default::default()
        },
        audio_encoder_options: EncoderOptions {
            preferred_encoder: Some("aac"),
            ..Default::default()
        },
        ..Default::default()
    };
    for concurrency in [1, 2] {
        let dir = std::env::temp_dir().join(format!("fframes-webm-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("previous.webm");
        std::fs::write(&path, b"previous output").unwrap();
        let error = crate::render(
            &path,
            &WithAudio,
            CpuRenderingBackend {
                concurrency,
                ..Default::default()
            },
            &RenderOptions {
                tmp_files_directory: Some(&dir.join("chunks")),
                ..options.clone()
            },
        )
        .unwrap_err()
        .to_string();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(bytes, b"previous output");
        assert!(
            error.contains("WebM") && error.contains("aac") && error.contains("Opus"),
            "{error}"
        );
    }
}
