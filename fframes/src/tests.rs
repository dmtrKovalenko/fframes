use crate::{
    AudioMap, AudioTimelineSamples, AudioTimestamp, FFramesContext, Frame,
    ResolvedRenderingTimeline, Scene, Video, resolve_timeline,
};

#[derive(Debug)]
struct FakeScene {}

impl Scene for FakeScene {
    fn audio(&self) -> AudioMap<'_> {
        use AudioTimestamp::*;

        AudioMap::from([
            ("scene1.mp3", Second(0.)..Second(10.)),
            ("scene2.mp3", Second(20.)..Eof + Second(1.)),
        ])
    }

    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Seconds(30.)
    }

    fn render_frame(&self, _: crate::Frame, _: &crate::FFramesContext) -> crate::Svgr<'_> {
        unimplemented!()
    }
}

struct FakeVideo {}

impl Video for FakeVideo {
    const FPS: usize = 24;
    const WIDTH: usize = 100;
    const HEIGHT: usize = 100;

    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Auto
    }

    fn audio(&self) -> AudioMap<'_> {
        use AudioTimestamp::*;

        AudioMap::from([
            ("audio1.mp3", Second(0.)..Second(10.)),
            ("audio2.mp3", Second(10.)..Second(20.)),
        ])
    }

    fn define_scenes(&self) -> crate::Scenes<'_> {
        crate::Scenes::from(vec![
            &FakeScene {} as &dyn Scene,
            &FakeScene {} as &dyn Scene,
        ])
    }

    fn render_frame(&self, _: Frame, _: &FFramesContext) -> crate::Svgr<'_> {
        unimplemented!()
    }
}

#[test]
fn test_audio_map_resolve() {
    let video = FakeVideo {};
    let audio_map = video.audio();

    let tb = crate::TimeBase {
        sample_rate: 1000,
        fps: 24,
    };

    let ResolvedRenderingTimeline { audio_map, .. } = resolve_timeline::<AudioTimelineSamples, _>(
        &video.duration(),
        &crate::ScenesWithAudio::new(&video.define_scenes()),
        &tb,
        &audio_map,
        |_| Ok(1.),
    )
    .unwrap();

    let resolved = audio_map
        .unwrap()
        .0
        .into_iter()
        .map(|track| (track.file, track.range))
        .collect::<Vec<_>>();

    assert_eq!(
        resolved,
        vec![
            (
                "audio1.mp3".to_string(),
                AudioTimelineSamples(0)..AudioTimelineSamples(10000)
            ),
            (
                "audio2.mp3".to_string(),
                AudioTimelineSamples(10000)..AudioTimelineSamples(20000)
            ),
            (
                "scene1.mp3".to_string(),
                AudioTimelineSamples(0)..AudioTimelineSamples(10000)
            ),
            (
                "scene2.mp3".to_string(),
                AudioTimelineSamples(20000)..AudioTimelineSamples(22000)
            ),
            (
                "scene1.mp3".to_string(),
                AudioTimelineSamples(30000)..AudioTimelineSamples(40000)
            ),
            (
                "scene2.mp3".to_string(),
                AudioTimelineSamples(50000)..AudioTimelineSamples(52000)
            )
        ]
    );
}

#[test]
fn auto_duration_uses_the_audio_map_when_the_scene_list_is_empty() {
    use crate::AudioTimestamp::{Eof, Second};
    use crate::{Duration, Scenes, ScenesWithAudio, TimeBase, error::FFramesError};

    let time_base = TimeBase {
        fps: 30,
        sample_rate: 48_000,
    };
    let audio = AudioMap::from([("track.wav", Second(0.)..Eof)]);
    let empty: [Box<dyn Scene>; 0] = [];
    for scenes in [
        Scenes::empty(),
        Scenes::from(vec![]),
        Scenes::from(empty.as_slice()),
    ] {
        let scenes = ScenesWithAudio::new(&scenes);
        let resolve = |duration: Duration<'_>, map: &AudioMap| {
            resolve_timeline::<AudioTimelineSamples, _>(&duration, &scenes, &time_base, map, |_| {
                Ok(1.5)
            })
        };
        let timeline = resolve(Duration::Auto, &audio).unwrap();
        assert_eq!(timeline.duration_in_frames, 45);
        assert_eq!(
            timeline.audio_map.unwrap().tracks()[0].range,
            AudioTimelineSamples(0)..AudioTimelineSamples(72_000)
        );
        assert!(matches!(
            resolve(Duration::Auto, &AudioMap::none()),
            Err(FFramesError::MissingDurationOrScenes)
        ));
        assert_eq!(
            resolve(Duration::Frames(3), &audio)
                .unwrap()
                .duration_in_frames,
            3
        );
        assert_eq!(
            resolve(Duration::Auto - Duration::Frames(1), &audio)
                .unwrap()
                .duration_in_frames,
            44
        );
    }
}

