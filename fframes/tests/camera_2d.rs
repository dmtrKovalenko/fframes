#![cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]

use fframes::{
    AudioMap, Camera2D, CpuFrameRenderer, Duration, FFramesContext, Frame, Previewer,
    RenderOptions, Svgr, Video,
    animation::{Easing, KeyFramesAnimation},
    svgr, timeline,
};

struct FollowSubject {
    pan: KeyFramesAnimation<Camera2D>,
}

impl Video for FollowSubject {
    const FPS: usize = 2;
    const WIDTH: usize = 200;
    const HEIGHT: usize = 100;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(3)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let camera = frame.animate(&self.pan);
        let subject_x = 48 + 50 * frame.index;
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
                <g transform={camera.transform_at((100.0, 50.0))}>
                    <rect x={subject_x} y="39" width="4" height="2" fill="#ff0000" />
                </g>
                <rect x="8" y="8" width="6" height="4" fill="#0000ff" />
            </svg>
        )
    }
}

#[test]
fn pan_and_zoom_follow_the_subject_while_the_overlay_stays_fixed() {
    let from = Camera2D {
        center: (50.0, 40.0),
        ..Camera2D::default()
    };
    let to = Camera2D {
        center: (150.0, 40.0),
        zoom: 3.0,
        rotation: 180.0,
    };
    let video = FollowSubject {
        pan: timeline!(at 0.0 => 1.0, animate from => to, Easing::Linear),
    };
    let mut preview = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();

    // At the midpoint a quarter turn swaps the subject's width and height.
    // Interpolating the endpoint transforms would miss the focus by 50 pixels.
    for index in [2, 1, 0, 1, 2] {
        let (rx, ry) = [(2, 1), (2, 4), (6, 3)][index];
        let image = preview.render(index, &mut renderer).unwrap().into_image();
        assert_eq!(image.dimensions(), (200, 100));
        for (x, y, pixel) in image.enumerate_pixels() {
            let in_x = (100 - rx..100 + rx).contains(&x);
            let in_y = (50 - ry..50 + ry).contains(&y);
            let color = if in_x && in_y {
                [255, 0, 0, 255]
            } else if (8..14).contains(&x) && (8..12).contains(&y) {
                [0, 0, 255, 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(pixel.0, color, "frame {index} pixel ({x}, {y})");
        }
    }
}

#[test]
fn a_loop_follows_the_authored_turn_and_restarts_at_the_cut() {
    let wide = Camera2D::default();
    let detail = Camera2D {
        center: (80.0, 40.0),
        zoom: 3.0,
        rotation: 360.0,
    };
    let turn = timeline!(at 0.0 => 1.0, animate wide => detail, Easing::Linear);
    let cut = Frame::new(4, 104, 4);
    assert_eq!(cut.animate(&turn), detail);
    assert_eq!(cut.animate_loop(&turn), wide);
    for index in [1, 5, 4_000_001] {
        let camera = Frame::new(index, index + 100, 4).animate_loop(&turn);
        assert_eq!(camera.center, (20.0, 10.0));
        assert_eq!(camera.zoom, 1.5);
        assert_eq!(camera.rotation, 90.0);
    }
}
