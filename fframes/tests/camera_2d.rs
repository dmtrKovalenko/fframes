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
        let subject_x = 50 + 50 * frame.index;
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
    let from = Camera2D::fit_rect((-50., -10., 200., 100.), (200., 100.), 0.).unwrap();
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

    // The bar starts to the right of the focus, turns up and ends to its left.
    let positions = [(100..104, 49..51), (98..102, 42..50), (88..100, 47..53)];
    for (index, (xs, ys)) in positions.into_iter().enumerate() {
        let image = preview.render(index, &mut renderer).unwrap().into_image();
        for (x, y, pixel) in image.enumerate_pixels() {
            let color = if xs.contains(&x) && ys.contains(&y) {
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
