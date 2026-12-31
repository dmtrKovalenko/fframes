use fframes::{
    AudioMap, AudioTimelineFrames, AudioTimelineSamples, Duration, Scenes, ScenesWithAudio,
    TimeBase, animation::Easing, error::FFramesError, resolve_timeline, timeline,
};

#[test]
fn an_open_spring_needs_an_end_before_it_can_set_the_video_length() {
    let spring = Easing::Spring {
        mass: 1.,
        stiffness: 180.,
        damping: 0.,
    };
    let open = timeline!(at 0.0, animate 0.0_f32 => 100., spring);
    let bounded = timeline!(at 0.0 => 1.25, animate 0.0_f32 => 100., spring);
    let resolve = |duration| {
        resolve_timeline::<AudioTimelineSamples, _>(
            &duration,
            &ScenesWithAudio::new(&Scenes::empty()),
            &TimeBase {
                fps: 30,
                sample_rate: 48_000,
            },
            &AudioMap::none(),
            |_| unreachable!(),
        )
        .map(|timeline| timeline.duration_in_frames)
    };
    assert_eq!(
        resolve(Duration::Seconds(bounded.total_duration)).unwrap(),
        37
    );
    for duration in [
        Duration::Seconds(open.total_duration),
        Duration::Seconds(f32::INFINITY),
        Duration::Frames(1) + Duration::Seconds(open.total_duration),
    ] {
        let err = resolve(duration).unwrap_err();
        assert!(err.to_string().contains("30 fps"), "{err}");
    }
}

#[test]
fn media_seconds_must_fit_the_frame_counter_before_conversion() {
    let limit = (1_u128 << usize::BITS) as f64;
    let resolve = |duration, seconds| {
        resolve_timeline::<AudioTimelineFrames, _>(
            &duration,
            &ScenesWithAudio::new(&Scenes::empty()),
            &TimeBase {
                fps: 2,
                sample_rate: 48_000,
            },
            &AudioMap::none(),
            |_| Ok(seconds),
        )
        .map(|timeline| timeline.duration_in_frames)
    };
    for duration in [
        Duration::FromVideo("clip.mov"),
        Duration::FromAudio("voice.wav"),
    ] {
        assert!(matches!(
            resolve(duration, limit / 2.),
            Err(FFramesError::UserError(_))
        ));
    }
    assert!(resolve(Duration::FromVideo("clip.mov"), (limit / 2.).next_down()).is_ok());
    assert_eq!(
        resolve(Duration::Frames(usize::MAX), 0.).unwrap(),
        usize::MAX
    );
}
