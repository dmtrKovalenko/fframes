//! Renders a short video with a tone, then checks that `verify_file` accepts the file and
//! rejects damaged copies of it.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::ffmpeg_sys_fframes::*;
use crate::media::PreloadedAudioData;
use crate::renderer::concatenator::AvPacketAutoFree;
use crate::{
    AudioData, AudioMap, AudioTimestamp, Color, Duration, FFramesContext, Frame, MediaProvider,
    RenderOptions, Svgr, VerifyExpectation, VerifyFailure, Video, cpu::CpuRenderingBackend,
    fframes_logger::FFramesLoggerVariant, verify_file,
};

const FPS: usize = 30;
const FRAMES: usize = 60;
const EXPECTED: VerifyExpectation = VerifyExpectation {
    frames: FRAMES,
    fps: FPS,
    audio: true,
};

#[derive(Debug)]
struct Tone(AudioData<'static>);

impl Tone {
    fn new() -> Self {
        let samples = (0..44100 * 3)
            .map(|sample| (sample as f32 * 440. * std::f32::consts::TAU / 44100.).sin() * 0.5)
            .collect();
        Self(AudioData::Preloaded(PreloadedAudioData {
            samples: Cow::Owned(samples),
            sample_rate: 44100,
            right: None,
        }))
    }
}

impl<'a> MediaProvider<'a> for Tone {
    fn resolve_audio(&'a self, name: &str) -> Option<&'a AudioData<'a>> {
        (name == "tone.wav").then_some(&self.0)
    }
    fn resolve_image(&'a self, _: &str) -> Option<&'a crate::media::ImageData<'a>> {
        None
    }
    fn resolve_subtitles(&'a self, _: &str) -> Option<&'a crate::media::Subtitles> {
        None
    }
    fn resolve_video(&'a self, _: &str) -> Option<&'a crate::media::VideoMedia> {
        None
    }
    fn populate_font_source(&'a self, _: &mut dyn crate::FontSource) {}
    fn populate_image_source(
        &'a self,
        _: &mut HashMap<String, std::sync::Arc<crate::usvgr::PreloadedImageData>>,
    ) {
    }
}

#[derive(Debug)]
struct MovingBar;

impl Video for MovingBar {
    const FPS: usize = FPS;
    const WIDTH: usize = 128;
    const HEIGHT: usize = 96;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(FRAMES)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([("tone.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)])
    }

    fn render_frame<'a>(&'a self, frame: Frame, _ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="128" height="96">
                <rect x={frame.index * 2} y="0" width="8" height="96" fill="#fff" />
            </svg>
        )
    }
}

/// Renders the video in two segments into a new directory.
fn render(extension: &str) -> (PathBuf, PathBuf) {
    let directory = std::env::temp_dir().join(format!("fframes-verify-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let output = directory.join(format!("out.{extension}"));
    let media = Tone::new();

    crate::render(
        &output,
        &MovingBar,
        CpuRenderingBackend {
            concurrency: 2,
            ..Default::default()
        },
        &RenderOptions {
            logger: FFramesLoggerVariant::Silent,
            tmp_files_directory: Some(&directory.join("chunks")),
            media: Some(&media),
            ..Default::default()
        },
    )
    .unwrap();

    (directory, output)
}

fn stream<'a>(report: &'a crate::VerifyReport, kind: &str) -> &'a crate::VerifiedStream {
    report
        .streams
        .iter()
        .find(|stream| stream.kind == kind)
        .unwrap_or_else(|| panic!("no {kind} stream in {report:?}"))
}

fn assert_verifies(extension: &str) {
    let (directory, output) = render(extension);
    let report = verify_file(&output, &EXPECTED).unwrap_or_else(|error| panic!("{error}"));

    let video = stream(&report, "video");
    assert!(video.checked);
    assert_eq!(video.frames, FRAMES as u64);
    assert_eq!((video.width, video.height), (Some(128), Some(96)));
    assert!(video.start_seconds.abs() < 1e-6);
    assert!((video.end_seconds - 2.).abs() < 0.002, "{video:?}");

    let audio = stream(&report, "audio");
    assert!(audio.checked);
    let seconds = audio.samples.unwrap() as f64 / f64::from(audio.sample_rate.unwrap());
    assert!((1.99..2.1).contains(&seconds), "{audio:?}");
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert_eq!(report.file_size, std::fs::metadata(&output).unwrap().len());

    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn rendered_mp4_verifies() {
    assert_verifies("mp4");
}

#[cfg(all(feature = "vpx", feature = "opus"))]
#[test]
fn rendered_webm_verifies() {
    assert_verifies("webm");
}

#[test]
fn another_frame_count_fails_with_the_report() {
    let (directory, output) = render("mp4");
    for frames in [FRAMES - 1, FRAMES + 1] {
        let error = verify_file(&output, &VerifyExpectation { frames, ..EXPECTED }).unwrap_err();
        assert!(
            matches!(
                &*error.failure,
                VerifyFailure::FrameCount { expected, decoded, .. }
                    if *expected == frames as u64 && *decoded == FRAMES as u64
            ),
            "{error}"
        );
        assert_eq!(
            stream(&error.report.unwrap(), "video").frames,
            FRAMES as u64
        );
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn audio_shorter_than_the_timeline_fails() {
    let (directory, output) = render("mp4");
    // The same file for a timeline at half the frame rate: the frame count is right and
    // the video and the audio end at half of the duration.
    let error = verify_file(
        &output,
        &VerifyExpectation {
            fps: FPS / 2,
            ..EXPECTED
        },
    )
    .unwrap_err();
    assert!(
        matches!(&*error.failure, VerifyFailure::Duration { edge, .. } if edge == "end"),
        "{error}"
    );
    std::fs::remove_dir_all(directory).unwrap();
}

fn assert_truncated_copy_fails(extension: &str) {
    let (directory, output) = render(extension);
    let bytes = std::fs::read(&output).unwrap();
    for part in [0.9, 0.6, 0.3] {
        let truncated = directory.join(format!("truncated.{extension}"));
        std::fs::write(&truncated, &bytes[..(bytes.len() as f64 * part) as usize]).unwrap();
        let error = verify_file(&truncated, &EXPECTED).expect_err("a truncated file passed");
        println!("{extension} cut to {part}: {error}");
    }
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn truncated_mp4_fails() {
    assert_truncated_copy_fails("mp4");
}

#[cfg(all(feature = "vpx", feature = "opus"))]
#[test]
fn truncated_webm_fails() {
    assert_truncated_copy_fails("webm");
}

/// Stream index, position in the file, size and time of every audio packet.
fn audio_packets(path: &Path) -> Vec<(usize, u64, usize, f64)> {
    unsafe {
        let name = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
        let mut input = std::ptr::null_mut();
        assert_eq!(
            avformat_open_input(
                &raw mut input,
                name.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut()
            ),
            0
        );
        let streams = std::slice::from_raw_parts((*input).streams, (*input).nb_streams as usize);
        let mut packet = AvPacketAutoFree::new();
        let mut packets = Vec::new();
        while av_read_frame(input, packet.get()) >= 0 {
            let raw = packet.get_mut();
            let stream = &*streams[raw.stream_index as usize];
            if (*stream.codecpar).codec_type == AVMediaType::AVMEDIA_TYPE_AUDIO && raw.pos >= 0 {
                packets.push((
                    raw.stream_index as usize,
                    raw.pos as u64,
                    raw.size as usize,
                    raw.pts as f64 * f64::from(stream.time_base.num)
                        / f64::from(stream.time_base.den),
                ));
            }
            av_packet_unref(packet.get());
        }
        avformat_close_input(&raw mut input);
        packets
    }
}

#[test]
fn damaged_audio_names_the_stream_and_the_time() {
    let (directory, output) = render("mp4");
    let packets = audio_packets(&output);
    let (stream, position, size, seconds) = packets[packets.len() / 2];

    let mut bytes = std::fs::read(&output).unwrap();
    bytes[position as usize..position as usize + size].fill(0xff);
    let damaged = directory.join("damaged.mp4");
    std::fs::write(&damaged, bytes).unwrap();

    let error = verify_file(&damaged, &EXPECTED).unwrap_err();
    match &*error.failure {
        VerifyFailure::Decode {
            stream: failed,
            codec,
            seconds: at,
            ..
        } => {
            assert_eq!(*failed, stream);
            assert_eq!(codec, "aac");
            assert!((at - seconds).abs() < 0.05, "{error}, damaged at {seconds}");
        }
        failure => panic!("expected a decode failure, got {failure}"),
    }
    assert!(
        error
            .to_string()
            .contains(&format!("stream {stream} (aac)"))
    );
    std::fs::remove_dir_all(directory).unwrap();
}
