use fframes::{Frame, animation::Easing, timeline};

#[test]
fn a_duration_reads_its_start_once() {
    // A caller's constant must not become a pattern in the macro.
    use std::f32::consts::PI as start;
    let mut cues = [1.0, start].into_iter();
    let slide = timeline!(
        at cues.next().unwrap(), duration 0.5, animate 0_i32 => 20, Easing::Linear,
    );
    assert_eq!(cues.next(), Some(start));
    assert_eq!(slide.total_duration, 1.5);
    assert_eq!(Frame::new(5, 5, 4).animate(&slide), 10);
}

#[test]
fn a_cut_can_be_followed_by_an_open_spring() {
    let stiffness = 100.0;
    let bounce = timeline!(
        at 0.0, duration 0.0, animate 8.0_f32 => 0.0, Easing::Linear,
        at 0.15, animate 0.0 => 10.0, Easing::Spring { mass: 1.0, stiffness, damping: 20.0 },
    );
    assert_eq!(Frame::new(0, 0, 20).animate(&bounce), 0.0);
    assert_eq!(Frame::new(3, 3, 20).animate(&bounce), 0.0);
    assert!(Frame::new(4, 4, 20).animate(&bounce) > 0.0);
    assert_eq!(Frame::new(60, 60, 20).animate(&bounce), 10.0);
}

#[test]
fn each_row_can_choose_how_it_ends() {
    let slide = fframes::timeline!(
        at 0.0, duration 0.5, animate 0_i32 => 4, Easing::Linear,
        at 1.0, animate 4 => 8, Easing::Linear,
        at 1.5 => 2.0, animate 8 => 12, Easing::Linear
    );
    for (i, x) in [0, 2, 4, 4, 4, 6, 8, 10, 12].into_iter().enumerate() {
        assert_eq!(Frame::new(i, i, 4).animate(&slide), x);
    }
}

#[test]
fn mixed_rows_work_in_cached_svg_attributes() {
    for (i, x) in [(3, 7.0), (1, 3.0), (2, 5.0), (4, 9.0)] {
        let frame = Frame::new(i, i, 4);
        let dot = fframes::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="12" height="2">
                <rect x={frame.animate(timeline!(
                    at 0.0 => 0.5, animate 1_i32 => 5, Easing::Linear,
                    at 0.5, duration 0.5, animate 5 => 9, Easing::Linear,
                ))} width="1" height="1"/>
            </svg>
        );
        let tree = dot
            .into_svg_tree(
                &usvgr::Options::default(),
                &mut usvgr::Cache::default(),
                &usvgr::fontdb::Database::new(),
            )
            .unwrap();
        assert_eq!(tree.root().bounding_box().x(), x);
    }
}
