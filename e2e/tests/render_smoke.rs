//! Render a short video on the CPU, then reuse it as a source with more workers
//! than encoded segments. The test checks timestamps and colors on every frame
//! without external tools or reference images.

use fframes::media::{FFmpegDecoder, VideoMedia};
use fframes::{
    AudioMap, Clip, Color, Duration, DynamicMediaProvider, FFramesContext, FFramesSyncedVideoFrame,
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

struct Reversed(Clip<'static>);

impl Video for Reversed {
    const FPS: usize = 30;
    const WIDTH: usize = SmokeVideo::WIDTH;
    const HEIGHT: usize = SmokeVideo::HEIGHT;

    fn duration(&self) -> Duration<'_> {
        self.0.duration()
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let picture = self.0.frame(&frame, ctx).unwrap();
        let expected = ctx.duration_in_frames - 1 - frame.index;
        assert_eq!(frame.second_to_frame(picture.timestamp_seconds()), expected);
        let image = picture.into_image();
        fframes::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={Self::WIDTH} height={Self::HEIGHT}>
                <image href={image.href()} width={Self::WIDTH} height={Self::HEIGHT} />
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

const RED: [u8; 3] = [255, 0, 0];
const BLUE: [u8; 3] = [0, 0, 255];

/// Render red then blue, play the file back through the supplied video and check both exports.
fn check_playback(
    name: &str,
    override_fps: Option<usize>,
    playback: &(impl Video + Send),
    expected: [[u8; 3]; 2],
) {
    let expected_fps = override_fps.unwrap_or(FPS);
    let dir = std::env::temp_dir().join(format!("fframes-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = dir.join("smoke.mp4");
    let output = dir.join("copy.mp4");
    let segments = dir.join("smoke");
    let options = RenderOptions {
        override_fps,
        logger: fframes::fframes_logger::FFramesLoggerVariant::Silent,
        tmp_files_directory: Some(&segments),
        ..Default::default()
    };
    let cpu = |concurrency| fframes::cpu::CpuRenderingBackend {
        concurrency,
        ..Default::default()
    };
    fframes::render(&source, &SmokeVideo { source: None }, cpu(2), &options).unwrap();

    // With two segments and six workers, several workers must claim frames in order.
    let media = DynamicMediaProvider::default().with_video(
        "smoke.mp4",
        VideoMedia {
            path: source.clone(),
            metadata: None,
        },
    );
    fframes::render(
        &output,
        playback,
        cpu(6),
        &RenderOptions {
            media: Some(&media),
            tmp_files_directory: Some(&dir.join("copy")),
            ..options
        },
    )
    .unwrap();

    for (output, [first, second]) in [(source, [RED, BLUE]), (output, expected)] {
        let mut decoder = unsafe { FFmpegDecoder::new(&output, expected_fps, 1) }.unwrap();
        assert_eq!(
            decoder.get_raw_frame().get_stream_fps(),
            expected_fps as f32
        );
        let frames = (SECONDS * expected_fps as f32) as usize;
        let switch_at = (SWITCH_AT_SECONDS * expected_fps as f32) as usize;
        for frame in 0..frames {
            let expected = if frame < switch_at { first } else { second };
            assert_color_close(center_pixel(&mut decoder, frame), expected, frame);
        }
        assert!(
            !unsafe { decoder.decode_up_to(frames as i64) }.unwrap(),
            "the video has more than {frames} frames"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

fn render_and_check(name: &str, override_fps: Option<usize>) {
    let copy = SmokeVideo {
        source: Some("smoke.mp4"),
    };
    check_playback(name, override_fps, &copy, [RED, BLUE]);
}

#[test]
fn reversed_clip_plays_every_frame_backwards() {
    let clip = Clip::new("smoke.mp4", 0.0..f64::from(SECONDS)).reverse();
    check_playback("reverse", Some(Reversed::FPS), &Reversed(clip), [BLUE, RED]);
}

#[test]
fn matroska_segments_keep_the_color_change_at_one_second() {
    let path = std::env::temp_dir().join(format!("fframes-clock-{}.mkv", std::process::id()));
    fframes::render(
        &path,
        &SmokeVideo { source: None },
        fframes::cpu::CpuRenderingBackend::default(),
        &RenderOptions {
            override_fps: Some(60),
            video_encoder_options: fframes::EncoderOptions {
                preferred_encoder: Some("ffv1"),
                // Seven frames at 60 fps do not span a whole number of milliseconds.
                segment_frames: Some(7),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();

    let mut decoder = unsafe { FFmpegDecoder::new(&path, 60, 1) }.unwrap();
    assert_color_close(center_pixel(&mut decoder, 59), [255, 0, 0], 59);
    assert_color_close(center_pixel(&mut decoder, 60), [0, 0, 255], 60);
    assert_eq!(unsafe { decoder.get_raw_frame().timestamp_seconds() }, 1.0);
    drop(decoder);
    std::fs::remove_file(path).unwrap();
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
fn a_render_cannot_overwrite_its_source_video() {
    let dir = std::env::temp_dir().join(format!("fframes-source-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("source.mp4");
    fframes::render(
        &path,
        &SmokeVideo { source: None },
        fframes::cpu::CpuRenderingBackend::default(),
        &RenderOptions::default(),
    )
    .unwrap();
    let original = std::fs::read(&path).unwrap();
    let media = DynamicMediaProvider::default().with_video(
        "input",
        VideoMedia {
            path: path.clone(),
            metadata: None,
        },
    );
    let error = fframes::render(
        &path,
        &SmokeVideo {
            source: Some("input"),
        },
        fframes::cpu::CpuRenderingBackend::default(),
        &RenderOptions {
            media: Some(&fframes::CombinedMediaProvider::from(&media)),
            ..Default::default()
        },
    )
    .unwrap_err();

    assert!(
        error.to_string().contains("source video 'input'"),
        "{error}"
    );
    assert!(std::fs::read(&path).unwrap() == original);
    std::fs::remove_dir_all(dir).unwrap();
}
