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

mod source_protection {
    use std::{
        fs,
        path::{Path, PathBuf},
    };

    use super::*;
    use fframes::{CombinedMediaProvider, MediaProvider};

    fn registered(path: &Path) -> DynamicMediaProvider<'static> {
        DynamicMediaProvider::default().with_video(
            "input",
            VideoMedia {
                path: path.to_owned(),
                metadata: None,
            },
        )
    }

    fn render(
        output: &Path,
        chunks: &PathBuf,
        source: Option<&Path>,
    ) -> fframes::FFramesRendererResult<()> {
        let clips = source.map_or_default(registered);
        let providers: [&dyn MediaProvider; 2] = [&(), &clips];
        let combined = CombinedMediaProvider::from(providers);
        let nested = CombinedMediaProvider::from(&combined);
        fframes::render(
            output,
            &SmokeVideo {
                source: source.map(|_| "input"),
            },
            fframes::cpu::CpuRenderingBackend {
                concurrency: 1,
                ..Default::default()
            },
            &RenderOptions {
                media: Some(&nested),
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

    struct Input {
        dir: PathBuf,
        path: PathBuf,
        original: Vec<u8>,
    }

    impl Input {
        fn new(case: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("fframes-protect-{case}-{}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            let path = dir.join("source.mp4");
            render(&path, &dir.join("chunks"), None).unwrap();
            let original = fs::read(&path).unwrap();
            Self {
                dir,
                path,
                original,
            }
        }

        fn assert_preserved(&self) {
            assert!(
                fs::read(&self.path).unwrap() == self.original,
                "source bytes changed"
            );
        }

        fn check_alias(&self, output: &Path, registered: &Path) {
            let blocked = self.dir.join("blocked");
            let message = render(output, &blocked, Some(registered))
                .unwrap_err()
                .to_string();
            assert!(message.contains("source video 'input'"), "{message}");
            for path in [output, registered] {
                // Invalid names in these tests contain a literal 0xff byte.
                let name = path.to_str().unwrap_or(r"\xff");
                assert!(message.contains(name), "{message}");
            }
            assert!(!blocked.exists());
            self.assert_preserved();
        }
    }

    impl Drop for Input {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_render_cannot_replace_its_source_video() {
        let input = Input::new("aliases");
        input.check_alias(&input.path, &input.path);
        input.check_alias(&input.dir.join(".").join("source.mp4"), &input.path);
        let hard_link = input.dir.join("hard-link.mp4");
        fs::hard_link(&input.path, &hard_link).unwrap();
        input.check_alias(&hard_link, &input.path);
        let mut url = std::ffi::OsString::from("file:");
        url.push(&input.path);
        input.check_alias(Path::new(&url), &input.path);
        input.check_alias(&input.path, Path::new(&url));
        #[cfg(unix)]
        {
            let symlink = input.dir.join("symbolic-link.mp4");
            std::os::unix::fs::symlink("source.mp4", &symlink).unwrap();
            input.check_alias(&symlink, &input.path);
        }
    }

    #[test]
    fn default_options_protect_unused_registrations() {
        let input = Input::new("unused");
        let message = fframes::render(
            &input.path,
            &SmokeVideo { source: None },
            fframes::cpu::CpuRenderingBackend::default(),
            &RenderOptions {
                media: Some(&registered(&input.path)),
                ..Default::default()
            },
        )
        .unwrap_err()
        .to_string();
        assert!(message.contains("source video 'input'"), "{message}");
        input.assert_preserved();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn file_urls_preserve_non_utf8_output_names() {
        use std::{
            ffi::{OsStr, OsString},
            os::unix::ffi::OsStrExt,
        };
        let input = Input::new("native");
        let raw = input.dir.join(OsStr::from_bytes(b"alias-\xff.mp4"));
        fs::hard_link(&input.path, &raw).unwrap();
        let mut url = OsString::from("file:");
        url.push(&raw);
        input.check_alias(&raw, &input.path);
        input.check_alias(Path::new(&url), &input.path);
        input.check_alias(&input.path, &raw);

        // The decoder still uses a replacement character. Protect that
        // spelling as an input, but allow the distinct native output.
        let other = input.dir.join(OsStr::from_bytes(b"other-\xff.mp4"));
        fs::hard_link(&input.path, other.to_string_lossy().as_ref()).unwrap();
        input.check_alias(&input.path, &other);
        render(&other, &input.dir.join("chunks"), Some(&input.path)).unwrap();
        assert!(fs::metadata(&other).unwrap().len() > 0);
        input.assert_preserved();
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_loop_is_an_error_and_a_dangling_link_is_rechecked() {
        use std::os::unix::fs::symlink;
        let input = Input::new("links");
        let scratch = input.dir.join("scratch");
        let cycle = input.dir.join("cycle.mp4");
        symlink("cycle.mp4", &cycle).unwrap();
        let message = render(&cycle, &scratch, Some(&input.path))
            .unwrap_err()
            .to_string();
        assert!(
            message.contains("Cannot check") && message.contains("cycle.mp4"),
            "{message}"
        );
        assert!(!scratch.exists());
        input.assert_preserved();

        let output = input.dir.join("dangling.mp4");
        symlink("scratch/../source.mp4", &output).unwrap();
        assert!(!output.exists());
        let message = render(&output, &scratch, Some(&input.path))
            .unwrap_err()
            .to_string();
        assert!(message.contains("source video 'input'"), "{message}");
        assert!(fs::read_dir(&scratch).unwrap().next().is_none());
        input.assert_preserved();
    }

    #[test]
    fn a_later_segment_collision_leaves_the_first_segment_and_export_intact() {
        let input = Input::new("segments");
        let retained = input.dir.join("retained");
        fs::create_dir(&retained).unwrap();
        let first = retained.join("0000000000.mp4");
        let second = retained.join("0000000010.mp4");
        let target = input.dir.join("result.mp4");
        fs::write(&target, b"previous export").unwrap();
        fs::write(&first, b"previous segment").unwrap();
        fs::hard_link(&input.path, &second).unwrap();
        let message = render(&target, &retained, Some(&input.path))
            .unwrap_err()
            .to_string();
        assert!(message.contains("source video 'input'"), "{message}");
        assert!(message.contains("0000000010.mp4"), "{message}");
        assert_eq!(fs::read(&target).unwrap(), b"previous export");
        assert_eq!(fs::read(&first).unwrap(), b"previous segment");
        input.assert_preserved();
    }

    #[test]
    fn separate_exports_and_unscheduled_segment_names_are_safe() {
        let input = Input::new("safe");
        let separate = input.dir.join("exports");
        fs::create_dir(&separate).unwrap();
        let output = separate.join("source.mp4");
        fs::write(&output, b"previous export").unwrap();
        let chunks = input.dir.join("chunks");
        fs::hard_link(&input.path, chunks.join("0000000001.mp4")).unwrap();
        render(&output, &chunks, Some(&input.path)).unwrap();
        let mut decoder = unsafe { FFmpegDecoder::new(&output, FPS, 1) }.unwrap();
        assert_color_close(center_pixel(&mut decoder, 0), [255, 0, 0], 0);
        assert_color_close(center_pixel(&mut decoder, FPS), [0, 0, 255], FPS);
        assert!(!unsafe { decoder.decode_up_to(FPS as i64 * 2) }.unwrap());
        input.assert_preserved();
    }
}
