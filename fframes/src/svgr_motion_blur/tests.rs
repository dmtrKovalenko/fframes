use crate::{
    AudioMap, Duration, FFramesContext, Frame, RenderOptions, Svgr, Video,
    cpu::CpuRenderingBackend, render_frame, svgr,
};

struct MovingBar;

impl Video for MovingBar {
    const FPS: usize = 24;
    const WIDTH: usize = 4;
    const HEIGHT: usize = 1;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(1)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, _: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let Some(bar) = ctx.render_svgr_motion_blur(4, 1, 2, |offset| {
            let x = 0.5 + 2.0 * offset;
            let fill = if offset < 0.0 { "red" } else { "blue" };
            svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="4" height="1">
                <rect x={x} width="3" height="1" fill={fill} />
            </svg>)
        }) else {
            return Svgr::empty();
        };
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="4" height="1">
            <image width="4" height="1" href={bar.href()} />
            <rect x="2" width="1" height="1" fill="#00ff00" />
        </svg>)
    }
}

#[test]
fn motion_blur_blends_the_moving_layer_and_keeps_the_overlay_sharp() {
    let pixels = render_frame(
        0,
        &MovingBar,
        CpuRenderingBackend::default(),
        &RenderOptions::default(),
    )
    .unwrap();
    // Two poses one pixel apart leave half-covered edges, a linear-light
    // mix in the middle, and a sharp green foreground line.
    assert_eq!(
        pixels.as_chunks::<4>().0,
        [
            [128, 0, 0, 255],
            [188, 0, 188, 255],
            [0, 255, 0, 255],
            [0, 0, 128, 255],
        ]
    );
}
