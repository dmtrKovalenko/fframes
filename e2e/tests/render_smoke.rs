//! Render a short video on the CPU, then reuse it as a source with more workers
//! than encoded segments. The test checks timestamps and colors on every frame
//! without external tools or reference images.

use fframes::media::{FFmpegDecoder, VideoMedia};
use fframes::{
    AudioMap, Color, Duration, DynamicMediaProvider, FFramesContext, FFramesSyncedVideoFrame,
    Frame, RenderOptions, Svgr, SyncVideoFrameInput, Video,
};

const FPS: usize = 10;
const SECONDS: f32 = 2.0;
const SWITCH_AT_SECONDS: f32 = SECONDS / 2.0;

#[derive(Debug)]
struct SmokeVideo {
    source: Option<&'static str>,
}

impl Video for SmokeVideo {
    const FPS: usize = FPS;
    const WIDTH: usize = 320;
    const HEIGHT: usize = 240;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        // The second pass must read the silent movie's duration without preloaded metadata.
        self.source
            .map_or(Duration::Seconds(SECONDS), Duration::FromVideo)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let fill = if let Some(name) = self.source {
            let source = frame
                .get_synced_video_frame(ctx, name, &SyncVideoFrameInput::default())
                .expect("missing source frame");
            assert!((source.timestamp_seconds() - frame.seconds()).abs() < 0.001);
            let image = source.into_image();
            let pixel = &image.image.data[..4];
            Color::rgb(pixel[0], pixel[1], pixel[2])
        } else if frame.seconds() < SWITCH_AT_SECONDS {
            Color::rgb(255, 0, 0)
        } else {
            Color::rgb(0, 0, 255)
        };

        fframes::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={Self::WIDTH} height={Self::HEIGHT}>
                <rect x="0" y="0" width={Self::WIDTH} height={Self::HEIGHT} fill={fill} />
            </svg>
        )
    }
}

fn center_pixel(decoder: &mut FFmpegDecoder, frame: usize) -> [u8; 4] {
    unsafe {
        assert!(
            decoder.decode_up_to(frame as i64).unwrap(),
            "frame {frame} is missing from the rendered video"
        );

        let image = decoder
            .get_raw_frame()
            .convert_last_decoded_frame_into_svg_image(None)
            .unwrap();

        assert_eq!(image.width as usize, SmokeVideo::WIDTH);
        assert_eq!(image.height as usize, SmokeVideo::HEIGHT);

        let offset =
            ((image.height as usize / 2) * image.width as usize + image.width as usize / 2) * 4;
        image.data[offset..offset + 4].try_into().unwrap()
    }
}

fn assert_color_close(actual: [u8; 4], expected: [u8; 3], frame: usize) {
    // lossy yuv420p encoding shifts solid colors by a few units
    let close = actual[..3]
        .iter()
        .zip(expected)
        .all(|(a, e)| a.abs_diff(e) <= 24);

    assert!(
        close,
        "frame {frame}: expected ~{expected:?}, decoded {actual:?}"
    );
}

