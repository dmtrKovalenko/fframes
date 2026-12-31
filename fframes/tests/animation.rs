use approx::assert_abs_diff_eq;
use fframes::{
    AnimateRuntimeInput, Color, Frame, Rotate, Transform,
    animation::{
        Animatable, AnimationRuntime, Easing, KeyFrame, KeyFramesAnimation, SpringRuntime,
    },
    timeline,
};
use rand::{Rng, SeedableRng, rngs::StdRng};

const SLOW: Easing = Easing::Spring {
    mass: 1.0,
    stiffness: 4.0,
    damping: 0.5,
};

const FRAME_RATES: [usize; 12] = [1, 12, 23, 24, 25, 30, 48, 50, 59, 60, 120, 240];

#[test]
fn decimal_loop_restarts_at_frame_54() {
    let animation = timeline!(at 0.1 => 0.3, animate 0.0_f32 => 100.0, Easing::Linear);
    assert!(Frame::new(53, 53, 60).animate_loop(&animation) > 90.0);
    assert_eq!(Frame::new(54, 54, 60).animate_loop(&animation), 0.0);
}

#[test]
fn exact_binary_loop_restarts_after_512_cycles() {
    let period = 3183.0 / 4096.0;
    let animation = timeline!(at 0.0 => period, animate 0.0_f32 => 1.0, Easing::Linear);
    // 512 periods at 24 fps are exactly 9549 frames.
    assert_eq!(Frame::new(9549, 9549, 24).animate_loop(&animation), 0.0);
}

#[test]
fn a_half_frame_period_restarts_after_two_cycles() {
    let period = 61_441.0 / 120.0;
    let animation = timeline!(at 0.0 => period, animate 0.0_f32 => 1.0, Easing::Linear);
    assert_eq!(Frame::new(61_441, 61_441, 60).animate_loop(&animation), 0.0);
}

#[test]
fn exact_binary_periods_keep_their_boundaries_across_frame_rates() {
    // Some other fractions round to the same f32 even with f64 division,
    // e.g. 12428/7079 for 7191/4096 and 2732/2731 for 8195/8192.
    for ticks in 1..16384 {
        let period = ticks as f32 / 8192.0;
        let animation = timeline!(at 0.0 => period, animate 0.0_f32 => 1.0, Easing::Linear);
        for fps in FRAME_RATES {
            let frame = Frame::new(ticks * fps, ticks * fps, fps);
            assert_eq!(
                frame.animate_loop(&animation),
                0.0,
                "ticks={ticks} fps={fps}"
            );
        }
    }
}

#[test]
fn ambiguous_milliseconds_keep_the_binary_loop_period() {
    let period = 16_384.0_f32 + 1.0 / 256.0;
    assert_eq!(16_384_003.0_f32 / 1000.0, period);
    assert_eq!(16_384_004.0_f32 / 1000.0, period);
    let animation = timeline!(at 0.0 => period, animate 0.0_f32 => 1.0, Easing::Linear);
    let index = 16_384 * 256 + 1;
    assert_eq!(Frame::new(index, index, 1).animate_loop(&animation), 0.0);
}

#[test]
fn millisecond_loops_restart_on_their_frame() {
    // At 24 fps, 125 loops of N milliseconds take exactly 3N frames.
    let mut frame = Frame::new(0, 0, 24);
    for millis in 1..=120_000 {
        let period = millis as f32 / 1000.0;
        let animation = timeline!(at 0.0 => period, animate 0.0_f32 => 1.0, Easing::Linear);
        frame.index = 3 * millis;
        assert_eq!(frame.animate_loop(&animation), 0.0, "{millis} ms");
    }
}

#[test]
fn a_cached_fraction_tracks_edits_to_the_public_period() {
    let mut animation = timeline!(at 0.0 => 0.3, animate 0.0_f32 => 1.0, Easing::Linear);
    let frame = Frame::new(24, 24, 24);
    assert_abs_diff_eq!(frame.animate_loop(&animation), 1.0 / 3.0, epsilon = 1e-6);
    animation.total_duration = 0.1;
    assert_eq!(frame.animate_loop(&animation), 0.0);
}

#[test]
fn non_scalar_values_hold_and_restart_at_scene_boundaries() {
    let from = Transform::translate(30, 120);
    let to = Transform::translate(-90, 0);
    for easing in [Easing::Linear, Easing::EaseInOut, SLOW] {
        let position = timeline!(at 0.1 => 0.3, animate from => to, easing);
        let color = timeline!(at 0.1 => 0.3, animate Color::BLACK => Color::WHITE, easing);
        let frame = Frame::new(54, 154, 60);
        assert_eq!(frame.animate_loop(&position), from);
        assert_eq!(frame.animate_loop(&color), Color::BLACK);
        assert_eq!(frame.animate(&position), to);
        assert_eq!(frame.animate(&color), Color::WHITE);
    }
}

