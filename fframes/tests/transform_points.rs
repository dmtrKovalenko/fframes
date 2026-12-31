#![cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]

use fframes::{
    AudioMap, CpuFrameRenderer, Duration, FFramesContext, Frame, Previewer, RenderOptions, Rotate,
    Svgr, Transform, Video, svgr,
};

struct NestedMarker;

impl Video for NestedMarker {
    const FPS: usize = 1;
    const WIDTH: usize = 48;
    const HEIGHT: usize = 48;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(2)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let parent = Transform::translate(18, 24);
        let child = Transform {
            rotate: Rotate {
                angle: 90.0,
                origin: Some((4.0, 4.0)),
            },
            ..Transform::scale((-2.0, 1.0))
        };
        let marker = if frame.index == 0 {
            // The child reflects the square, doubles its width, then turns it upright.
            svgr!(
                <g transform={parent}>
                    <g transform={child}>
                        <rect x="1" y="0" width="4" height="4" fill="red" />
                    </g>
                </g>
            )
        } else {
            // Put the marker at the same anchor in an independently transformed group.
            let overlay = Transform {
                scale: (1.0, 2.0).into(),
                ..Transform::translate(2, 8)
            };
            let center = parent.map_point(child.map_point((3.0, 2.0)));
            let (x, y) = overlay.unmap_point(center).unwrap();
            svgr!(
                <g transform={overlay}>
                    <rect x={x - 2.0} y={y - 2.0} width="4" height="4" fill="red" />
                </g>
            )
        };
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="48" height="48">{marker}</svg>)
    }
}

#[test]
fn mapped_anchor_matches_the_rendered_nested_marker() {
    let mut preview = Previewer::new(&NestedMarker, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    let source = preview.render(0, &mut renderer).unwrap();
    let overlay = preview.render(1, &mut renderer).unwrap();
    let (pixels, _) = source.pixels.as_chunks::<4>();
    let red = [255, 0, 0, 255];
    assert_eq!(pixels[18 * 48 + 24], red);
    assert_eq!(pixels.iter().filter(|&&pixel| pixel == red).count(), 4 * 8);
    assert!(source.pixels == overlay.pixels);
}
