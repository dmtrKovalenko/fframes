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
    for samples in [1, 4] {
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