#[test]
fn rotation_moves_between_explicit_origins_and_holds_the_target() {
    let from = Transform::rotate(Rotate {
        angle: 0.0,
        origin: Some((0.0, 0.0)),
    });
    let to = Transform::rotate(Rotate {
        angle: 90.0,
        origin: Some((100.0, 0.0)),
    });
    let animation = timeline!(at 0.0 => 1.0, animate from => to, Easing::Linear);
    let runtime = AnimationRuntime::new(1.0, &Easing::Linear);
    assert_eq!(animation.final_value, to);
    for (index, x) in [(0, 0.0), (15, 25.0), (30, 50.0), (60, 100.0), (90, 100.0)] {
        let frame = Frame::new(index, index, 60);
        let value = frame.animate(&animation);
        assert_eq!(value.rotate.origin, Some((x, 0.0)));
        let sampled = frame.animate_runtime(AnimateRuntimeInput {
            on_second: 0.0,
            from,
            to,
            animation_runtime: &runtime,
        });
        assert_eq!(sampled, value);
    }
    assert_eq!(Frame::new(60, 60, 60).animate_loop(&animation), from);
}

#[test]
fn spring_rotation_keeps_its_origin_through_the_crossing_and_hold() {
    let spring = Easing::Spring {
        mass: 1.0,
        stiffness: 190.0,
        damping: 14.0,
    };
    let runtime = AnimationRuntime::new(3.0, &spring);
    let origin = Some((960.0, 540.0));
    let from = Transform::rotate(Rotate { angle: 0.0, origin });
    let to = Transform::rotate(90.0);
    let animation = timeline!(at 0.0 => 3.0, animate from => to, spring);
    // The spring crosses 1 at frame 90 and settles between frames 155 and 156.
    assert_eq!(runtime.solve(&1.5), 1.0);
    assert!((155.0..156.0).contains(&(runtime.get_duration() * 60.0)));
    for index in 0..180 {
        let frame = Frame::new(index, index, 60);
        let expected = Transform::rotate(Rotate {
            angle: 90.0 * f64::from(runtime.solve(&frame.seconds())),
            origin,
        });
        assert_eq!(frame.animate(&animation), expected, "frame {index}");
        assert_eq!(frame.animate_loop(&animation), expected, "frame {index}");
        let rotation = frame.animate_runtime(AnimateRuntimeInput {
            on_second: 0.0,
            from,
            to,
            animation_runtime: &runtime,
        });
        assert_eq!(rotation, expected, "frame {index}");
    }

    let held = Frame::new(179, 179, 60).animate(&animation);
    let next = Frame::new(180, 180, 60);
    assert_eq!(next.animate_loop(&animation), from);
    assert_eq!(next.animate(&animation), held);
    let with_gap = timeline!(
        at 0.0 => 3.0, animate from => to, spring,
        at 4.0 => 5.0, animate from => to, Easing::Linear,
    );
    assert_eq!(next.animate(&with_gap), held);
    assert_eq!(Frame::new(240, 240, 60).animate(&with_gap), from);
}

#[test]
fn a_delayed_rotation_has_its_pivot_before_it_starts() {
    let from = Transform::rotate(90.0);
    let origin = Some((12.0, 12.0));
    let to = Transform::rotate(Rotate {
        angle: 180.0,
        origin,
    });
    let held = Transform::rotate(Rotate {
        angle: 90.0,
        origin,
    });
    let animation = timeline!(at 1.0 => 2.0, animate from => to, Easing::Linear);
    for index in [0, 29, 30] {
        let frame = Frame::new(index, index, 30);
        assert_eq!(frame.animate(&animation), held);
        assert_eq!(
            frame.animate_runtime(AnimateRuntimeInput {
                on_second: 1.0,
                from,
                to,
                animation_runtime: &AnimationRuntime::new(1.0, &Easing::Linear),
            }),
            held
        );
    }

    let cut = timeline!(at 1.0, duration 0.0, animate from => to, Easing::Linear);
    assert_eq!(Frame::new(29, 29, 30).animate(&cut), from);
    assert_eq!(Frame::new(30, 30, 30).animate(&cut), to);
}

