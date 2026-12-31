#![cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]

use fframes::{
    AudioMap, CpuFrameRenderer, Duration, FFramesContext, Frame, Overlap, Previewer, RenderOptions,
    Scene, Scenes, Svgr, Video, svgr,
};

struct Film<'a>(&'a dyn Scene, &'a dyn Scene);

impl Video for Film<'_> {
    const FPS: usize = 8;
    const WIDTH: usize = 16;
    const HEIGHT: usize = 2;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(8)
    }
    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }
    fn define_scenes(&self) -> Scenes<'_> {
        Scenes::from(vec![self.0, self.1])
    }
    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        assert!(frame.scene_info(ctx).is_none());
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="16" height="2">
            {ctx.render_scenes(&frame)}
        </svg>)
    }
}

fn check_dots(film: &Film<'_>, frames: &[(usize, &[u32])]) {
    let mut preview = Previewer::new(film, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    for &(i, expected) in frames {
        let image = preview.render(i, &mut renderer).unwrap().into_image();
        let dots: Vec<_> = image
            .enumerate_pixels()
            .filter(|(_, _, pixel)| pixel[0] == 255)
            .map(|(x, _, _)| x)
            .collect();
        assert_eq!(dots, expected, "global frame {i}");
    }
}

#[test]
fn overlapping_copies_have_distinct_positions_even_at_the_same_local_frame() {
    #[derive(Debug)]
    struct Shot(usize);
    impl Scene for Shot {
        fn duration(&self) -> Duration<'_> {
            Duration::Frames(self.0)
        }
        fn overlap(&self) -> Overlap {
            Overlap::Next(1.0)
        }
        fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> Svgr<'_> {
            let info = frame.scene_info(ctx).unwrap();
            assert_eq!(info.is_last, info.index == 1);
            let mut copy = frame.clone();
            copy.index = 42;
            assert_eq!(copy.scene_info(ctx).unwrap().index, info.index);
            assert!(frame.clone().into_global().scene_info(ctx).is_none());
            assert!(
                Frame::clone_with_scene_offset(&frame, 0)
                    .scene_info(ctx)
                    .is_none()
            );
            assert_eq!(ctx.get_scene_info(self).unwrap().index, 0);
            let x = info.index * self.0 + frame.index;
            svgr!(<rect x={x} width="1" height="1" fill="#fff" />)
        }
    }
    let shot = Shot(8);
    check_dots(
        &Film(&shot, &shot),
        &[(7, &[7, 15]), (0, &[0, 8]), (2, &[2, 10]), (7, &[7, 15])],
    );
}

#[test]
fn different_zero_sized_scenes_can_share_an_address() {
    #[derive(Debug)]
    struct Page<const LENGTH: usize>;
    impl<const LENGTH: usize> Scene for Page<LENGTH> {
        fn duration(&self) -> Duration<'_> {
            Duration::Frames(LENGTH)
        }
        fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> Svgr<'_> {
            let info = frame.scene_info(ctx).unwrap();
            assert_eq!(info.duration_in_frames, LENGTH);
            let x = info.start_frame + frame.index;
            svgr!(<rect x={x} width="1" height="1" fill="#fff" />)
        }
    }

    #[repr(C)]
    struct Pages(Page<3>, Page<5>);
    let pages = Pages(Page, Page);
    assert!(std::ptr::addr_eq(&raw const pages.0, &raw const pages.1));
    check_dots(
        &Film(&pages.0, &pages.1),
        &[(2, &[2]), (3, &[3]), (7, &[7]), (0, &[0])],
    );
}
