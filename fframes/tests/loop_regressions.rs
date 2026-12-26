//! A step makes a one-frame error visible even when the time difference is tiny.

use fframes::{
    Frame,
    animation::{Easing, KeyFramesAnimation},
    timeline,
};

fn step(switch: f32, end: f32) -> KeyFramesAnimation<f32> {
    timeline!(
        at 0.0 => switch, animate 0.0_f32 => 0.0, Easing::Linear,
        at switch => end, animate 1.0 => 1.0, Easing::Linear,
    )
}

#[test]
fn a_two_frame_blink_repeats() {
    let mut frame = Frame::new(0, 0, 60);
    let blink = step(frame.frame_to_second(1), frame.frame_to_second(2));
    for i in 0..3600 {
        frame.index = i;
        assert_eq!(frame.animate_loop(&blink), (i % 2) as f32, "frame {i}");
    }
}

#[test]
fn every_whole_frame_switch_repeats_in_the_second_cycle() {
    for fps in [24, 25, 30, 50, 60, 120] {
        let mut frame = Frame::new(0, 0, fps);
        for length in 2..=2 * fps {
            let end = frame.frame_to_second(length);
            for switch in 1..length {
                let animation = step(frame.frame_to_second(switch), end);
                frame.index = switch;
                assert_eq!(frame.animate_loop(&animation), 1.0);
                frame.index = length + switch;
                assert_eq!(
                    frame.animate_loop(&animation),
                    1.0,
                    "fps={fps} length={length} switch={switch}"
                );
            }
        }
    }
}

#[test]
fn a_fractional_frame_loop_keeps_its_internal_switch() {
    // Five 0.3 s periods span 36 frames at 24 fps. Frame 3 starts the second hold.
    let pulse = step(0.125, 0.3);
    for i in [3, 39, 75, 111] {
        assert_eq!(Frame::new(i, i, 24).animate_loop(&pulse), 1.0, "frame {i}");
    }
}

#[test]
fn an_explicit_end_after_one_second_is_respected() {
    let ramp = timeline!(at 0.0 => 1.0_f32.next_up(), animate 0.0_f32 => 1.0, Easing::Linear);
    let frame = Frame::new(60, 60, 60);
    assert!(frame.seconds() < ramp.total_duration);
    assert_eq!(frame.animate_loop(&ramp), frame.animate(&ramp));
}

#[test]
fn a_duration_and_a_later_explicit_end_have_different_intent() {
    // Adding in f32 collapses these two inputs to the same end time.
    assert_eq!(0.1_f32 + 0.6, 0.7_f32.next_up());
    let relative = timeline!(at 0.1, duration 0.6, animate 0.0_f32 => 1.0, Easing::Linear);
    let explicit = timeline!(at 0.1 => 0.7_f32.next_up(), animate 0.0_f32 => 1.0, Easing::Linear);
    let frame = Frame::new(42, 42, 60);
    assert_eq!(frame.animate_loop(&relative), 0.0);
    assert_eq!(frame.animate_loop(&explicit), frame.animate(&explicit));
}

#[test]
fn a_duration_repeats_the_switch_as_well_as_the_restart() {
    let pulse = timeline!(
        at 0.0, duration 0.1, animate 0.0_f32 => 0.0, Easing::Linear,
        at 0.1, duration 0.6, animate 1.0 => 1.0, Easing::Linear,
    );
    for i in [6, 42, 48, 84, 90] {
        let expected = if i % 42 == 0 { 0.0 } else { 1.0 };
        assert_eq!(
            Frame::new(i, i, 60).animate_loop(&pulse),
            expected,
            "frame {i}"
        );
    }
}

#[test]
fn a_distinct_last_phase_never_becomes_a_restart() {
    let period = 3183.0_f32 / 4096.0;
    let ramp = timeline!(at 0.0 => period, animate 0.0_f32 => 1.0, Easing::Linear);
    // The period is exactly 9549/512 frames. Each sample is one tick before restart.
    for i in [7255, 16804, 26353, 35902] {
        assert_eq!(i * 512 % 9549, 9548);
        assert_eq!(
            Frame::new(i, i, 24).animate_loop(&ramp),
            9548.0 / 9549.0,
            "frame {i}"
        );
    }
}