#[test]
fn a_delayed_spring_starts_at_zero_elapsed_time() {
    let spring = Easing::Spring {
        mass: 1.0,
        stiffness: 1e12,
        damping: 2e6,
    };
    let runtime = AnimationRuntime::new(1.0, &spring);
    // At this offset, adding the positive settle time rounds back to the start.
    let start = 1000.0;
    assert_eq!(start + runtime.get_duration(), start);
    let animation = timeline!(at start => 1001.0, animate 0.0_f32 => 1.0, spring);
    let open = timeline!(at start, animate 0.0_f32 => 1.0, spring);
    let timed =
        timeline!(at start, duration runtime.get_duration(), animate 0.0_f32 => 1.0, spring);
    for (index, expected) in [(59_999, 0.0), (60_000, 0.0), (60_001, 1.0)] {
        let frame = Frame::new(index, index, 60);
        for timeline in [&animation, &open, &timed] {
            assert_eq!(frame.animate(timeline), expected, "frame {index}");
        }
        assert_eq!(
            frame.animate_runtime(AnimateRuntimeInput {
                on_second: start,
                from: 0.0_f32,
                to: 1.0,
                animation_runtime: &runtime,
            }),
            expected
        );
    }
    assert_eq!(open.total_duration, start.next_up());
    assert_eq!(timed.total_duration, open.total_duration);
    let instant = timeline!(at start, duration 0.0, animate 0.0_f32 => 1.0, spring);
    assert_eq!(instant.total_duration, start);
    assert_eq!(Frame::new(60_000, 60_000, 60).animate(&instant), 1.0);
}

#[test]
fn exact_progress_preserves_both_scalar_values_and_transform_metadata() {
    // 0.9 - 0.7 rounds below 0.2, even though this is exactly the end frame.
    let linear = AnimationRuntime::new(0.2, &Easing::Linear);
    let value = Frame::new(54, 54, 60).animate_runtime(AnimateRuntimeInput {
        on_second: 0.7,
        from: 1e30_f32,
        to: 1.0,
        animation_runtime: &linear,
    });
    assert_eq!(value, 1.0);

    let origin = Some((10.0, -20.0));
    let from = Transform::rotate(45.0);
    let to = Transform::rotate(Rotate {
        angle: 90.0,
        origin,
    });
    let animation = timeline!(at 0.0 => 1.0, animate from => to, Easing::Linear);
    let start = Frame::new(0, 0, 60).animate(&animation);
    assert_eq!(start.rotate.origin, origin);
    assert_eq!(start.rotate.angle, 45.0);

    let large = Transform::rotate(Rotate {
        angle: 1e30,
        origin,
    });
    let small = Transform::rotate(1.0);
    let end = large.apply_progress(&small, 1.0);
    assert_eq!(end.rotate.origin, origin);
    assert_eq!(end.rotate.angle, 1.0);
    assert_eq!(1e30_f64.apply_progress(&1.0, 1.0), 1.0);
    assert_eq!(f32::MAX.apply_progress(&-f32::MAX, 0.0), f32::MAX);
    assert_eq!(
        (1e20_f32, -1e20).apply_progress(&(1.0, 2.0), 1.0),
        (1.0, 2.0)
    );
}

#[test]
fn a_spring_at_rest_returns_the_exact_target_before_its_scheduled_end() {
    // Computing from + (to - from) loses the 1.0 here, even at progress 1.
    let spring = Easing::Spring {
        mass: 1.0,
        stiffness: 100.0,
        damping: 20.0,
    };
    let animation = timeline!(at 0.0 => 10.0, animate 1e10_f32 => 1.0, spring);
    let runtime = AnimationRuntime::new(10.0, &spring);
    let mut frame = Frame::new(0, 0, 1000);
    // This critically damped curve first rounds to 1 before the conservative bound.
    for index in 2049..=2100 {
        frame.index = index;
        assert_eq!(frame.animate(&animation), 1.0);
        assert_eq!(
            frame.animate_runtime(AnimateRuntimeInput {
                on_second: 0.0,
                from: 1e10_f32,
                to: 1.0,
                animation_runtime: &runtime,
            }),
            1.0
        );
    }
}

fn runtime_position(frame: &Frame, start: f32, runtime: &AnimationRuntime) -> f32 {
    frame.animate_runtime(AnimateRuntimeInput {
        on_second: start,
        from: 0.0_f32,
        to: 100.0,
        animation_runtime: runtime,
    })
}

#[test]
fn a_delayed_runtime_ends_on_the_authored_frame() {
    // 0.1 + 0.6 is above 0.7 in f32. The cut spring would still be at 58.
    let runtime = AnimationRuntime::new(0.6, &SLOW);
    let timed = timeline!(at 0.1, duration 0.6, animate 0.0_f32 => 100.0, SLOW);
    for index in [20, 21, 22] {
        let frame = Frame::new(index, index, 30);
        assert_eq!(
            runtime_position(&frame, 0.1, &runtime),
            frame.animate(&timed),
            "frame {index}"
        );
    }
    assert_eq!(Frame::new(21, 21, 30).animate(&timed), 100.0);

    // A negative start is authored in decimals too.
    let runtime = AnimationRuntime::new(0.7, &SLOW);
    assert_eq!(
        runtime_position(&Frame::new(0, 0, 30), -0.7, &runtime),
        100.0
    );
}

