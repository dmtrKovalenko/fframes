//! The CPU renderer keeps the pixels of nodes with a `static_hash` between frames, so a frame
//! rendered after other frames must be the frame a renderer without any history draws.
//!
//! Snapshot tests render every frame on its own and can not see a stale cache. These tests
//! render a sequence through one renderer.

use fframes::{
    AudioMap, Color, CpuFrameRenderer, Duration, FFramesContext, Frame, Previewer, RenderOptions,
    StaticMediaProvider, Svgr, Transform, Video, include_media_dir,
};

include_media_dir!(struct Fonts, "examples/hello-world/media");

const WIDTH: usize = 320;
const HEIGHT: usize = 180;

/// A group of shapes and text without any runtime value, built by its own `svgr!`.
fn card<'a>() -> Svgr<'a> {
    fframes::svgr!(
        <g>
            <rect x="-40" y="-14" width="80" height="28" rx="6" fill="#2563eb" />
            <rect x="-34" y="-8" width="6" height="16" fill="#ffffff" />
            <text x="-22" y="6" font-family="DM Sans" font-size="16" fill="#ffffff">"Card"</text>
        </g>
    )
}

fn assert_frames_do_not_depend_on_history<V: Video>(video: &V, frames: &[usize]) {
    let fonts = Fonts::prepare().expect("fonts");
    let options = RenderOptions {
        media: Some(&fonts),
        ..Default::default()
    };
    let mut previewer = Previewer::new(video, &options).expect("previewer");
    let mut sequence_renderer = CpuFrameRenderer::default();

    let mut previous: Option<Vec<u8>> = None;
    for &index in frames {
        let in_sequence = previewer
            .render(index, &mut sequence_renderer)
            .expect("frame in a sequence");
        let alone = previewer
            .render(index, &mut CpuFrameRenderer::default())
            .expect("frame alone");

        let different = in_sequence
            .pixels
            .iter()
            .zip(alone.pixels.iter())
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(
            different, 0,
            "frame {index} rendered after other frames differs in {different} bytes from the \
             same frame rendered alone"
        );

        if let Some(previous) = &previous {
            assert!(
                previous != &alone.pixels,
                "frame {index} is the frame before it, the video of this test does not move"
            );
        }
        previous = Some(alone.pixels);
    }
}

macro_rules! video {
    ($name:ident, |$frame:ident| $body:expr) => {
        struct $name;

        impl Video for $name {
            const FPS: usize = 30;
            const WIDTH: usize = WIDTH;
            const HEIGHT: usize = HEIGHT;
            const BACKGROUND_COLOR: Color = Color::WHITE;

            fn duration(&self) -> Duration<'_> {
                Duration::Frames(120)
            }

            fn audio(&self) -> AudioMap<'_> {
                AudioMap::none()
            }

            fn render_frame<'a>(&'a self, $frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
                $body
            }
        }
    };
}

video!(Rotating, |frame| {
    let angle = frame.index as f64 * 3.0;
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" width="320" height="180">
            <g transform="translate(160,90)">
                <g transform={Transform::rotate(angle)}>
                    <g>
                        <rect x="-60" y="-20" width="120" height="40" rx="8" fill="#16a34a" />
                        <text x="-44" y="8" font-family="DM Sans" font-size="22" fill="#ffffff">"Rotates"</text>
                    </g>
                </g>
            </g>
        </svg>
    )
});

#[test]
fn static_content_under_an_animated_rotation_follows_it() {
    assert_frames_do_not_depend_on_history(&Rotating, &[0, 1, 10, 30, 31, 90]);
}

video!(Scaling, |frame| {
    let scale = 1.0 + frame.index as f64 * 0.02;
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" width="320" height="180">
            <g transform={Transform::scale(scale)}>
                <text x="10" y="40" font-family="DM Sans" font-size="24" fill="#111111">"static text"</text>
                <g>
                    <circle cx="30" cy="70" r="12" fill="#dc2626" />
                </g>
            </g>
        </svg>
    )
});

#[test]
fn static_content_under_an_animated_scale_follows_it() {
    assert_frames_do_not_depend_on_history(&Scaling, &[0, 1, 10, 30, 60]);
}

