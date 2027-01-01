use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex},
    time,
};

use fframes::{
    AbortSignal, AudioData, AudioMap,
    AudioTimestamp::Second,
    Duration, DynamicMediaProvider, EncoderOptions, FFramesContext, FFramesLogger,
    FFramesLoggerVariant::{self, Custom, Silent},
    FFramesRendererError::{Aborted, ConcatChunkError, FramePanicked},
    FFramesRendererResult, Frame,
    RenderEncodingError::{CStringError, CantOpenFile},
    RenderOptions, Svgr, Video,
    media::PreloadedAudioData,
};
use fframes_skia_renderer::{SkiaCpuCtx, SkiaFFramesRenderer, SkiaPipelineConfig};

enum Clip {
    Pulses,
    NoAudio,
    EmptyMap,
    BrokenFrame,
}

impl Video for Clip {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const FPS: usize = 24;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(24)
    }

    fn audio(&self) -> AudioMap<'_> {
        match self {
            Self::NoAudio => AudioMap::none(),
            Self::EmptyMap => AudioMap(Some(Vec::new())),
            _ => AudioMap::from([("pulses.wav", Second(0.)..Second(1.))]),
        }
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        assert!(
            !matches!(self, Self::BrokenFrame) || frame.index != 3,
            "bad frame"
        );
        fframes::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"></svg>)
    }
}

fn export(
    output: &Path,
    clip: Clip,
    workers: usize,
    logger: FFramesLoggerVariant,
    abort_signal: Option<&AbortSignal>,
    audio_encoder: &str,
) -> FFramesRendererResult<()> {
    let mut samples = vec![0.; 48_000];
    samples[12_000..12_048].fill(0.6);
    samples[28_000..28_048].fill(-0.6);
    let media = DynamicMediaProvider::default().with_audio(
        "pulses.wav",
        AudioData::Preloaded(PreloadedAudioData {
            samples: samples.into(),
            right: None,
            sample_rate: 48_000,
        }),
    );
    let skia = SkiaCpuCtx::new(Clip::WIDTH, Clip::HEIGHT);
    let pipeline = SkiaPipelineConfig {
        encoder_threads: workers,
        buffer_queue_size: 1,
        ..Default::default()
    };
    fframes::render(
        output,
        &clip,
        SkiaFFramesRenderer::new(pipeline, &skia),
        &RenderOptions {
            logger,
            abort_signal,
            media: Some(&media),
            tmp_files_directory: Some(&output.with_extension("segments")),
            frame_range: Some(3..16),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                segment_frames: Some(4),
                gop_size: 4,
                ..Default::default()
            },
            audio_encoder_options: EncoderOptions {
                preferred_encoder: Some(audio_encoder),
                ..Default::default()
            },
            ..Default::default()
        },
    )
}

// Neither side can finish its first block until both have started. A timeout
// turns a serial pipeline into a test failure rather than a hung test.
#[derive(Default)]
struct Overlap {
    frames: Mutex<[usize; 2]>,
    started: Condvar,
}

impl Overlap {
    fn record(&self, side: usize) {
        let mut frames = self.frames.lock().unwrap();
        frames[side] += 1;
        if frames[side] == 1 {
            self.started.notify_all();
            let (frames, _) = self
                .started
                .wait_timeout_while(frames, time::Duration::from_secs(10), |f| f[1 - side] == 0)
                .unwrap();
            assert_ne!(frames[1 - side], 0, "video and audio did not overlap");
        }
    }
}

impl FFramesLogger for Overlap {
    fn log_frame(&self, _: usize, _: usize) {
        self.record(0);
    }

    fn log_audio_frame(&self) {
        self.record(1);
    }

    fn success(&self, _: &Path, _: Option<&PathBuf>) {}
}

fn directory() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("skia-audio-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&dir).unwrap();
    dir
}