#[test]
fn a_keyframe_plays_until_its_explicit_end() {
    let frame = Frame::new(27, 27, 30);
    let start = 0.4;
    let end = frame.seconds().next_up();
    // Reconstructing the end from the duration would finish one frame early.
    assert_eq!(start + (end - start), frame.seconds());
    let explicit = timeline!(at start => end, animate 0.0_f32 => 100.0, SLOW);
    let runtime = AnimationRuntime::new(2.0, &SLOW);
    assert_eq!(
        frame.animate(&explicit),
        runtime_position(&frame, start, &runtime)
    );
    assert_ne!(frame.animate(&explicit), 100.0);
}

#[test]
fn delayed_loops_with_a_duration_restart_on_their_frame() {
    // The start, the duration and their sum are all rounded: 0.1 + 0.6 is above 0.7 in f32.
    for fps in [24, 25, 30, 60, 120] {
        for start in 0..=30 {
            for length in 1..=30 {
                let animation = timeline!(
                    at start as f32 / 10.0, duration length as f32 / 10.0,
                    animate 1.0_f32 => 2.0, Easing::Linear
                );
                // Ten cycles always take a whole number of frames.
                let index = (start + length) * fps;
                for frame in [index, 12 * index] {
                    assert_eq!(
                        Frame::new(frame, frame, fps).animate_loop(&animation),
                        1.0,
                        "fps={fps} start={start} length={length} frame={frame}"
                    );
                }
            }
        }
    }
}

#[test]
fn loops_follow_exact_time_for_two_hours() {
    for rate in [3, 23, 24, 25, 30, 59, 60, 120, 144, 240, 480, 1000] {
        for length in (1..=2000).chain([2100, 4350, 11_778, 15_124, 28_700]) {
            let end = length as f32 / rate as f32;
            let animation = timeline!(at 0.0 => end, animate 0.0_f32 => 1.0, Easing::Linear);
            for fps in FRAME_RATES {
                // `rate` cycles take `ticks` frames. Phases are in 1 / rate of a frame.
                let ticks = length * fps;
                let two_hours = 7200 * fps;
                let last_restart = two_hours / ticks * ticks;
                for index in [
                    1,
                    5,
                    36,
                    ticks - 1,
                    ticks,
                    ticks + 1,
                    last_restart,
                    two_hours,
                ] {
                    if index > two_hours {
                        continue;
                    }
                    // A ramp jumps from 1 to 0 at the restart. Compare its value
                    // directly so a sample just before the end cannot wrap early.
                    let expected = (index * rate % ticks) as f64 / ticks as f64;
                    let actual = Frame::new(index, index, fps).animate_loop(&animation);
                    assert!(
                        (f64::from(actual) - expected).abs() < 2e-7,
                        "fps={fps} period={length}/{rate} frame={index}: {actual} != {expected}"
                    );
                }
            }
        }
    }
}

#[test]
fn empty_and_instant_transitions_have_no_loop_period() {
    let empty = KeyFramesAnimation::<f32>::new(vec![]);
    let instant = timeline!(at 0.0, duration 0.0, animate 1.0_f32 => 2.0, Easing::Linear);
    let frame = Frame::new(0, 0, 60);
    assert_eq!(frame.animate_loop(&empty), 0.0);
    assert_eq!(frame.animate_loop(&instant), 2.0);
    assert_eq!(
        frame.animate_runtime(AnimateRuntimeInput {
            on_second: 0.0,
            from: 1.0,
            to: 2.0,
            animation_runtime: &AnimationRuntime::new(0.0, &Easing::Linear),
        }),
        2.0
    );
}

