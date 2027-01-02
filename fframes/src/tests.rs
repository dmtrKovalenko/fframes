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

    fn markers(&self) -> crate::Markers<'_> {
        crate::Markers::from([
            ("title-hit", crate::Duration::Seconds(1.5)),
            ("halfway", crate::Duration::Seconds(30.)),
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
        &video.markers(),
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
fn resolve_timeline_places_markers_on_the_frame_clock() {
    let video = FakeVideo {};
    let tb = crate::TimeBase {
        sample_rate: 1000,
        fps: 24,
    };

    let ResolvedRenderingTimeline { markers, .. } = resolve_timeline::<AudioTimelineSamples, _>(
        &video.duration(),
        &crate::ScenesWithAudio::new(&video.define_scenes()),
        &tb,
        &video.audio(),
        &video.markers(),
        |_| Ok(1.),
    )
    .unwrap();

    assert_eq!(markers[0].name, "title-hit");
    assert_eq!(markers[0].frame, 36);
    assert_eq!(markers[1].name, "halfway");
    assert_eq!(markers[1].frame, 720);
}

#[test]
fn auto_duration_prefers_scenes_and_falls_back_to_audio() {
    use crate::Duration::{Auto, Frames};
    use crate::{Scenes, ScenesWithAudio, TimeBase};

    let video = FakeVideo {};
    let time_base = TimeBase {
        fps: FakeVideo::FPS,
        sample_rate: 48_000,
    };
    let resolve = |duration: crate::Duration<'_>, scenes: &Scenes<'_>| {
        resolve_timeline::<AudioTimelineSamples, _>(
            &duration,
            &ScenesWithAudio::new(scenes),
            &time_base,
            &AudioMap::from([("track.wav", AudioTimestamp::Second(0.)..AudioTimestamp::Eof)]),
            &crate::Markers::none(),
            |_| Ok(1.),
        )
        .unwrap()
        .duration_in_frames
    };

    // Two 30-second scenes and a 1-second track.
    let scenes = video.define_scenes();
    assert_eq!(resolve(Auto, &scenes), 60 * FakeVideo::FPS);
    assert_eq!(
        resolve(Frames(3) + (Auto - Frames(1)), &scenes),
        60 * FakeVideo::FPS + 2
    );
    assert_eq!(resolve(Auto, &Scenes::from(vec![])), FakeVideo::FPS);
}

#[test]
fn a_scene_cannot_start_before_the_video() {
    use crate::{Duration, Overlap, Scenes, ScenesWithAudio, TimeBase};

    #[derive(Debug)]
    struct Shot(f32);
    impl Scene for Shot {
        fn duration(&self) -> Duration<'_> {
            Duration::Frames(30)
        }
        fn overlap(&self) -> Overlap {
            Overlap::Previous(self.0)
        }
        fn render_frame(&self, _: Frame, _: &FFramesContext) -> crate::Svgr<'_> {
            unimplemented!()
        }
    }

    let resolve = |previous: f32| {
        let shots = [Shot(0.), Shot(previous)];
        let scenes = Scenes::from(vec![&shots[0] as &dyn Scene, &shots[1] as &dyn Scene]);
        resolve_timeline::<AudioTimelineSamples, _>(
            &Duration::Auto,
            &ScenesWithAudio::new(&scenes),
            &TimeBase {
                fps: 30,
                sample_rate: 48_000,
            },
            &AudioMap::none(),
            &crate::Markers::none(),
            |_| Ok(1.),
        )
        .map(|timeline| timeline.duration_in_frames)
    };
    assert_eq!(resolve(1.).unwrap(), 60);
    let message = resolve(2.).unwrap_err().to_string();
    assert!(message.contains("Scene #1 (Shot)"), "{message}");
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
        &crate::Markers::none(),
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

    for (source, expected) in [(19.2..24.7, 165), (0.0..2.0333, 60)] {
        let clip = crate::Clip::new("clip.mp4", source);
        assert_eq!(clip.frames(30), expected);
        let crate::Duration::Seconds(clip_seconds) = clip.duration() else {
            panic!("a clip with an end has a duration in seconds");
        };
        assert_eq!(frames(clip_seconds, 30), expected);
    }
}

#[test]
fn a_duration_must_fit_the_frame_counter() {
    let no_media = |_, _: &str| -> crate::error::Result<f64> { Ok(0.) };
    for seconds in [f32::MAX, f32::INFINITY] {
        let duration = crate::Duration::Seconds(seconds);
        let frames = duration.to_frames_async(30, &AudioMap::none(), &no_media);
        assert!(matches!(
            frames,
            Err(crate::error::FFramesError::UserError(_))
        ));
    }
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

#[test]
fn cumulative_scenes_share_fractional_frames() {
    use crate::{Duration, Scenes, ScenesWithAudio, TimeBase};

    #[derive(Debug)]
    struct Card {
        cumulative: bool,
    }
    impl Scene for Card {
        fn duration(&self) -> Duration<'_> {
            Duration::Seconds(0.25)
        }
        fn use_cumulative_seconds(&self) -> bool {
            self.cumulative
        }
        fn render_frame(&self, _: Frame, _: &FFramesContext) -> crate::Svgr<'_> {
            unimplemented!()
        }
    }

    // A card is 7.5 frames. The third one ends the first run.
    let cards = [true, true, false, true, true].map(|cumulative| Card { cumulative });
    let scenes = Scenes::from(cards.iter().map(|c| c as &dyn Scene).collect::<Vec<_>>());
    let timeline = resolve_timeline::<AudioTimelineSamples, _>(
        &Duration::Auto,
        &ScenesWithAudio::new(&scenes),
        &TimeBase {
            fps: 30,
            sample_rate: 48_000,
        },
        &AudioMap::none(),
        &crate::Markers::none(),
        |_| Ok(1.),
    )
    .unwrap();
    let cuts: Vec<usize> = timeline
        .scenes
        .unwrap()
        .iter()
        .map(|(range, ..)| range.end)
        .collect();
    assert_eq!(cuts, [7, 15, 22, 29, 37]);
}
