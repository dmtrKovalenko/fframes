use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use image::{AnimationDecoder, codecs::gif::GifDecoder};

use crate::{
    AudioMap, AudioTimestamp::Second, Color, Duration, EncoderOptions, FFramesContext,
    FFramesLogger, FFramesLoggerVariant, FFramesRendererError, FFramesRendererResult, Frame,
    RenderOptions, Svgr, Video, cpu::CpuRenderingBackend, render,
};

#[derive(Default)]
struct Marker {
    samples: Mutex<Vec<usize>>,
    total: AtomicUsize,
    submitted: AtomicUsize,
    on_frame: Option<Box<dyn Fn() + Send + Sync>>,
}

impl FFramesLogger for Marker {
    fn init_frames_rendering(&self, count: usize) -> FFramesRendererResult<()> {
        self.total.store(count, Ordering::SeqCst);
        Ok(())
    }

    fn log_frame(&self, _: usize, _: usize) {
        self.submitted.fetch_add(1, Ordering::SeqCst);
    }

    fn success(&self, output: &Path, _: Option<&PathBuf>) {
        assert!(output.is_file());
        assert_eq!(
            self.submitted.load(Ordering::SeqCst),
            self.total.load(Ordering::SeqCst)
        );
    }
}

impl Video for Marker {
    const FPS: usize = 60;
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(720)
    }

    fn audio(&self) -> AudioMap<'_> {
        // Resolving the timeline is enough. A GIF must never try to mix this track.
        AudioMap::from([("unused.wav", Second(0.)..Second(1.))])
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        assert_eq!(frame.fps, ctx.time_base.fps);
        assert_eq!(frame.index, frame.global_index);
        assert_eq!(ctx.duration_in_frames, 720);
        let mut samples = self.samples.lock().unwrap();
        // A slow first frame must not allow the rest of the range to queue up.
        assert_eq!(samples.len(), self.submitted.load(Ordering::SeqCst));
        samples.push(frame.index);
        drop(samples);
        if let Some(callback) = &self.on_frame {
            callback();
        }
        let fill = if frame.index % 4 < 2 { "#f00" } else { "#00f" };
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="64" height="48">
                <rect width="32" height="48" fill={fill} />
                <rect x="32" width="16" height="48" fill="red" fill-opacity="0.5" />
            </svg>
        )
    }
}

fn check(range: Range<usize>, fps: Option<usize>, samples: Vec<usize>, end_cs: usize) {
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("range.GIF");
    let chunks = dir.path().join("unused");
    let marker = Arc::new(Marker::default());
    let options = RenderOptions {
        logger: FFramesLoggerVariant::Custom(marker.clone()),
        override_fps: fps,
        frame_range: Some(range.clone()),
        tmp_files_directory: Some(&chunks),
        scale_resolution: 0.5,
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("libx264"),
            codec_params: Some(&[("preset", "medium")]),
            segment_frames: Some(1),
            ..Default::default()
        },
        ..Default::default()
    };
    render(
        &output,
        marker.as_ref(),
        CpuRenderingBackend {
            concurrency: 8,
            ..Default::default()
        },
        &options,
    )
    .unwrap();
    assert_eq!(options.frame_range, Some(range));
    assert_eq!(options.override_fps, fps);
    assert!(!chunks.exists());
    assert_eq!(*marker.samples.lock().unwrap(), samples);
    assert_eq!(marker.total.load(Ordering::SeqCst), samples.len());

    let bytes = fs::read(output).unwrap();
    assert!(bytes.starts_with(b"GIF89a"));
    assert_eq!(bytes.last(), Some(&0x3b));
    let loop_forever = b"NETSCAPE2.0\x03\x01\x00\x00";
    assert!(bytes.windows(loop_forever.len()).any(|w| w == loop_forever));
    let frames = GifDecoder::new(std::io::Cursor::new(bytes))
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    assert_eq!(frames.len(), samples.len());
    let mut first_picture = [None, None];
    let mut elapsed = std::time::Duration::ZERO;
    let rate = fps.unwrap_or(Marker::FPS).min(30);
    for (i, frame) in frames.iter().enumerate() {
        let image = frame.buffer();
        assert_eq!(image.dimensions(), (32, 24));
        let [r, _, b, a] = image.get_pixel(8, 12).0;
        let red = samples[i] % 4 < 2;
        // The two marker images repeat. No dither error from a previous
        // picture should change the same image later in the stream.
        let first = first_picture[usize::from(red)].get_or_insert(image);
        assert!(*first == image, "colors changed on repeated picture {i}");
        // Changing the left marker must not make the static right half shimmer.
        assert!(
            image
                .rows()
                .zip(frames[0].buffer().rows())
                .all(|(row, original)| row.skip(16).eq(original.skip(16))),
            "static pixels changed on picture {i}"
        );
        let (high, low) = if red { (r, b) } else { (b, r) };
        assert!(
            high > 180 && low < 70,
            "picture {i} has red {r} and blue {b}"
        );
        assert_eq!(a, 255);
        assert_eq!(image.get_pixel(30, 12).0, [0, 0, 0, 255]);
        assert!((70..=180).contains(&image.get_pixel(20, 12)[0]));
        elapsed += std::time::Duration::from(frame.delay());
        let expected = if i + 1 == frames.len() {
            end_cs
        } else {
            ((i + 1) * 100 + rate / 2) / rate
        };
        assert_eq!(elapsed.as_millis(), (expected * 10) as u128, "picture {i}");
    }
}

