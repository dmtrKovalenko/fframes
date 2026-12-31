#![cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]

use fframes::{
    AudioMap, CpuFrameRenderer, Duration, FFramesContext, Frame, Overlap, Previewer, RenderOptions,
    Scene, Scenes, Svgr, Video, svgr,
};

/// Draws a white pixel at `x = 8 * scene index + scene frame`.
#[derive(Debug)]
struct Shot;

impl Scene for Shot {
    fn duration(&self) -> Duration<'_> {
        Duration::Frames(8)
    }
    fn overlap(&self) -> Overlap {
        Overlap::Next(1.0)
    }
    fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> Svgr<'_> {
        let x = frame.scene_info(ctx).unwrap().index * 8 + frame.index;
        svgr!(<rect x={x} width="1" height="1" fill="#fff" />)
    }
}

struct Film;

impl Video for Film {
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
        Scenes::from(vec![&Shot as &dyn Scene, &Shot])
    }
    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        assert!(frame.scene_info(ctx).is_none());
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="16" height="2">
            {ctx.render_scenes(&frame)}
        </svg>)
    }
}

#[test]
fn overlapping_uses_of_one_scene_have_their_own_info() {
    let mut preview = Previewer::new(&Film, &RenderOptions::default()).unwrap();
    let image = preview
        .render(2, &mut CpuFrameRenderer::default())
        .unwrap()
        .into_image();
    let dots: Vec<u32> = image
        .enumerate_pixels()
        .filter(|(_, _, pixel)| pixel[0] == 255)
        .map(|(x, _, _)| x)
        .collect();
    assert_eq!(dots, [2, 10]);
}
