//! A `MediaDirectory` opens its audio and decodes it on first use. These tests pin what
//! must not change with that: the length the timeline is built from, the mix, and the errors.

use std::path::{Path, PathBuf};

use crate::media::PreloadedAudioData;
use crate::{
    AudioData, AudioMap, AudioMixOptions, AudioMixer, AudioTimelineSamples, AudioTimelineUnit,
    AudioTimestamp, Color, CpuFrameRenderer, DeferredAudioData, Duration, FFramesContext, Frame,
    MediaDirectory, MediaProvider, Previewer, RenderOptions, Svgr, Video,
};

const AUDIO: &[&str] = &["mp3", "wav", "flac", "aac", "pcm", "ogg", "mp2", "m4a"];
const VIDEO: &[&str] = &["mp4", "webm", "mkv", "avi", "mov", "flv", "wmv", "m4v"];

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn media_files(folder: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.flatten().map(|entry| entry.path()) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if path.is_dir() {
            if !matches!(name, "target" | "node_modules" | "pkg" | "hls") {
                media_files(&path, files);
            }
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| AUDIO.contains(&extension) || VIDEO.contains(&extension))
        {
            files.push(path);
        }
    }
}

/// The length a deferred file reports is the number of samples decoding returns, for every
/// audio and video file of the repository. Compressed audio is decoded for it; PCM is not.
#[test]
fn deferred_length_is_the_decoded_length_for_every_fixture() {
    let root = repository();
    let mut files = Vec::new();
    for folder in [
        "examples",
        "fframes-media/test_audio",
        "fframes/test-media",
        "fframes-native-player/examples",
        "landing",
    ] {
        media_files(&root.join(folder), &mut files);
    }
    files.sort();

    let (mut compared, mut without_decoding) = (0, 0);
    for file in &files {
        let decoded = PreloadedAudioData::decode_raw_file_stereo(None, file);
        let Ok(deferred) = DeferredAudioData::open(file) else {
            // A video file without an audio track.
            assert!(decoded.is_err(), "{} opens only eagerly", file.display());
            continue;
        };
        let decoded = decoded.unwrap_or_else(|error| panic!("{}: {error:?}", file.display()));
        let audio = AudioData::Deferred(deferred);
        let known_early = !audio.length_needs_decoding();

        assert_eq!(
            audio.try_length().unwrap(),
            (decoded.samples.len(), decoded.sample_rate),
            "{}",
            file.display()
        );
        assert_eq!(
            audio.duration_in_seconds(),
            decoded.duration_in_seconds(),
            "{}",
            file.display()
        );
        let AudioData::Deferred(deferred) = &audio else {
            unreachable!()
        };
        assert_eq!(deferred.is_decoded(), !known_early, "{}", file.display());
        without_decoding += usize::from(known_early);

        let samples = audio.try_preloaded().unwrap();
        assert_eq!(samples.samples, decoded.samples, "{}", file.display());
        assert_eq!(samples.right, decoded.right, "{}", file.display());
        // And the same length again once the samples are there.
        assert_eq!(
            audio.try_length().unwrap(),
            (decoded.samples.len(), decoded.sample_rate)
        );
        compared += 1;
    }

    // mp3, wav, flac and aac in fframes-media/test_audio alone.
    assert!(compared >= 4, "found only {compared} audio fixtures");
    assert!(without_decoding >= 1, "no PCM fixture was found");
}

struct TempFolder(PathBuf);

impl TempFolder {
    /// A folder with copies of the fixtures: `(fixture, name in the folder)`.
    fn with(files: &[(&str, &str)]) -> Self {
        let folder =
            std::env::temp_dir().join(format!("fframes-deferred-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        for (fixture, name) in files {
            std::fs::copy(repository().join(fixture), folder.join(name)).unwrap();
        }
        Self(folder)
    }
}

impl Drop for TempFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const MP3: &str = "fframes-media/test_audio/audio.mp3";
const WAV: &str = "fframes-media/test_audio/audio.wav";

fn deferred<'a>(media: &'a dyn MediaProvider<'a>, name: &str) -> &'a DeferredAudioData {
    match media.resolve_audio(name) {
        Some(AudioData::Deferred(deferred)) => deferred,
        other => panic!("{name} is not deferred: {other:?}"),
    }
}

struct Clip {
    audio: fn() -> AudioMap<'static>,
    duration: fn() -> Duration<'static>,
}

impl Video for Clip {
    const FPS: usize = 10;
    const WIDTH: usize = 40;
    const HEIGHT: usize = 20;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        (self.duration)()
    }

