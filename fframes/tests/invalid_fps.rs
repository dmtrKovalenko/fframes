//! Invalid frame rates should be reported before a timeline or output is built.
#![cfg(not(target_arch = "wasm32"))]

use fframes::{
    AudioMap, AudioTimelineSamples, Duration, FFramesContext, Frame, Previewer, RenderOptions,
    Scenes, ScenesWithAudio, Svgr, TimeBase, Video, resolve_timeline,
};

struct Silent<const RATE: usize>;

impl<const RATE: usize> Video for Silent<RATE> {
    const FPS: usize = RATE;
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(3)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        panic!("an invalid rate must be rejected before rendering")
    }
}

fn check_rejected(video: &(impl Video + Send), override_fps: Option<usize>, source: &str) {
    let options = RenderOptions {
        override_fps,
        ..Default::default()
    };
    let error = Previewer::new(video, &options).err().expect("invalid rate");
    assert!(error.to_string().contains(source), "{error}");

    #[cfg(feature = "cpu_renderer")]
    {
        use fframes::cpu::CpuRenderingBackend;
        let path = std::env::temp_dir().join(format!("bad-rate-{}.mp4", uuid::Uuid::new_v4()));
        let error =
            fframes::render_frame(0, video, CpuRenderingBackend::default(), &options).unwrap_err();
        assert!(error.to_string().contains(source), "{error}");
        let error =
            fframes::render(&path, video, CpuRenderingBackend::default(), &options).unwrap_err();
        assert!(error.to_string().contains(source), "{error}");
        assert!(!path.exists());
    }
}

#[test]
fn validate_the_rate_after_applying_the_override() {
    check_rejected(&Silent::<0>, None, "Video::FPS");
    check_rejected(&Silent::<30>, Some(0), "override_fps");
    let options = RenderOptions {
        override_fps: Some(24),
        ..Default::default()
    };
    let preview = Previewer::new(&Silent::<0>, &options).unwrap();
    assert_eq!(preview.timeline().fps, 24);
}

#[test]
fn reject_frame_rates_that_would_narrow_in_the_encoder() {
    const TOO_LARGE: usize = i32::MAX as usize + 1;

    let options = RenderOptions::default();
    let preview = Previewer::new(&Silent::<{ i32::MAX as usize }>, &options).unwrap();
    assert_eq!(preview.timeline().fps, i32::MAX as usize);

    check_rejected(&Silent::<TOO_LARGE>, None, "Video::FPS");
    check_rejected(&Silent::<30>, Some(TOO_LARGE), "override_fps");
    #[cfg(target_pointer_width = "64")]
    check_rejected(&Silent::<30>, Some((1 << 32) + 30), "override_fps");
}

#[test]
fn resolving_a_silent_timeline_rejects_zero_fps() {
    let result = resolve_timeline::<AudioTimelineSamples, _>(
        &Duration::Frames(3),
        &ScenesWithAudio::new(&Scenes::empty()),
        &TimeBase {
            fps: 0,
            sample_rate: 48_000,
        },
        &AudioMap::none(),
        |_| Ok(0.),
    );
    let error = result.err().expect("zero fps");
    assert!(error.to_string().contains("TimeBase.fps"), "{error}");
}
