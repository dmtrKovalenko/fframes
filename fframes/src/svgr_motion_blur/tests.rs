use super::{FFramesContext, ImageData};

#[test]
fn svg_exposure_averages_light_and_coverage_at_the_sample_centers() {
    let images = crate::SvgrImages::new(Some(Box::new(crate::cpu::CpuSvgrRasterizer)));
    let abort = crate::AbortSignal::new();
    let ctx = exposure_context(&abort);

    let scene = |offset: f32| {
        let x = 3.0 + offset * 8.0;
        let fill = if offset < 0.0 { "black" } else { "white" };
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="8" height="2">
                <rect x={x} width="2" height="1" fill="red" />
                <rect y="1" width="4" height="1" fill={fill} />
                <rect x="4" y="1" width="2" height="1" fill="red" fill-opacity="0.5" />
            </svg>
        )
    };
    assert!(ctx.render_svgr_motion_blur(8, 2, 4, scene).is_none());
    images.enter(
        &crate::usvgr::Options::default(),
        &crate::usvgr::fontdb::Database::new(),
        || {
            let mut offsets = Vec::new();
            let result = ctx
                .render_svgr_motion_blur(8, 2, 4, |offset| {
                    offsets.push(offset);
                    scene(offset)
                })
                .unwrap();
            assert_eq!(offsets, [-0.375, -0.125, 0.125, 0.375]);
            let (pixels, _) = result.image.data.as_chunks::<4>();
            assert_eq!(pixels[..8], [[64, 0, 0, 64]; 8]);
            assert_eq!(pixels[8..12], [[188, 188, 188, 255]; 4]);
            assert_eq!(pixels[12..14], [[128, 0, 0, 128]; 2]);
            assert_eq!(pixels[14..], [[0; 4]; 2]);

            let center = ctx.render_svgr(scene(0.0), 8, 2).unwrap();
            for samples in [0, 1] {
                let result = ctx.render_svgr_motion_blur(8, 2, samples, scene).unwrap();
                assert_eq!(result.image.data, center.image.data);
            }
            assert!(ctx.render_svgr_motion_blur(0, 2, 4, |_| panic!()).is_none());

            let mut calls = 0;
            assert!(
                ctx.render_svgr_motion_blur(8, 2, 1, |offset| {
                    calls += 1;
                    abort.abort();
                    scene(offset)
                })
                .is_none()
            );
            assert_eq!(calls, 1);
            assert!(ctx.render_svgr_motion_blur(8, 2, 4, |_| panic!()).is_none());
        },
    );
}

fn exposure_context(abort: &crate::AbortSignal) -> FFramesContext<'_, '_> {
    FFramesContext {
        time_base: crate::TimeBase {
            fps: 24,
            sample_rate: 48_000,
        },
        current_video_size: crate::VideoSize {
            width: 8,
            height: 2,
        },
        duration_in_frames: 1,
        mode: crate::FFramesMode::Renderer,
        scenes: None,
        media_source: None,
        font_source: None,
        abort_signal: Some(abort),
    }
}

#[test]
fn svg_exposure_stops_at_the_first_invalid_sample() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Broken<'a>(&'a AtomicUsize, Option<ImageData<'static>>);
    impl crate::SvgrRasterizer for Broken<'_> {
        fn rasterize(&self, _: &crate::usvgr::Tree, w: u32, h: u32) -> Option<ImageData<'static>> {
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                Some(crate::rendered_image(w, h, vec![255; 64]))
            } else {
                self.1.clone()
            }
        }
    }
    let abort = crate::AbortSignal::new();
    for failure in [
        None,
        Some(crate::rendered_image(2, 8, vec![0; 64])),
        Some(crate::rendered_image(8, 2, vec![0; 63])),
        Some(crate::rendered_image(8, 2, vec![0; 65])),
    ] {
        let calls = AtomicUsize::new(0);
        let images = crate::SvgrImages::new(Some(Box::new(Broken(&calls, failure))));
        let result = images.enter(
            &crate::usvgr::Options::default(),
            &crate::usvgr::fontdb::Database::new(),
            || {
                exposure_context(&abort).render_svgr_motion_blur(8, 2, 4, |offset| {
                    crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="8" height="2">
                        <rect x={offset} width="2" height="2" />
                    </svg>)
                })
            },
        );
        assert!(result.is_none());
        assert_eq!(calls.load(Ordering::Relaxed), 2);
    }
}

#[test]
fn svg_exposure_discards_cancelled_rasterizations() {
    struct Cancel<'a>(&'a crate::AbortSignal);
    impl crate::SvgrRasterizer for Cancel<'_> {
        fn rasterize(&self, _: &crate::usvgr::Tree, w: u32, h: u32) -> Option<ImageData<'static>> {
            self.0.abort();
            Some(crate::rendered_image(w, h, vec![255; 64]))
        }
    }
    // Even a huge sample count must stream, so cancellation can stop at the first pose.
    for samples in [0, 1, 4, usize::MAX] {
        let abort = crate::AbortSignal::new();
        let images = crate::SvgrImages::new(Some(Box::new(Cancel(&abort))));
        let result = images.enter(
            &crate::usvgr::Options::default(),
            &crate::usvgr::fontdb::Database::new(),
            || {
                exposure_context(&abort).render_svgr_motion_blur(8, 2, samples, |_| {
                    crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="8" height="2" />)
                })
            },
        );
        assert!(abort.is_aborted());
        assert!(result.is_none());
    }
}