#[test]
fn auto_duration_uses_the_scene_total_inside_expressions() {
    use crate::Duration::{Auto, Frames};
    use crate::{ScenesWithAudio, TimeBase};

    let video = FakeVideo {};
    let scenes = ScenesWithAudio::new(&video.define_scenes());
    let time_base = TimeBase {
        fps: FakeVideo::FPS,
        sample_rate: 48_000,
    };
    let resolve = |duration: crate::Duration<'_>, audio: &AudioMap| {
        resolve_timeline::<AudioTimelineSamples, _>(&duration, &scenes, &time_base, audio, |_| {
            Ok(1.)
        })
        .map(|timeline| timeline.duration_in_frames)
    };
    // Two 30-second scenes take precedence over the 20-second soundtrack.
    let total = 60 * FakeVideo::FPS;
    assert_eq!(resolve(Auto + Frames(0), &video.audio()).unwrap(), total);
    assert_eq!(
        resolve(Frames(3) + (Auto - Frames(1)), &video.audio()).unwrap(),
        total + 2
    );
    assert_eq!(
        resolve(Auto - Frames(1), &AudioMap::none()).unwrap(),
        total - 1
    );
    assert!(matches!(
        resolve(Auto + Frames(usize::MAX), &AudioMap::none()),
        Err(crate::error::FFramesError::Overflow(_, by)) if by == total
    ));
}