    fn audio(&self) -> AudioMap<'_> {
        (self.audio)()
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
                <rect x="0" y="0" width="20" height="20" fill="#ff0000" />
            </svg>
        )
    }
}

#[test]
fn drawing_a_frame_does_not_decode_audio() {
    let folder = TempFolder::with(&[(MP3, "voice.mp3"), (WAV, "music.wav"), (MP3, "unused.mp3")]);
    let directory = MediaDirectory::read_folder(&folder.0).unwrap();
    let media = directory.process_media_source().unwrap();
    let files = ["voice.mp3", "music.wav", "unused.mp3"];
    assert!(
        files
            .iter()
            .all(|file| !deferred(&media, file).is_decoded())
    );

    // The length of a PCM file is known from its packets and the range of the mp3 is
    // explicit: the timeline needs no samples.
    let video = Clip {
        duration: || Duration::Auto,
        audio: || {
            AudioMap::from([
                ("music.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof),
                (
                    "voice.mp3",
                    AudioTimestamp::Second(1.)..AudioTimestamp::Second(2.),
                ),
            ])
        },
    };
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let mut previewer = Previewer::new(&video, &options).unwrap();
    // 926 100 samples at 44.1 kHz are 21 s.
    assert_eq!(previewer.timeline().duration_in_frames, 210);
    let frame = previewer
        .render(3, &mut CpuFrameRenderer::default())
        .unwrap();
    assert_eq!(&frame.pixels[..4], &[255, 0, 0, 255]);
    assert!(
        files
            .iter()
            .all(|file| !deferred(&media, file).is_decoded())
    );

    // The mix reads the two files of the audio map and nothing else.
    AudioMixer::decode_tracks(
        previewer.resolved_timeline().audio_map.as_ref(),
        Some(&media),
    )
    .unwrap();
    assert!(deferred(&media, "voice.mp3").is_decoded());
    assert!(deferred(&media, "music.wav").is_decoded());
    assert!(!deferred(&media, "unused.mp3").is_decoded());
}

#[test]
fn a_timeline_that_ends_with_a_compressed_file_decodes_only_that_file() {
    let folder = TempFolder::with(&[(MP3, "voice.mp3"), (MP3, "unused.mp3")]);
    let directory = MediaDirectory::read_folder(&folder.0).unwrap();
    let media = directory.process_media_source().unwrap();

    let video = Clip {
        duration: || Duration::FromAudio("voice.mp3"),
        audio: || AudioMap::from([("voice.mp3", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)]),
    };
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let previewer = Previewer::new(&video, &options).unwrap();

    assert_eq!(previewer.timeline().duration_in_frames, 210);
    assert!(deferred(&media, "voice.mp3").is_decoded());
    assert!(!deferred(&media, "unused.mp3").is_decoded());
}

fn mix<'m>(media: &'m dyn MediaProvider<'m>, video: &Clip) -> (Vec<f32>, Vec<f32>) {
    let options = RenderOptions {
        media: Some(media),
        ..Default::default()
    };
    let previewer = Previewer::new(video, &options).unwrap();
    let sample_rate = options.audio_encoder_options.sample_rate;
    let time_base = crate::TimeBase {
        fps: Clip::FPS,
        sample_rate,
    };
    let total = AudioTimelineSamples::from_frames(30, &time_base).as_usize();
    let audio_map = previewer.resolved_timeline().audio_map.as_ref();
    AudioMixer::decode_tracks(audio_map, Some(media)).unwrap();
    AudioMixer::new(
        audio_map,
        Some(media),
        sample_rate,
        0..total,
        total,
        AudioMixOptions::default(),
    )
    .render_all()
}

