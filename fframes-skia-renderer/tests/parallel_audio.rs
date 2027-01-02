use std::fs;

use fframes::{
    AudioData, AudioMap, AudioTimestamp::Second, Duration, DynamicMediaProvider, EncoderOptions,
    FFramesContext, FFramesLoggerVariant, Frame, RenderOptions, Svgr, Video,
    media::PreloadedAudioData,
};
use fframes_skia_renderer::{SkiaCpuCtx, SkiaFFramesRenderer, SkiaPipelineConfig};

struct Clip;

impl Video for Clip {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const FPS: usize = 24;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(1.)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([("pulse.wav", Second(0.)..Second(1.))])
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        fframes::svgr!(<svg width="64" height="48" />)
    }
}

#[test]
fn parallel_export_keeps_audio_in_sync_after_trimming() {
    let mut samples = vec![0.; 48_000];
    samples[24_000..24_048].fill(0.6);
    let media = DynamicMediaProvider::default().with_audio(
        "pulse.wav",
        AudioData::Preloaded(PreloadedAudioData {
            samples: samples.into(),
            right: None,
            sample_rate: 48_000,
        }),
    );
    let dir = std::env::temp_dir().join(format!("skia-audio-{}", uuid::Uuid::new_v4()));
    let output = dir.join("clip.mp4");
    let skia = SkiaCpuCtx::new(Clip::WIDTH, Clip::HEIGHT);
    let pipeline = SkiaPipelineConfig {
        encoder_threads: 2,
        ..Default::default()
    };
    fframes::render(
        &output,
        &Clip,
        SkiaFFramesRenderer::new(pipeline, &skia),
        &RenderOptions {
            logger: FFramesLoggerVariant::Silent,
            media: Some(&media),
            tmp_files_directory: Some(&dir),
            frame_range: Some(6..18),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                segment_frames: Some(4),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    let audio = PreloadedAudioData::decode_raw_file(None, &output).unwrap();
    fs::remove_dir_all(dir).unwrap();

    // Trimming six frames at 24 fps moves the pulse from 0.5 s to 0.25 s.
    let pulse = audio.samples.iter().position(|v| v.abs() > 0.2).unwrap();
    assert!(pulse.abs_diff(audio.sample_rate as usize / 4) < audio.sample_rate as usize / 1000);
}