#[test]
fn implicit_ends_cut_oscillation_and_explicit_ends_hold_a_settled_spring() {
    let oscillate = Easing::Spring {
        mass: 1.0,
        stiffness: 100.0,
        damping: -0.0,
    };
    let open = timeline!(at 0.5, animate 0.0_f32 => 1.0, oscillate);
    let cut = timeline!(
        at 0.5, animate 0.0_f32 => 1.0, oscillate,
        at 1.0 => 2.0, animate 2.0 => 3.0, Easing::Linear,
    );
    assert_eq!(open.total_duration, f32::MAX);
    for index in [0, 31, 59, 60, 120, 36_001] {
        let frame = Frame::new(index, index, 60);
        assert_eq!(frame.animate_loop(&open), frame.animate(&open));
        if index < 60 {
            assert_eq!(frame.animate(&cut), frame.animate(&open));
        }
    }
    assert_eq!(Frame::new(60, 60, 60).animate(&cut), 2.0);
    assert_eq!(Frame::new(120, 120, 60).animate_loop(&cut), 0.0);

    let spring = Easing::Spring {
        mass: 1.0,
        stiffness: 180.0,
        damping: 20.0,
    };
    let held = timeline!(at 0.5, duration 4.0, animate 0.0_f32 => 1.0, spring);
    assert_eq!(held.total_duration, 4.5);
    assert_eq!(Frame::new(269, 269, 60).animate_loop(&held), 1.0);
    assert_eq!(Frame::new(270, 270, 60).animate_loop(&held), 0.0);
}

#[test]
fn a_slow_spring_cannot_hide_a_later_tween() {
    let animation = timeline!(
        at 0.0 => 30.0, animate 0.0_f32 => 1000.0, SLOW,
        at 20.0 => 21.0, animate 10.0 => 20.0, Easing::Linear,
    );
    let spring = timeline!(at 0.0 => 30.0, animate 0.0_f32 => 1000.0, SLOW);
    for index in 1200..1260 {
        let frame = Frame::new(index, index, 60);
        assert_abs_diff_eq!(
            frame.animate(&animation),
            10.0 + (index - 1200) as f32 / 6.0,
            epsilon = 2e-5
        );
        assert_eq!(frame.animate_loop(&animation), frame.animate(&animation));
    }
    for index in [1199, 1260, 1799, 1800] {
        let frame = Frame::new(index, index, 60);
        assert_eq!(frame.animate(&animation), frame.animate(&spring));
    }
}

#[test]
fn nested_tweens_use_the_outer_end_and_resume_on_the_original_clock() {
    let animation = timeline!(
        at 1.0 => 2.0, animate 50.0_f32 => 100.0, Easing::Linear,
        at 0.0 => 5.0, animate 0.0 => 5.0, Easing::Linear,
    );
    assert_eq!(animation.total_duration, 5.0);
    assert_eq!(animation.final_value, 5.0);
    for (index, value) in [
        (0, 0.0),
        (2, 50.0),
        (3, 75.0),
        (4, 2.0),
        (9, 4.5),
        (10, 0.0),
    ] {
        assert_eq!(Frame::new(index, index, 2).animate_loop(&animation), value);
    }
}

#[test]
fn negative_damping_is_undamped() {
    let undamped = SpringRuntime::new(1.0, 100.0, 0.0);
    for damping in [-0.0, -0.5, -20.0, -40.0] {
        let spring = SpringRuntime::new(1.0, 100.0, damping);
        assert_eq!(spring.get_duration(), f32::INFINITY);
        for seconds in [0.0, 0.1, 1.0, 1e6] {
            assert_eq!(
                spring.solve(&seconds),
                undamped.solve(&seconds),
                "{damping} at {seconds}"
            );
        }
    }
}

// Encode the tween number and its elapsed ticks in the value. Resolve each
// point independently of the runtime's sorting and gap filling.
fn reference_value(ranges: &[(usize, usize); 3], time: f32) -> f32 {
    let intervals = ranges.iter().copied().enumerate();
    if let Some((i, (start, _))) = intervals
        .clone()
        .filter(|(_, (start, end))| *start as f32 <= time && time < *end as f32)
        .max_by_key(|(_, (start, _))| *start)
    {
        return (10 * i) as f32 + time - start as f32;
    }
    if let Some((i, (start, end))) = intervals
        .clone()
        .filter(|(_, (_, end))| *end as f32 <= time)
        .max_by_key(|(_, (start, end))| (*end, *start))
    {
        return (10 * i + end - start) as f32;
    }
    let first = intervals.min_by_key(|(_, (start, _))| *start).unwrap().0;
    (10 * first) as f32
}

fn check_schedule(ranges: [(usize, usize); 3], frame: &mut Frame) {
    let animation = KeyFramesAnimation::new(
        ranges
            .iter()
            .enumerate()
            .map(|(i, &(start, end))| KeyFrame {
                start: start as f32,
                end: Some(end as f32),
                to: (10 * i + end - start) as f32,
                from: (10 * i) as f32,
                easing: &Easing::Linear,
            })
            .collect(),
    );
    let period = ranges.iter().map(|range| range.1).max().unwrap();
    assert_eq!(animation.total_duration, period as f32);
    for index in 0..=2 * period {
        frame.index = index;
        let time = frame.seconds();
        let expected = reference_value(&ranges, time);
        assert_eq!(frame.animate(&animation), expected, "{ranges:?} at {time}");
        if index < 2 * period {
            frame.index += 2 * period;
            assert_eq!(
                frame.animate_loop(&animation),
                expected,
                "{ranges:?} at {time}"
            );
        }
    }
}

