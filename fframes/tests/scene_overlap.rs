use fframes::{
    AudioMap, AudioTimelineSamples, AudioTimelineUnit, AudioTimestamp, Duration, FFramesContext,
    Frame, Overlap, ResolvedRenderingTimeline, Scene, Scenes, ScenesWithAudio, Svgr, TimeBase,
    TimelineIndex, error::FFramesError, resolve_timeline,
};

#[derive(Debug)]
struct Shot(usize, fn() -> Overlap);

impl Scene for Shot {
    fn duration(&self) -> Duration<'_> {
        Duration::Frames(self.0)
    }

    fn overlap(&self) -> Overlap {
        (self.1)()
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([(
            "cue.wav",
            AudioTimestamp::Frame(0)..AudioTimestamp::Frame(1),
        )])
    }

    fn render_frame(&self, _: Frame, _: &FFramesContext) -> Svgr<'_> {
        Svgr::empty()
    }
}

fn resolve(
    shots: &[Shot],
) -> Result<ResolvedRenderingTimeline<'_, AudioTimelineSamples>, FFramesError> {
    let scenes = Scenes::from(shots.iter().map(|s| s as &dyn Scene).collect::<Vec<_>>());
    resolve_timeline(
        &Duration::Auto,
        &ScenesWithAudio::new(&scenes),
        &TimeBase {
            fps: 30,
            sample_rate: 48_000,
        },
        &AudioMap::none(),
        |_| Ok(1.0),
    )
}

#[test]
fn previous_overlap_cannot_start_before_frame_zero() {
    let shots = [
        Shot(30, || Overlap::None),
        Shot(30, || Overlap::Previous(2.0)),
    ];
    let Err(FFramesError::UserError(message)) = resolve(&shots) else {
        panic!("expected an error for 60 frames of overlap after 30 frames");
    };
    assert!(
        message.contains("#1") && message.contains("Shot"),
        "{message}"
    );
    assert!(
        message.contains("60") && message.contains("30"),
        "{message}"
    );
    assert!(matches!(
        resolve(&[Shot(30, || Overlap::PreviousAndNext {
            previous: 0.1,
            next: 0.2
        })]),
        Err(FFramesError::UserError(_))
    ));
}

#[test]
fn an_unrepresentable_end_fails_before_resolving_audio() {
    let first = Shot(usize::MAX, || Overlap::None);
    assert!(matches!(
        resolve(&[first, Shot(1, || Overlap::None)]),
        Err(FFramesError::UserError(_))
    ));
    assert!(matches!(
        resolve(&[Shot(usize::MAX, || Overlap::Next(0.1))]),
        Err(FFramesError::UserError(_))
    ));
}

#[test]
fn overlap_can_reach_frame_zero_across_multiple_scenes() {
    let shots = [
        Shot(30, || Overlap::Next(0.2)),
        Shot(30, || Overlap::PreviousAndNext {
            previous: 0.1,
            next: 0.1,
        }),
        Shot(30, || Overlap::Previous(1.7)),
    ];
    let timeline = resolve(&shots).unwrap();
    assert_eq!(timeline.duration_in_frames, 81);
    let index = TimelineIndex::new(30, timeline.duration_in_frames, timeline.scenes.as_ref());
    assert_eq!(index.scenes[0].frames, 0..36);
    assert_eq!(index.scenes[1].frames, 21..57);
    assert_eq!(index.scenes[2].frames, 0..81);
    let audio = timeline.audio_map.unwrap();
    assert_eq!(audio.tracks()[1].range.start.as_usize(), 33_600);
    assert_eq!(audio.tracks()[2].range.start.as_usize(), 0);
}