/// Renders `SmokeVideo` and checks the encoded frame rate and that the color switches
/// at `SWITCH_AT_SECONDS` when counted in that frame rate.
fn render_and_check(name: &str, override_fps: Option<usize>) {
    let expected_fps = override_fps.unwrap_or(FPS);
    let dir = std::env::temp_dir().join(format!("fframes-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let media = DynamicMediaProvider::default().with_video(
        "smoke.mp4",
        VideoMedia {
            path: dir.join("smoke.mp4"),
            metadata: None,
        },
    );

    // The second pass reads the first render. With two segments and six workers,
    // several workers must claim frames in order from the same source decoder.
    for (name, source, concurrency) in [("smoke", None, 2), ("copy", Some("smoke.mp4"), 6)] {
        let output = dir.join(format!("{name}.mp4"));
        fframes::render(
            &output,
            &SmokeVideo { source },
            fframes::cpu::CpuRenderingBackend {
                concurrency,
                ..Default::default()
            },
            &RenderOptions {
                media: source.is_some().then_some(&media),
                override_fps,
                logger: fframes::fframes_logger::FFramesLoggerVariant::Silent,
                tmp_files_directory: Some(&dir.join(name)),
                ..Default::default()
            },
        )
        .unwrap();

        let mut decoder = unsafe { FFmpegDecoder::new(&output, expected_fps, 1) }.unwrap();
        assert_eq!(
            decoder.get_raw_frame().get_stream_fps(),
            expected_fps as f32
        );
        let frames = (SECONDS * expected_fps as f32) as usize;
        let switch_at = (SWITCH_AT_SECONDS * expected_fps as f32) as usize;
        for frame in 0..frames {
            let expected = if frame < switch_at {
                [255, 0, 0]
            } else {
                [0, 0, 255]
            };
            assert_color_close(center_pixel(&mut decoder, frame), expected, frame);
        }
        assert!(
            !unsafe { decoder.decode_up_to(frames as i64) }.unwrap(),
            "the video has more than {frames} frames"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn renders_and_decodes_video() {
    render_and_check("smoke", None);
}

#[test]
fn override_fps_sets_the_rendered_frame_rate() {
    render_and_check("override-fps", Some(FPS / 2));
}

#[test]
fn a_render_cannot_replace_its_source_video() {
    use fframes::{CombinedMediaProvider, MediaProvider};
    use std::{fs, path::Path};

    fn render<'a>(
        output: &Path,
        chunks: &std::path::PathBuf,
        media: Option<&'a dyn MediaProvider<'a>>,
    ) -> fframes::FFramesRendererResult<()> {
        fframes::render(
            output,
            &SmokeVideo {
                source: media.map(|_| "input"),
            },
            fframes::cpu::CpuRenderingBackend {
                concurrency: 1,
                ..Default::default()
            },
            &RenderOptions {
                media,
                logger: fframes::fframes_logger::FFramesLoggerVariant::Silent,
                tmp_files_directory: Some(chunks),
                video_encoder_options: fframes::EncoderOptions {
                    segment_frames: Some(FPS),
                    ..Default::default()
                },
                ..Default::default()
            },
        )
    }

    let dir = std::env::temp_dir().join(format!("fframes-protect-source-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let source = dir.join("source.mp4");
    let chunks = dir.join("chunks");
    render(&source, &chunks, None).unwrap();
    let original = fs::read(&source).unwrap();
    let clips = DynamicMediaProvider::default().with_video(
        "input",
        VideoMedia {
            path: source.clone(),
            metadata: None,
        },
    );
    let providers: [&dyn MediaProvider; 2] = [&(), &clips];
    let combined = CombinedMediaProvider::from(providers);
    let nested = CombinedMediaProvider::from(&combined);

    let blocked = dir.join("blocked");
    let check = |output: &Path| {
        let message = render(output, &blocked, Some(&nested))
            .unwrap_err()
            .to_string();
        assert!(message.contains("source video"), "{message}");
        assert!(message.contains("input"), "{message}");
        assert!(message.contains(&output.display().to_string()), "{message}");
        assert!(!blocked.exists());
        assert!(fs::read(&source).unwrap() == original);
    };
    check(&source);
    check(&dir.join(".").join("source.mp4"));
    let hard_link = dir.join("hard-link.mp4");
    fs::hard_link(&source, &hard_link).unwrap();
    check(&hard_link);
    #[cfg(unix)]
    {
        let symlink = dir.join("symbolic-link.mp4");
        std::os::unix::fs::symlink(&source, &symlink).unwrap();
        check(&symlink);
        let url = format!("file:{}", source.display());
        check(Path::new(&url));
        let check_source = |path| {
            let alias = DynamicMediaProvider::default().with_video(
                "input",
                VideoMedia {
                    path,
                    metadata: None,
                },
            );
            let message = render(&source, &blocked, Some(&alias))
                .unwrap_err()
                .to_string();
            assert!(message.contains("source video"), "{message}");
            assert!(!blocked.exists());
            assert!(fs::read(&source).unwrap() == original);
        };
        check_source(url.into());
        #[cfg(target_os = "linux")]
        {
            use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
            // A native name and the UTF-8 spelling passed to FFmpeg may
            // identify different files. Protect both paths in both directions.
            let raw = dir.join(OsStr::from_bytes(b"alias-\xff.mp4"));
            let lossy = dir.join(OsStr::from_bytes(b"other-\xff.mp4"));
            fs::hard_link(&source, &raw).unwrap();
            fs::hard_link(&source, lossy.to_string_lossy().as_ref()).unwrap();
            check(&raw);
            check(&lossy);
            check_source(raw);
            check_source(lossy);
        }
    }

    #[cfg(unix)]
    {
        let scratch = dir.join("scratch");
        let output = dir.join("dangling.mp4");
        std::os::unix::fs::symlink("scratch/../source.mp4", &output).unwrap();
        assert!(!output.exists());
        let message = render(&output, &scratch, Some(&nested))
            .unwrap_err()
            .to_string();
        assert!(message.contains("source video"), "{message}");
        assert!(fs::read_dir(&scratch).unwrap().next().is_none());
        assert!(fs::read(&source).unwrap() == original);
    }

    // Check every planned chunk before opening even the first one. A retained
    // segment might itself have become an input to a subsequent render.
    let retained = dir.join("retained");
    fs::create_dir(&retained).unwrap();
    let first = retained.join("0000000000.mp4");
    let second = retained.join("0000000010.mp4");
    let target = dir.join("result.mp4");
    fs::write(&target, b"previous export").unwrap();
    fs::write(&first, b"previous segment").unwrap();
    fs::hard_link(&source, &second).unwrap();
    let message = render(&target, &retained, Some(&nested))
        .unwrap_err()
        .to_string();
    assert!(message.contains("source video"), "{message}");
    assert!(message.contains("input"), "{message}");
    assert!(message.contains("0000000010.mp4"), "{message}");
    assert_eq!(fs::read(&target).unwrap(), b"previous export");
    assert_eq!(fs::read(&first).unwrap(), b"previous segment");
    assert!(fs::read(&source).unwrap() == original);

    // Re-rendering to a different, existing file with the same name is safe.
    let separate = dir.join("exports");
    fs::create_dir(&separate).unwrap();
    let output = separate.join("source.mp4");
    fs::write(&output, b"previous export").unwrap();
    // Only scheduled segment names count, even when the directory is reused.
    fs::hard_link(&source, chunks.join("0000000001.mp4")).unwrap();
    render(&output, &chunks, Some(&nested)).unwrap();
    assert!(fs::metadata(&output).unwrap().len() > 100);
    assert!(fs::read(&source).unwrap() == original);
    fs::remove_dir_all(dir).unwrap();
}