#[test]
fn auto_duration_still_uses_a_zero_length_scene() {
    use crate::{Duration, Scenes, ScenesWithAudio, TimeBase};

    #[derive(Debug)]
    struct Zero;
    impl Scene for Zero {
        fn duration(&self) -> Duration<'_> {
            Duration::Frames(0)
        }
        fn render_frame(&self, _: Frame, _: &FFramesContext) -> crate::Svgr<'_> {
            unreachable!()
        }
    }

    let timeline = resolve_timeline::<AudioTimelineSamples, _>(
        &Duration::Auto,
        &ScenesWithAudio::new(&Scenes::from(vec![&Zero as &dyn Scene])),
        &TimeBase {
            fps: 30,
            sample_rate: 48_000,
        },
        &AudioMap::from([("track.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)]),
        |_| Ok(1.5),
    )
    .unwrap();
    assert_eq!(timeline.duration_in_frames, 0);
}

#[test]
fn auto_duration_uses_scene_audio_before_clipping_the_global_track() {
    use crate::{Duration, Scenes, ScenesWithAudio, TimeBase};

    #[derive(Debug)]
    struct Narrated;
    impl Scene for Narrated {
        fn duration(&self) -> Duration<'_> {
            Duration::Auto + Duration::Frames(1)
        }
        fn audio(&self) -> AudioMap<'_> {
            AudioMap::from([("voice.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)])
        }
        fn render_frame(&self, _: Frame, _: &FFramesContext) -> crate::Svgr<'_> {
            unreachable!()
        }
    }

    let timeline = resolve_timeline::<AudioTimelineSamples, _>(
        &Duration::Auto,
        &ScenesWithAudio::new(&Scenes::from(vec![&Narrated as &dyn Scene])),
        &TimeBase {
            fps: 30,
            sample_rate: 48_000,
        },
        &AudioMap::from([("track.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)]),
        |file| Ok(if file == "voice.wav" { 1.5 } else { 5. }),
    )
    .unwrap();
    assert_eq!(timeline.duration_in_frames, 46);
    let audio = timeline.audio_map.unwrap();
    assert_eq!(audio.tracks()[0].range.end, AudioTimelineSamples(73_600));
    assert_eq!(audio.tracks()[1].range.end, AudioTimelineSamples(72_000));
}

#[test]
fn timeline_reads_each_stream_duration_from_the_same_file() {
    use crate::media::{GeneralVideoFileMetadata, PreloadedAudioData, VideoMedia};
    use crate::{AudioData, Duration, DynamicMediaProvider, Scenes, ScenesWithAudio, TimeBase};

    let file = "clip.mp4";
    let media = DynamicMediaProvider::default()
        .with_audio(
            file,
            AudioData::Preloaded(PreloadedAudioData {
                samples: vec![0.; 800].into(),
                sample_rate: 100,
                right: None,
            }),
        )
        .with_video(
            file,
            VideoMedia {
                path: file.into(),
                metadata: Some(GeneralVideoFileMetadata {
                    width: 16,
                    height: 16,
                    fps: 30.,
                    duration: 10.,
                }),
            },
        );
    let timeline = crate::resolve_media_timeline::<AudioTimelineSamples>(
        &(Duration::FromVideo(file) + Duration::FromAudio(file)),
        &ScenesWithAudio::new(&Scenes::empty()),
        &TimeBase {
            fps: 30,
            sample_rate: 100,
        },
        &AudioMap::from([(file, AudioTimestamp::Second(0.)..AudioTimestamp::Eof)]),
        Some(&media),
        |_| panic!("both streams are present"),
    )
    .unwrap();
    assert_eq!(timeline.duration_in_frames, 18 * 30);
    assert_eq!(
        timeline.audio_map.unwrap().tracks()[0].range.end,
        AudioTimelineSamples(800)
    );
}

#[test]
fn audio_map_collects_the_files_its_timestamps_measure() {
    use AudioTimestamp::{DurationOfAudio, Eof, Second};

    let map = AudioMap::from([(
        "music.wav",
        DurationOfAudio("intro.wav")..Eof + DurationOfAudio("voice.wav") + Second(1.),
    )]);

    assert_eq!(
        map.used_audio_files::<Vec<_>>().unwrap(),
        ["intro.wav", "music.wav", "voice.wav"]
    );
}

/// `include_media_dir!` mixes audio down to mono unless it gets the `stereo` option.
mod embedded_audio_channels {
    use crate::StaticMediaProvider;

    mod stereo {
        fframes_media_dir_macro::include_media_dir!(pub struct Media, "fframes/test-media/stereo", stereo);
    }
    mod mono {
        fframes_media_dir_macro::include_media_dir!(pub struct Media, "fframes/test-media/stereo");
    }

    fn channels(audio: &crate::AudioData) -> (Vec<f32>, Option<Vec<f32>>) {
        let crate::AudioData::Preloaded(data) = audio else {
            panic!("embedded audio is preloaded");
        };
        (
            data.samples.to_vec(),
            data.right.as_ref().map(|r| r.to_vec()),
        )
    }

    #[test]
    fn stereo_option_keeps_both_channels() {
        let media = stereo::Media::prepare().unwrap();
        let (left, right) = channels(&media.tone_wav);
        let right = right.expect("the right channel is embedded");
        assert_eq!(left.len(), right.len());
        // The fixture has a tone on the left and silence on the right.
        assert!(left.iter().any(|s| s.abs() > 0.1));
        assert!(right.iter().all(|s| s.abs() < 1e-3));
    }

    #[test]
    fn audio_is_mono_by_default() {
        let media = mono::Media::prepare().unwrap();
        let (mixed, right) = channels(&media.tone_wav);
        assert!(right.is_none());
        assert!(mixed.iter().any(|s| s.abs() > 0.05));
    }

    #[test]
    fn new_and_prepare_share_embedded_static_data() {
        let from_new = mono::Media::new().unwrap();
        let from_prepare = mono::Media::prepare().unwrap();
        let (crate::AudioData::Preloaded(a), crate::AudioData::Preloaded(b)) =
            (&from_new.tone_wav, &from_prepare.tone_wav)
        else {
            panic!("embedded audio is preloaded");
        };
        assert!(std::ptr::eq(a.samples.as_ptr(), b.samples.as_ptr()));
    }
}

/// Durations, overlaps, clips and frames resolve seconds with the same rule
/// (`time_base::seconds_to_frames`), so the same seconds are the same frames in each.
#[test]
fn seconds_are_the_same_frames_everywhere() {
    let no_media = |_, _: &str| -> crate::error::Result<f64> { Ok(0.) };
    let frames = |seconds: f32, fps: usize| {
        crate::Duration::Seconds(seconds)
            .to_frames_async(fps, &AudioMap::none(), &no_media)
            .unwrap()
    };

    for (seconds, fps, expected) in [
        (2.1_f32, 30, 63),
        (4.2, 30, 126),
        (8.4, 30, 252),
        (2.1, 60, 126),
        (1.02, 30, 30),
    ] {
        assert_eq!(frames(seconds, fps), expected, "duration of {seconds} s");
        assert_eq!(
            Frame::new(0, 0, fps).second_to_frame(seconds),
            expected,
            "frame at {seconds} s"
        );
        assert_eq!(
            crate::Overlap::Next(seconds).to_frames(fps),
            (0, expected),
            "overlap of {seconds} s"
        );
        assert_eq!(
            crate::seconds_to_frames(&seconds, fps),
            expected,
            "seconds_to_frames({seconds})"
        );
    }

    let clip = crate::Clip::new("clip.mp4", 19.2..24.7);
    assert_eq!(clip.frames(30), 165);
    let crate::Duration::Seconds(clip_seconds) = clip.duration() else {
        panic!("a clip with an end has a duration in seconds");
    };
    assert_eq!(frames(clip_seconds, 30), 165);
}

#[test]
fn escapes_markup_in_values() {
    use crate::Escaped;

    assert_eq!(
        Escaped(r#"/a.png?x=1&y="2"<ß>"#).to_string(),
        "/a.png?x=1&amp;y=&quot;2&quot;&lt;ß&gt;"
    );
    assert_eq!(Escaped(1.5_f32).to_string(), "1.5");
}
