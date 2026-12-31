use fframes::{Frame, FrameSequence};

fn index(sequence: &FrameSequence, i: usize) -> Option<usize> {
    sequence.frame(&Frame::new(i, i, 25)).map(|f| f.index)
}

#[test]
fn the_parent_or_the_source_can_end_first() {
    let once = FrameSequence::new(5..15, 10..15).rate(3, 2);
    assert_eq!(index(&once, 4), None);
    assert_eq!(index(&once, 5), Some(10));
    assert_eq!(index(&once, 8), Some(14));
    assert_eq!(index(&once, 9), None);

    let slow = FrameSequence::new(5..9, 10..15).rate(1, 2);
    assert_eq!(index(&slow, 6), Some(10));
    assert_eq!(index(&slow, 7), Some(11));
    assert_eq!(index(&slow, 9), None);
}

#[test]
fn loops_keep_their_phase_and_never_sample_the_exclusive_end() {
    let second = FrameSequence::new(0..90_000, 0..25).looping();
    for i in [24, 25, 26, 89_999, 90_000] {
        assert_eq!(index(&second, i), (i < 90_000).then_some(i % 25));
    }

    // Five source frames take 10/3 parent frames. Three loops take exactly ten.
    let sequence = FrameSequence::new(5..16, 10..15).rate(3, 2).looping();
    for (i, expected) in (5..).zip([10, 11, 13, 14, 11, 12, 14, 10, 12, 13, 10]) {
        assert_eq!(index(&sequence, i), Some(expected), "parent frame {i}");
    }
    assert_eq!(index(&sequence, 16), None);
}

#[test]
fn nested_sequences_use_the_current_local_frame() {
    let global = Frame::new(108, 108, 25);
    let scene = Frame::clone_with_scene_offset(&global, 100);
    let outer = FrameSequence::new(5..15, 10..20).rate(1, 2);
    let inner = FrameSequence::new(10..13, 200..208).rate(2, 1);
    let parent = outer.frame(&scene).unwrap();
    let child = inner.frame(&parent).unwrap();
    assert_eq!((scene.index, parent.index, child.index), (8, 11, 202));
    assert_eq!(child.seconds(), 202.0 / 25.0);
    assert_eq!(child.global_index, 108);
    assert_eq!(child.into_global().index, 108);
}

#[test]
fn empty_ranges_and_zero_rates_never_draw() {
    let reversed = std::ops::Range { start: 4, end: 2 };
    for sequence in [
        FrameSequence::new(1..1, 0..2),
        FrameSequence::new(0..2, 4..4),
        FrameSequence::new(0..2, reversed),
        FrameSequence::new(0..2, 0..2).rate(0, 1),
        FrameSequence::new(0..2, 0..2).rate(1, 0),
    ] {
        assert_eq!(index(&sequence.looping(), 1), None);
    }
}

#[test]
fn large_offsets_are_reduced_before_narrowing() {
    let max = usize::MAX;
    let sequence = FrameSequence::new(0..max, max - 11..max).rate(max, 1);
    assert_eq!(index(&sequence, max - 1), None);
    let remainder = ((max - 1) % 11) * (max % 11) % 11;
    assert_eq!(
        index(&sequence.looping(), max - 1),
        Some(max - 11 + remainder)
    );
}

#[cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]
#[test]
fn a_reused_scene_keeps_its_drawings_in_sync_when_scrubbing() {
    use fframes::{
        AudioMap, CpuFrameRenderer, Duration, FFramesContext, Previewer, RenderOptions, Scene,
        Scenes, Svgr, Video, animation::Easing, svgr, timeline,
    };

    #[derive(Debug)]
    struct Shot;
    impl Scene for Shot {
        fn duration(&self) -> Duration<'_> {
            Duration::Frames(12)
        }

        fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> Svgr<'_> {
            const BADGE: FrameSequence = FrameSequence::new(1..9, 2..6).rate(3, 2).looping();
            let Some(local) = BADGE.frame(&frame) else {
                return Svgr::empty();
            };
            assert_eq!(
                local.scene_info(ctx).unwrap().index,
                frame.global_index / 12
            );
            assert!(local.clone().into_global().scene_info(ctx).is_none());
            let slide = timeline!(at 0.0 => 1.0, animate 8_i32 => 0, Easing::Linear);
            svgr!(<g fill="#fff">
                <rect x={local.index} y="0" width="1" height="1" />
                <rect x={local.animate(&slide)} y="1" width="1" height="1" />
                <rect x={local.global_index} y="2" width="1" height="1" />
            </g>)
        }
    }

    struct Film;
    impl Video for Film {
        const FPS: usize = 8;
        const WIDTH: usize = 24;
        const HEIGHT: usize = 4;
        fn duration(&self) -> Duration<'_> {
            Duration::Auto
        }
        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }
        fn define_scenes(&self) -> Scenes<'_> {
            Scenes::from(vec![&Shot as &dyn Scene, &Shot])
        }
        fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
            svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="24" height="4">
                {ctx.render_scenes(&frame)}
            </svg>)
        }
    }

    let mut preview = Previewer::new(&Film, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    for (i, local) in [
        (15, Some(5)),
        (16, Some(2)),
        (1, Some(2)),
        (12, None),
        (20, Some(4)),
        (21, None),
        (13, Some(2)),
        (8, Some(4)),
        (7, Some(3)),
        (6, Some(5)),
        (5, Some(4)),
        (15, Some(5)),
    ] {
        let image = preview.render(i, &mut renderer).unwrap().into_image();
        let dots: Vec<_> = image
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[0] == 255)
            .map(|(x, y, _)| (x, y))
            .collect();
        let expected = local.map_or_default(|x| vec![(x, 0), (8 - x, 1), (i as u32, 2)]);
        assert_eq!(dots, expected, "global frame {i}");
    }
}