video!(SlidingIn, |frame| {
    // Starts left of the canvas: only its right end is visible in the first frames.
    let x = -150.0 + frame.index as f64 * 4.0;
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" width="320" height="180">
            <g transform={Transform::translate(x, 60.0)}>
                <g>
                    <rect x="0" y="0" width="160" height="40" rx="20" fill="#7c3aed" />
                    <text x="16" y="27" font-family="DM Sans" font-size="20" fill="#ffffff">"Slides in"</text>
                </g>
            </g>
        </svg>
    )
});

#[test]
fn static_content_sliding_in_from_outside_the_canvas_is_complete() {
    assert_frames_do_not_depend_on_history(&SlidingIn, &[0, 5, 20, 40, 60, 100]);
}

video!(Drifting, |frame| {
    // A tenth of a pixel per frame: the content must not wait for a whole pixel to move.
    let x = 40.0 + frame.index as f64 * 0.1;
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" width="320" height="180">
            <g transform={Transform::translate(x, 30.0)}>
                <g>
                    <rect x="0" y="0" width="3" height="100" fill="#000000" />
                    <rect x="20" y="0" width="1" height="100" fill="#000000" />
                </g>
            </g>
        </svg>
    )
});

#[test]
fn static_content_moves_by_parts_of_a_pixel() {
    assert_frames_do_not_depend_on_history(&Drifting, &[0, 3, 5, 8, 10, 15, 25]);
}

video!(Composed, |frame| {
    let angle = frame.index as f64 * 2.0;
    let x = 60.0 + frame.index as f64 * 1.3;
    // `card()` is built by another `svgr!`, which can not see the transforms it gets here.
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" width="320" height="180">
            <g transform="translate(160,50)">
                <g transform={Transform::rotate(angle)}>{card()}</g>
            </g>
            <g transform={Transform::translate(x, 130.0)}>
                <g opacity="0.9">{card()}</g>
            </g>
        </svg>
    )
});

#[test]
fn a_child_built_elsewhere_follows_the_animated_transform_it_is_placed_under() {
    assert_frames_do_not_depend_on_history(&Composed, &[0, 1, 7, 30, 45, 46]);
}

video!(MovingUse, |frame| {
    let x = 20.0 + frame.index as f64 * 2.5;
    let angle = frame.index as f64 * 4.0;
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180" width="320" height="180">
            <defs>
                <g id="badge">
                    <rect x="0" y="0" width="50" height="24" rx="5" fill="#ea580c" />
                    <rect x="6" y="6" width="12" height="12" fill="#ffffff" />
                </g>
            </defs>
            <use href="#badge" x={x} y="20" />
            <g transform="translate(160,120)">
                <g transform={Transform::rotate(angle)}>
                    <use href="#badge" x="-25" y="-12" />
                </g>
            </g>
        </svg>
    )
});

#[test]
fn what_a_moving_use_draws_follows_it() {
    assert_frames_do_not_depend_on_history(&MovingUse, &[0, 1, 7, 30, 45, 46]);
}

video!(Resizing, |frame| {
    let factor = if frame.index == 0 { 1 } else { 2 };
    fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width={WIDTH * factor} height={HEIGHT * factor}>
            <g transform="translate(112,56)">{card()}</g>
        </svg>
    )
});

#[test]
fn static_content_follows_the_svg_size_on_a_fixed_canvas() {
    assert_frames_do_not_depend_on_history(&Resizing, &[0, 1, 0]);
}

#[test]
fn static_content_follows_the_preview_scale() {
    let fonts = Fonts::prepare().expect("fonts");
    let options = RenderOptions {
        media: Some(&fonts),
        ..Default::default()
    };
    let mut previewer = Previewer::new(&Resizing, &options).unwrap();
    // Static groups can still be reused with the dynamic layer cache off.
    let mut renderer = CpuFrameRenderer::new(0);
    for scale in [1., 0.5, 0.5, 2., 1.] {
        previewer.set_scale(scale);
        let warm = previewer.render(0, &mut renderer).unwrap();
        let fresh = previewer.render(0, &mut CpuFrameRenderer::new(0)).unwrap();
        assert!(warm.pixels == fresh.pixels, "preview scale {scale}");
    }
}
