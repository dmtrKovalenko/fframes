#![cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]

use fframes::{Frame, FrameSequence};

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

        fn render_frame(&self, frame: Frame, _: &FFramesContext) -> Svgr<'_> {
            const BADGE: FrameSequence = FrameSequence::new(1..9, 2..6).rate(3, 2).looping();
            let Some(local) = BADGE.frame(&frame) else {
                return Svgr::empty();
            };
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
        (12, None),
        (13, Some(2)),
        (15, Some(5)),
        (16, Some(2)),
        (20, Some(4)),
        (21, None),
        (3, Some(5)),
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