#[test]
fn all_three_tween_schedules_on_an_eight_tick_grid() {
    let intervals: Vec<_> = (0..8)
        .flat_map(|a| (a + 1..=8).map(move |b| (a, b)))
        .collect();
    let mut frame = Frame::new(0, 0, 2);
    for &a in &intervals {
        for &b in &intervals {
            for &c in &intervals {
                check_schedule([a, b, c], &mut frame);
            }
        }
    }
}

#[test]
fn extreme_spring_inputs_do_not_overflow() {
    let values = [
        f32::from_bits(1),
        f32::MIN_POSITIVE,
        1e-20,
        1.0,
        1e20,
        f32::MAX,
    ];
    for mass in values {
        for stiffness in values {
            for damping in values {
                let spring = SpringRuntime::new(mass, stiffness, damping);
                let duration = spring.get_duration();
                assert!(duration > 0.0);
                assert_eq!(spring.solve(&0.0), 0.0);
                for t in values {
                    assert!(spring.solve(&t).is_finite(), "{spring:?} at {t}");
                }
                assert_eq!(spring.solve(&duration), 1.0, "{spring:?} at {duration}");
            }
        }
    }
    for bad in [-1.0, 0.0, f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        for spring in [
            SpringRuntime::new(bad, 1.0, 1.0),
            SpringRuntime::new(1.0, bad, 1.0),
        ] {
            assert_eq!(spring.get_duration(), 0.0);
            assert_eq!(spring.solve(&0.0), 1.0);
        }
    }
    for damping in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        let spring = SpringRuntime::new(1.0, 100.0, damping);
        assert_eq!(spring.get_duration(), 0.0);
        assert_eq!(spring.solve(&0.0), 1.0);
    }
}

fn check_springs(count: usize, samples: usize) {
    let mut rng = StdRng::seed_from_u64(362);
    for i in 0..count {
        let mass = 10.0_f32.powf(rng.random_range(-6.0..6.0));
        let stiffness = 10.0_f32.powf(rng.random_range(-8.0..8.0));
        let critical = 2.0 * (mass * stiffness).sqrt();
        let damping = match i % 5 {
            0 => critical.next_down(),
            1 => critical.next_up(),
            2 => critical * 10.0_f32.powf(rng.random_range(-6.0..2.0)),
            _ => critical * rng.random_range(0.001..1.0),
        };
        let spring = SpringRuntime::new(mass, stiffness, damping);
        let duration = spring.get_duration();
        assert!(duration.is_finite() && duration > 0.0);
        let omega = (f64::from(stiffness) / f64::from(mass)).sqrt();
        let ratio = (f64::from(damping) / (2.0 * f64::from(mass) * omega)).min(1.0);
        // Independent phase-shift form of the unit step response during motion.
        let t = (rng.random_range(0.0..12.0) / omega) as f32;
        let x = omega * f64::from(t);
        let phase = ratio.acos();
        let displacement = if phase < 1e-6 {
            1.0 + x
        } else {
            (x * phase.sin() + phase).sin() / phase.sin()
        };
        let expected = 1.0 - displacement * (-ratio * x).exp();
        assert_abs_diff_eq!(spring.solve(&t), expected as f32, epsilon = 2e-7);
        // Guard against passing the rest check just by picking a very large duration.
        assert!((17.32..=20.501).contains(&(omega * ratio * f64::from(duration))));
        for step in 0..samples {
            let t = duration * (1.0 + step as f32 / samples as f32);
            assert_eq!(
                spring.solve(&t),
                1.0,
                "case {i}: {mass} {stiffness} {damping} at {t}"
            );
        }
    }
}

#[test]
fn spring_motion_and_rest_corpus() {
    check_springs(10_000, 20);
}

#[test]
#[ignore = "large sweep: cargo test -p fframes --release --test animation -- --ignored"]
fn spring_motion_and_rest_stress() {
    check_springs(10_000_000, 200);
}

