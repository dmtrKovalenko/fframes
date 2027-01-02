use std::sync::atomic::{AtomicUsize, Ordering};

use fframes::{
    AudioMap, Duration, EncoderOptions, FFramesContext, FFramesLoggerVariant, FFramesRendererError,
    Frame, RenderOptions, Svgr, Video,
};
use fframes_skia_renderer::{SkiaCpuCtx, SkiaFFramesRenderer, SkiaPipelineConfig};

struct TwoFrames(AtomicUsize);

impl Video for TwoFrames {
    const FPS: usize = 24;
    const WIDTH: usize = 32;
    const HEIGHT: usize = 32;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(2)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        self.0.fetch_add(1, Ordering::Relaxed);
        fframes::svgr!(<svg width="32" height="32" />)
    }
}

#[test]
fn one_encoder_slot_stops_at_the_first_failed_segment() {
    let video = TwoFrames(AtomicUsize::new(0));
    let skia = SkiaCpuCtx::new(TwoFrames::WIDTH, TwoFrames::HEIGHT);
    let config = SkiaPipelineConfig {
        encoder_threads: 8,
        ..Default::default()
    };
    let dir = std::env::temp_dir().join(format!("fframes-budget-{}", uuid::Uuid::new_v4()));
    let result = fframes::render(
        dir.join("out.mp4"),
        &video,
        SkiaFFramesRenderer::new(config, &skia).software_encoder_memory_budget(0),
        &RenderOptions {
            logger: FFramesLoggerVariant::Silent,
            tmp_files_directory: Some(&dir),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                segment_frames: Some(1),
                // MPEG-4 rejects a maximum bitrate without a buffer size.
                codec_params: Some(&[("maxrate", "1000")]),
                ..Default::default()
            },
            ..Default::default()
        },
    );
    std::fs::remove_dir_all(dir).unwrap();

    assert!(matches!(
        result,
        Err(FFramesRendererError::RenderChunkError(0, _))
    ));
    assert_eq!(video.0.into_inner(), 1);
}