/// The mix of deferred files is the mix of the same files decoded up front.
#[test]
fn the_mix_of_deferred_audio_is_bit_identical() {
    let folder = TempFolder::with(&[(MP3, "voice.mp3"), (WAV, "music.wav")]);
    let directory = MediaDirectory::read_folder(&folder.0).unwrap();
    let lazy = directory.process_media_source().unwrap();
    let mut eager = crate::DynamicMediaProvider::default();
    for name in ["voice.mp3", "music.wav"] {
        let decoded =
            PreloadedAudioData::decode_raw_file_stereo(None, &folder.0.join(name)).unwrap();
        eager = eager.with_audio(name, AudioData::Preloaded(decoded));
    }

    let video = Clip {
        duration: || Duration::Seconds(3.),
        audio: || {
            AudioMap::from([
                ("music.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof),
                (
                    "voice.mp3",
                    AudioTimestamp::Second(0.5)..AudioTimestamp::Eof,
                ),
            ])
        },
    };
    let (left, right) = mix(&lazy, &video);
    let (eager_left, eager_right) = mix(&eager, &video);

    assert!(left.iter().any(|sample| *sample != 0.));
    assert!(
        left.iter()
            .map(|s| s.to_bits())
            .eq(eager_left.iter().map(|s| s.to_bits()))
    );
    assert!(
        right
            .iter()
            .map(|s| s.to_bits())
            .eq(eager_right.iter().map(|s| s.to_bits()))
    );
}

#[test]
fn a_file_that_is_not_audio_still_fails_when_the_folder_is_processed() {
    let folder = TempFolder::with(&[]);
    std::fs::write(folder.0.join("broken.mp3"), b"this is not an mp3 file").unwrap();
    let directory = MediaDirectory::read_folder(&folder.0).unwrap();

    assert!(directory.process_media_source().is_err());
}

#[test]
fn a_decode_error_on_first_use_is_an_error_and_not_silence() {
    let folder = TempFolder::with(&[(MP3, "voice.mp3")]);
    let directory = MediaDirectory::read_folder(&folder.0).unwrap();
    let media = directory.process_media_source().unwrap();
    // The file goes away between the import and the first read.
    std::fs::remove_file(folder.0.join("voice.mp3")).unwrap();

    let video = Clip {
        duration: || Duration::Auto,
        audio: || AudioMap::from([("voice.mp3", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)]),
    };
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let error = Previewer::new(&video, &options)
        .err()
        .expect("the length needs the file");
    assert!(error.to_string().contains("voice.mp3"), "{error}");

    let audio = media.resolve_audio("voice.mp3").unwrap();
    assert!(audio.try_preloaded().is_err());
    assert!(audio.preloaded().is_none());
    assert!(AudioData::decode_all([audio]).is_err());
    // Readers without a way to fail get nothing, and do not panic.
    assert_eq!(audio.get_frame_data(256, 0, 30), [0_f32; 0]);
    assert_eq!(audio.duration_in_samples(), 0);
}

#[test]
fn threads_that_read_at_once_decode_the_file_once() {
    let folder = TempFolder::with(&[(MP3, "voice.mp3")]);
    let audio = AudioData::Deferred(DeferredAudioData::open(folder.0.join("voice.mp3")).unwrap());

    let buffers: Vec<usize> = std::thread::scope(|scope| {
        let readers: Vec<_> = (0..8)
            .map(|frame| {
                let audio = &audio;
                scope.spawn(move || audio.get_frame_data(256, frame, 30).as_ptr() as usize)
            })
            .collect();
        readers
            .into_iter()
            .map(|reader| reader.join().unwrap())
            .collect()
    });

    let decoded = audio.try_preloaded().unwrap();
    let start = decoded.samples.as_ptr() as usize;
    for (frame, buffer) in buffers.into_iter().enumerate() {
        let offset = frame * decoded.sample_rate as usize / 30 * size_of::<f32>();
        assert_eq!(buffer, start + offset, "frame {frame} read another decode");
    }
}