#[test]
fn a_sample_resolves_its_nested_images_without_an_outer_frame() {
    let images = crate::SvgrImages::new(Some(Box::new(crate::cpu::CpuSvgrRasterizer)));
    let abort = crate::AbortSignal::new();
    images.enter(
        &crate::usvgr::Options::default(),
        &crate::usvgr::fontdb::Database::new(),
        || {
            let result = exposure_context(&abort)
                .render_svgr_motion_blur(1, 1, 2, |offset| {
                    let color = if offset < 0.0 {
                        [255, 0, 0, 255]
                    } else {
                        [0, 0, 255, 255]
                    };
                    let image = crate::rendered_image(1, 1, color.to_vec());
                    crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">
                        <image href={image.href()} width="1" height="1"/>
                    </svg>)
                })
                .unwrap();
            assert_eq!(result.image.data[..], [188, 0, 188, 255]);
        },
    );
}

#[test]
fn samples_release_temporary_images_and_preserve_shared_images() {
    use std::sync::{Arc, Weak};

    let images = crate::SvgrImages::new(Some(Box::new(crate::cpu::CpuSvgrRasterizer)));
    let abort = crate::AbortSignal::new();
    let ctx = exposure_context(&abort);
    images.enter_frame(
        &crate::usvgr::Options::default(),
        &crate::usvgr::fontdb::Database::new(),
        || {
            let shared = crate::rendered_image(1, 1, vec![255, 0, 0, 255]);
            let red = crate::svgr!(<image width="1" height="1" href={shared.href()}/>);
            drop(shared);
            let mut previous = Weak::new();
            for samples in [1, 9] {
                let result = ctx
                    .render_svgr_motion_blur(2, 1, samples, |_| {
                        assert_eq!(previous.strong_count(), 0);
                        let blue = crate::rendered_image(1, 1, vec![0, 0, 255, 255]);
                        previous = Arc::downgrade(&blue.image);
                        crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="2" height="1">
                            {red.clone()}
                            <image x="1" width="1" height="1" href={blue.href()}/>
                        </svg>)
                    })
                    .unwrap();
                assert_eq!(previous.strong_count(), 0);
                assert_eq!(result.image.data[..], [255, 0, 0, 255, 0, 0, 255, 255]);
            }
            let after = ctx
                .render_svgr(
                    crate::svgr!(
                        <svg xmlns="http://www.w3.org/2000/svg" width="1" height="1">{red}</svg>
                    ),
                    1,
                    1,
                )
                .unwrap();
            assert_eq!(after.image.data[..], [255, 0, 0, 255]);
        },
    );
}

#[test]
fn impossible_accumulator_size_fails_before_asking_for_a_sample() {
    let images = crate::SvgrImages::new(Some(Box::new(crate::cpu::CpuSvgrRasterizer)));
    let abort = crate::AbortSignal::new();
    images.enter_frame(
        &crate::usvgr::Options::default(),
        &crate::usvgr::fontdb::Database::new(),
        || {
            assert!(
                exposure_context(&abort)
                    .render_svgr_motion_blur(u32::MAX, u32::MAX, 2, |_| panic!())
                    .is_none()
            );
        },
    );
}

#[test]
fn a_moving_mask_blurs_only_its_layer_even_when_seeking() {
    use crate::{
        AudioMap, Color, CpuFrameRenderer, Duration, Frame, Previewer, RenderOptions, Svgr, Video,
    };

    struct Layers;
    impl Video for Layers {
        const FPS: usize = 24;
        const WIDTH: usize = 16;
        const HEIGHT: usize = 4;
        const BACKGROUND_COLOR: Color = Color::rgb(0, 0, 0);

        fn duration(&self) -> Duration<'_> {
            Duration::Frames(2)
        }
        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }
        fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
            let layer = ctx.render_svgr_motion_blur(16, 3, 4, |offset| {
                let x = 4.0 * frame.index as f32 + 3.0 + 8.0 * offset;
                let color = if offset < 0.0 { "black" } else { "white" };
                crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="16" height="3">
                    <defs>
                        <mask id="window" maskUnits="userSpaceOnUse" x="0" y="0" width="16" height="1">
                            <rect x={x} width="2" height="1" fill="white"/>
                        </mask>
                        <linearGradient id="light">
                            <stop stop-color={color}/><stop offset="1" stop-color={color}/>
                        </linearGradient>
                    </defs>
                    <rect width="16" height="1" mask="url(#window)" fill="red"/>
                    <rect y="1" width="16" height="1" fill="url(#light)"/>
                    <g opacity="0.5"><rect y="2" width="16" height="1" fill="blue"/></g>
                </svg>)
            }).unwrap();
            crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="16" height="4">
                <image width="16" height="3" href={layer.href()}/>
                <rect x="6" width="1" height="4" fill="#00ff00"/>
            </svg>)
        }
    }

    let options = RenderOptions::default();
    let mut preview = Previewer::new(&Layers, &options).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    for frame in [1, 0, 1] {
        let mut expected = [[0, 0, 0, 255]; 64];
        // Each of four disjoint mask positions covers two pixels for 1/4 frame.
        expected[4 * frame..4 * frame + 8].fill([64, 0, 0, 255]);
        expected[16..32].fill([188, 188, 188, 255]);
        expected[32..48].fill([0, 0, 128, 255]);
        for row in expected.as_chunks_mut::<16>().0 {
            row[6] = [0, 255, 0, 255];
        }
        let actual = preview.render(frame, &mut renderer).unwrap();
        assert_eq!(
            actual.pixels[..],
            expected.as_flattened()[..],
            "preview {frame}"
        );
        let backend = crate::cpu::CpuRenderingBackend::default();
        let exported = crate::render_frame(frame, &Layers, backend, &options).unwrap();
        assert_eq!(exported[..], expected.as_flattened()[..], "export {frame}");
    }
}