#[test]
fn gif_caps_sampling_without_moving_the_source_range() {
    check(120..360, None, (120..360).step_by(2).collect(), 400);
    check(600..800, None, (600..720).step_by(2).collect(), 200);
    check(1..601, None, (1..601).step_by(2).collect(), 1000);
    check(
        7..57,
        Some(50),
        (0..30).map(|i| 7 + i * 50 / 30).collect(),
        100,
    );
}

#[test]
fn gif_rounds_the_end_of_the_last_picture_too() {
    check(1..3, Some(30), vec![1, 2], 7);
    check(1..16, Some(15), (1..16).collect(), 100);
    check(0..3, None, vec![0, 2], 5);
    check(0..5, None, vec![0, 2], 8);
    check(0..1, Some(120), vec![0], 2);
}

#[test]
fn gif_validates_the_source_duration_before_rendering_or_opening_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("preview.gif");
    let marker = Marker::default();
    for (range, override_fps, message) in [
        (0..601, None, "10 seconds"),
        (720..721, None, "empty"),
        (1..2, Some(0), "override_fps"),
    ] {
        let options = RenderOptions {
            frame_range: Some(range),
            override_fps,
            ..Default::default()
        };
        let err = render(&path, &marker, CpuRenderingBackend::default(), &options).unwrap_err();
        assert!(err.to_string().contains(message), "{err}");
        assert!(!path.exists());
        assert!(marker.samples.lock().unwrap().is_empty());
    }
}

#[test]
fn gif_never_replaces_an_existing_or_concurrently_created_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.gif");
    let other = path.clone();
    let marker = Marker {
        on_frame: Some(Box::new(move || fs::write(&other, b"original").unwrap())),
        ..Default::default()
    };
    let options = RenderOptions {
        frame_range: Some(0..1),
        ..Default::default()
    };
    for _ in 0..2 {
        let err = render(&path, &marker, CpuRenderingBackend::default(), &options).unwrap_err();
        assert!(err.to_string().contains("already exists"), "{err}");
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
    assert_eq!(marker.samples.lock().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn gif_uses_regular_output_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let reference = dir.path().join("regular");
    let gif = dir.path().join("preview.gif");
    fs::write(&reference, []).unwrap();
    render(
        &gif,
        &Marker::default(),
        CpuRenderingBackend::default(),
        &RenderOptions {
            frame_range: Some(0..1),
            ..Default::default()
        },
    )
    .unwrap();
    // Respect the process umask without changing it for concurrent tests.
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&gif), mode(&reference));
}

#[test]
fn gif_discards_an_incomplete_export() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("panic.gif");
    let marker = Marker {
        on_frame: Some(Box::new(|| panic!("stopped"))),
        ..Default::default()
    };
    let options = RenderOptions {
        frame_range: Some(7..8),
        ..Default::default()
    };
    let err = render(&path, &marker, CpuRenderingBackend::default(), &options).unwrap_err();
    assert!(matches!(err, FFramesRendererError::FramePanicked(p) if p.frame == 7));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn gif_honors_an_abort_during_the_last_frame() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("aborted.gif");
    let signal = Arc::new(crate::AbortSignal::new());
    let abort = signal.clone();
    let marker = Marker {
        on_frame: Some(Box::new(move || abort.abort())),
        ..Default::default()
    };
    let options = RenderOptions {
        frame_range: Some(0..1),
        abort_signal: Some(&signal),
        ..Default::default()
    };
    let err = render(&path, &marker, CpuRenderingBackend::default(), &options).unwrap_err();
    assert!(matches!(err, FFramesRendererError::Aborted));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}
