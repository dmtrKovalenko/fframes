use fframes::{Frame, animation::Easing, timeline};

#[test]
fn each_row_can_choose_how_it_ends() {
    let slide = timeline!(
        at 0.0, duration 0.5, animate 0_i32 => 4, Easing::Linear,
        at 1.0, animate 4 => 8, &Easing::Linear,
        at 1.5 => 2.0, animate 8 => 12, Easing::Linear
    );
    for (i, x) in [0, 2, 4, 4, 4, 6, 8, 10, 12].into_iter().enumerate() {
        assert_eq!(Frame::new(i, i, 4).animate(&slide), x);
    }
}

#[test]
fn a_duration_reads_its_start_once() {
    let mut cues = [1.0, 3.0].into_iter();
    let slide = timeline!(
        at cues.next().unwrap(), duration 0.5, animate 0_i32 => 20, Easing::Linear,
    );
    assert_eq!(cues.next(), Some(3.0));
    assert_eq!(slide.total_duration, 1.5);
}