#[test]
fn parallel_audio_overlaps_video_and_matches_the_serial_frame_range() {
    let dir = directory();
    let serial = dir.join("serial.mp4");
    let parallel = dir.join("parallel.mp4");
    let progress = Arc::new(Overlap::default());
    export(&serial, Clip::Pulses, 1, Silent, None, "aac").unwrap();
    export(
        &parallel,
        Clip::Pulses,
        2,
        Custom(progress.clone()),
        None,
        "aac",
    )
    .unwrap();
    // 13 video frames, 23,888 samples at 44.1 kHz, including a short last AAC block.
    assert_eq!(*progress.frames.lock().unwrap(), [13, 24]);
    let expected = PreloadedAudioData::decode_raw_file(None, &serial).unwrap();
    let actual = PreloadedAudioData::decode_raw_file(None, &parallel).unwrap();
    assert_eq!(actual.sample_rate, 44_100);
    assert_eq!(actual.samples.len(), expected.samples.len());
    for (index, (got, expected)) in actual
        .samples
        .iter()
        .zip(expected.samples.iter())
        .enumerate()
    {
        assert_eq!(got, expected, "sample {index}");
    }
    assert!((23_888..23_888 + 1024).contains(&actual.samples.len()));
    // 0.25 s and 7/12 s in the source, less the 3-frame trim.
    for offset in [5513, 20_213] {
        assert!(
            actual.samples[offset..offset + 45]
                .iter()
                .any(|v| v.abs() > 0.2)
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn errors_before_muxing_preserve_the_existing_destination() {
    struct Cancel {
        signal: AbortSignal,
        on_audio: bool,
    }
    impl FFramesLogger for Cancel {
        fn init_audio_encoding(&self, _: usize) -> FFramesRendererResult<()> {
            assert!(
                self.on_audio,
                "one-worker render started audio before muxing"
            );
            Ok(())
        }

        fn log_audio_frame(&self) {
            self.signal.abort();
        }

        fn log_frame(&self, index: usize, _: usize) {
            if !self.on_audio && index == 12 {
                self.signal.abort();
            }
        }

        fn success(&self, _: &Path, _: Option<&PathBuf>) {
            panic!("a cancelled export reported success");
        }
    }
    let dir = directory();
    let output = dir.join("existing.mp4");
    fs::write(&output, b"previous").unwrap();
    // Cancel while mixing, or after the final frame of a serial render.
    for workers in [2, 1] {
        let cancel = Arc::new(Cancel {
            signal: AbortSignal::new(),
            on_audio: workers == 2,
        });
        let error = export(
            &output,
            Clip::Pulses,
            workers,
            Custom(cancel.clone()),
            Some(&cancel.signal),
            "aac",
        )
        .unwrap_err();
        assert!(matches!(error, Aborted), "{error}");
    }
    let error = export(&output, Clip::BrokenFrame, 2, Silent, None, "aac").unwrap_err();
    assert!(
        matches!(&error, FramePanicked(panic) if panic.frame == 3),
        "{error}"
    );
    let invalid = "invalid\0encoder";
    let error = export(&output, Clip::Pulses, 2, Silent, None, invalid).unwrap_err();
    assert!(
        matches!(error, ConcatChunkError(CStringError(_))),
        "{error}"
    );
    assert_eq!(fs::read(&output).unwrap(), b"previous");

    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn only_an_absent_audio_map_skips_the_audio_encoder() {
    let dir = directory();
    let output = dir.join("output.mp4");
    export(&output, Clip::NoAudio, 2, Silent, None, "invalid\0encoder").unwrap();
    assert!(PreloadedAudioData::decode_raw_file(None, &output).is_err());

    export(&output, Clip::EmptyMap, 2, Silent, None, "aac").unwrap();
    let silent = PreloadedAudioData::decode_raw_file(None, &output).unwrap();
    assert!(!silent.samples.is_empty());
    assert!(silent.samples.iter().all(|v| v.abs() < 1e-5));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn muxer_open_error_survives_audio_preparation() {
    let dir = directory();
    let output = dir.join("blocked.mp4");
    fs::create_dir(&output).unwrap();
    let error = export(&output, Clip::Pulses, 2, Silent, None, "aac").unwrap_err();
    assert!(
        matches!(
            &error,
            ConcatChunkError(CantOpenFile(path)) if path == &output
        ),
        "{error}"
    );
    fs::remove_dir_all(dir).unwrap();
}
