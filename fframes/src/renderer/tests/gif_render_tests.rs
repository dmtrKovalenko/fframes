use std::fs;

use image::{AnimationDecoder, codecs::gif::GifDecoder};

use crate::{
    AudioMap, AudioTimestamp::Second, Duration, EncoderOptions, FFramesContext,
    FFramesLoggerVariant, FFramesRendererError, Frame, GIF_MAX_FPS, GIF_MAX_SECONDS, RenderOptions,
    Svgr, Video, cpu::CpuRenderingBackend, render,
};

#[derive(Debug)]
struct Alternating<const FPS: usize>(usize);

impl<const FPS: usize> Video for Alternating<FPS> {
    const FPS: usize = FPS;
    const WIDTH: usize = 32;
    const HEIGHT: usize = 24;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(self.0)
    }

    fn audio(&self) -> AudioMap<'_> {
        // The GIF writer must never try to mix or encode this track.
        AudioMap::from([("unused.wav", Second(0.)..Second(1.))])
    }

    fn render_frame<'a>(&'a self, frame: Frame, _ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let fill = if frame.index.is_multiple_of(2) {
            "#f00"
        } else {
            "#00f"
        };
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="32" height="24">
                <rect width="32" height="24" fill={fill} />
            </svg>
        )
    }
}

#[test]
fn gif_renders_the_selected_range_as_one_looping_animation() {
    check_animation::<GIF_MAX_FPS>(GIF_MAX_SECONDS * GIF_MAX_FPS, None);
    check_animation::<GIF_MAX_FPS>(2, None);
    check_animation::<60>(15, Some(15));
}

fn check_animation<const FPS: usize>(frames: usize, override_fps: Option<usize>) {
    let directory = std::env::temp_dir().join(format!("fframes-gif-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&directory).unwrap();
    let output = directory.join("range.GIF");
    let chunks = directory.join("chunks");
    render(
        &output,
        &Alternating::<FPS>(frames + 1),
        CpuRenderingBackend {
            concurrency: 4,
            ..Default::default()
        },
        &RenderOptions {
            logger: FFramesLoggerVariant::Silent,
            override_fps,
            frame_range: Some(1..frames + 10),
            tmp_files_directory: Some(&chunks),
            scale_resolution: 0.5,
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("preset", "medium")]),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!chunks.exists());
    let bytes = fs::read(&output).unwrap();
    fs::remove_dir_all(directory).unwrap();
    assert!(bytes.starts_with(b"GIF89a"));
    let loop_forever = b"NETSCAPE2.0\x03\x01\x00\x00";
    assert!(bytes.windows(loop_forever.len()).any(|w| w == loop_forever));

    let decoded = GifDecoder::new(std::io::Cursor::new(bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(decoded.len(), frames);
    let mut elapsed = std::time::Duration::ZERO;
    for (i, frame) in decoded.iter().enumerate() {
        let buffer = frame.buffer();
        assert_eq!(buffer.dimensions(), (16, 12));
        let [r, _, b, _] = buffer.get_pixel(8, 6).0;
        assert_eq!(b > r, i.is_multiple_of(2), "frame {i}");
        elapsed += std::time::Duration::from(frame.delay());
        let elapsed_ms = elapsed.as_secs_f64() * 1000.;
        let expected_ms = ((i + 1) * 1000) as f64 / override_fps.unwrap_or(FPS) as f64;
        assert!(
            (elapsed_ms - expected_ms).abs() <= 5.,
            "frame {i}: {elapsed_ms}ms"
        );
    }
}

#[test]
fn gif_limits_are_checked_before_opening_the_output() {
    let path = std::env::temp_dir().join(format!("fframes-{}.gif", uuid::Uuid::new_v4()));
    let options = RenderOptions::default();
    let cpu = CpuRenderingBackend::default();
    let frames = GIF_MAX_SECONDS * 12 + 1;
    assert!(matches!(
        render(&path, &Alternating::<12>(frames), cpu, &options),
        Err(FFramesRendererError::GifDurationExceeded { frames: actual, fps: 12 }) if actual == frames
    ));
    assert!(matches!(
        render(&path, &Alternating::<{GIF_MAX_FPS + 1}>(1), cpu, &options),
        Err(FFramesRendererError::InvalidGifFps { fps }) if fps == GIF_MAX_FPS + 1
    ));
    assert!(matches!(
        render(&path, &Alternating::<0>(1), cpu, &options),
        Err(FFramesRendererError::InvalidGifFps { fps: 0 })
    ));
    for fps in [0, 60] {
        let overridden = RenderOptions {
            override_fps: Some(fps),
            ..options.clone()
        };
        assert!(matches!(
            render(&path, &Alternating::<15>(1), cpu, &overridden),
            Err(FFramesRendererError::InvalidGifFps { fps: actual }) if actual == fps
        ));
    }
    assert!(!path.exists());
}

#[cfg(target_os = "linux")]
#[test]
fn gif_reports_a_failed_final_write() {
    // One small frame fits in the output buffer until the trailer is written.
    let path = std::env::temp_dir().join(format!("fframes-{}.gif", uuid::Uuid::new_v4()));
    std::os::unix::fs::symlink("/dev/full", &path).unwrap();
    let result = render(
        &path,
        &Alternating::<15>(1),
        CpuRenderingBackend {
            concurrency: 1,
            ..Default::default()
        },
        &RenderOptions::default(),
    );
    fs::remove_file(path).unwrap();
    assert!(matches!(
        result,
        Err(FFramesRendererError::RenderChunkError(
            _,
            crate::RenderEncodingError::FFmpegError(..)
        ))
    ));
}