#[test]
fn pixel_spring_keeps_late_bounces_and_shortens_only_the_natural_end() {
    const SPRING: Easing = Easing::Spring {
        mass: 1.0,
        stiffness: 2.0,
        damping: 1.2,
    };
    let pixels = timeline!(at 0.0, animate 0_i64 => 1000, SPRING);
    let subpixels = timeline!(at 0.0, animate 0_f64 => 1000., SPRING);
    assert_abs_diff_eq!(pixels.total_duration, 12.834, epsilon = 0.002);
    assert_abs_diff_eq!(subpixels.total_duration, 30.202, epsilon = 0.002);
    let frame = |n| Frame::new(n, n, 60);
    assert_eq!(frame(442).animate(&pixels), 1012);
    for n in 0..2400 {
        let expected = frame(n).animate(&subpixels).round() as i64;
        assert_eq!(frame(n).animate(&pixels), expected, "frame {n}");
    }
    // The new cycle starts as soon as the guarantee is reached.
    let restart = (pixels.total_duration * 60.).ceil() as usize;
    assert_eq!(frame(restart - 1).animate_loop(&pixels), 1000);
    assert_eq!(frame(restart).animate_loop(&pixels), 0);

    let cut = timeline!(at 0.0 => 2.0, animate 0_i32 => 1000, SPRING);
    let hold = timeline!(at 0.0 => 20.0, animate 0_i32 => 1000, SPRING);
    assert_eq!(frame(120).animate(&cut), 1000);
    assert_eq!(hold.total_duration, 20.);
    assert_eq!(frame(960).animate_loop(&hold), 1000);
    assert_eq!(frame(1200).animate_loop(&hold), 0);
}

#[test]
fn integer_linear_motion_rounds_half_pixels_toward_the_higher_coordinate() {
    let right = timeline!(at 0.0 => 1.0, animate 0_i32 => 15, Easing::Linear);
    let left = timeline!(at 0.0 => 1.0, animate 0_i64 => -15, Easing::Linear);
    for i in 0..=30 {
        let frame = Frame::new(i, 500 + i, 30);
        assert_eq!(frame.animate(&right), i.div_ceil(2) as i32, "frame {i}");
        assert_eq!(frame.animate(&left), -(i as i64 / 2), "frame {i}");
    }

    // The moving square in Hello World travels 550 pixels over 120 frames.
    let square = timeline!(at 2.0 => 6.0, animate 600_i64 => 1150, Easing::Linear);
    for (i, x) in [(138, 958), (78, 683), (126, 903), (114, 848)] {
        assert_eq!(Frame::new(i, i, 30).animate(&square), x);
        assert_eq!(
            Frame::new(180 * 100_000 + i, i, 30).animate_loop(&square),
            x
        );
    }
}

#[test]
fn reversing_a_linear_move_visits_the_same_pixels_in_reverse_order() {
    let forward = timeline!(at 2.0 => 6.0, animate 600_i32 => 1150, Easing::Linear);
    let backward = timeline!(at 2.0 => 6.0, animate 1150_i32 => 600, Easing::Linear);
    for step in 0..=120 {
        let a = Frame::new(60 + step, 500 + step, 30);
        let b = Frame::new(180 - step, 900 - step, 30);
        assert_eq!(a.animate(&forward), b.animate(&backward), "step {step}");
    }
}

#[test]
fn a_late_linear_move_keeps_a_constant_pixel_step() {
    let slide = timeline!(at 3600.0 => 3600.5, animate 0_i64 => 3840, Easing::Linear);
    for i in 0..=15 {
        let frame = Frame::new(108_000 + i, 108_000 + i, 30);
        assert_eq!(frame.animate(&slide), 256 * i as i64);
    }
}

#[test]
fn linear_frame_fractions_preserve_the_full_integer_range() {
    let ascending = timeline!(at -1.0 => 2.0, animate i64::MIN => i64::MAX, Easing::Linear);
    let descending = timeline!(at -1.0 => 2.0, animate i64::MAX => i64::MIN, Easing::Linear);
    let first = Frame::new(0, 0, 30);
    assert_eq!(first.animate(&ascending), -3_074_457_345_618_258_603);
    assert_eq!(first.animate(&descending), 3_074_457_345_618_258_602);
}

#[test]
fn fractional_timing_keeps_subframe_progress() {
    let just_later = timeline!(at 0.0 => 1.0_f32.next_up(), animate 0_i32 => 15, Easing::Linear);
    assert_eq!(Frame::new(17, 17, 30).animate(&just_later), 8);

    // A 37.5-frame loop starts its second cycle midway between two frames.
    let half_frame = timeline!(
        at 0.0 => 1.0, animate 0_i32 => 120, Easing::Linear,
        at 1.0 => 1.25, animate 120 => 0, Easing::Linear,
    );
    assert_eq!(Frame::new(38, 38, 30).animate_loop(&half_frame), 2);
}

#[test]
fn a_fractional_phase_can_round_to_the_same_seconds_as_a_whole_frame() {
    let end = 1751.0_f32 / 1170.0;
    let slide = timeline!(
        at 0.0 => 1.0, animate 0_i32 => 15, Easing::Linear,
        at 1.0 => end, animate 15 => 0, Easing::Linear,
    );
    // After 39 cycles the local phase is just short of frame 17.
    // Its f32 timestamp alone cannot distinguish it from the half-pixel tie.
    assert_eq!(Frame::new(17, 17, 30).animate_loop(&slide), 9);
    assert_eq!(Frame::new(1768, 1768, 30).animate_loop(&slide), 8);
}

#[test]
fn whole_frame_phases_repeat_even_when_the_period_is_fractional() {
    // Both the source-rate and binary loops eventually return to a whole frame.
    for (end, next) in [(1.25, 75), (4097.0 / 4096.0, 61_455)] {
        let slide = timeline!(
            at 0.0 => 1.0, animate 0_i32 => 15, Easing::Linear,
            at 1.0 => end, animate 15 => 0, Easing::Linear,
        );
        for i in [17, next + 17] {
            assert_eq!(Frame::new(i, i, 30).animate_loop(&slide), 9, "frame {i}");
        }
    }
}

#[test]
fn integer_interpolation_rounds_the_coordinate_and_preserves_large_indices() {
    assert_eq!(0_i64.apply_progress(&1, 0.5), 1);
    assert_eq!(1_i64.apply_progress(&0, 0.5), 1);
    assert_eq!((-2_i32).apply_progress(&-1, 0.5), -1);
    assert_eq!(0_i64.apply_progress(&10, 1.25), 13);
    assert_eq!(i64::MIN.apply_progress(&i64::MAX, 0.5), 0);
    assert_eq!(i64::MAX.apply_progress(&i64::MIN, 0.5), 0);
    assert_eq!(i64::MAX.apply_progress(&(i64::MAX - 2), 0.5), i64::MAX - 1);
    assert_eq!(
        i64::MIN.apply_progress(&i64::MAX, f32::from_bits(1)),
        i64::MIN
    );
    assert_eq!(i64::MIN.apply_progress(&i64::MAX, f32::MAX), i64::MAX);
    assert_eq!(i32::MAX.apply_progress(&i32::MIN, 1.5), i32::MIN);
    let no_damping = SpringRuntime::new(1., 2., 0.);
    assert_eq!(8_i64.spring_duration(&8, &no_damping), 0.);
    assert_eq!(8_i64.spring_duration(&9, &no_damping), f32::INFINITY);
}

#[test]
fn whole_pixels_work_in_cached_svg_animations() {
    let frame = Frame::new(8, 8, 60);
    let _dot = fframes::svgr!(
        <circle cx={frame.animate(&timeline!(at 0.0, animate -100_i64 => 200, SLOW))}
                cy={frame.animate(&timeline!(at 0.0, animate 0 => 100, SLOW))} r="2"/>
    );
}

#[test]
fn integer_settle_bound_holds_for_raw_samples_in_both_directions() {
    let mut rng = StdRng::seed_from_u64(366);
    for i in 0..10000 {
        let mass = 10f32.powf(rng.random_range(-6.0..6.0));
        let stiffness = 10f32.powf(rng.random_range(-6.0..6.0));
        let critical = 2. * (mass * stiffness).sqrt();
        let damping = match i % 4 {
            0 => critical.next_down(),
            1 => critical.next_up(),
            _ => critical * rng.random_range(0.00001..2.),
        };
        let spring = SpringRuntime::new(mass, stiffness, damping);
        let a = i64::MIN;
        let b = match i % 7 {
            0 => a + 1,
            1 => a + 2,
            2 => i64::MAX,
            3 => a + rng.random_range(1..10_000_000),
            _ => a + rng.random_range(1..10_000),
        };
        let rest = a.spring_duration(&b, &spring);
        assert!(rest > 0. && rest <= spring.get_duration());
        for j in 0..64 {
            // Inspect the unrestricted motion, independent of timeline holds.
            let t = rest * (1. + j as f32 / 64.);
            let progress = spring.solve(&t);
            assert_eq!(a.apply_progress(&b, progress), b);
            assert_eq!(b.apply_progress(&a, progress), a);
        }
    }
}

#[test]
fn a_large_start_time_cannot_round_a_pixel_spring_end_back_into_motion() {
    // Adjacent timestamps here are two seconds apart. The 2.55 s bound
    // would round down to 2 s, when the spring is still two pixels away.
    let start = 16_777_216.0_f32;
    let slide = timeline!(at start, animate 0_i64 => 1000, Easing::Spring {
        mass: 1., stiffness: 109., damping: 6.
    });
    assert_eq!(slide.total_duration, start + 4.);
    let frame = Frame::new(16_777_218, 16_777_218, 1);
    assert_eq!(frame.animate(&slide), 998);
}
