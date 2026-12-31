use std::sync::Mutex;

use crate::media::ImageData;
use crate::{
    AudioMap, Color, CpuFrameRenderer, FFramesContext, Frame, Previewer, RenderOptions, Svgr, Video,
};

/// Renders a red square into an svgr image, puts that image into a second svgr image, and
/// the second one into the frame.
#[derive(Default)]
struct Nested {
    images: Mutex<Vec<ImageData<'static>>>,
}

impl Video for Nested {
    const FPS: usize = 10;
    const WIDTH: usize = 40;
    const HEIGHT: usize = 40;
    const BACKGROUND_COLOR: Color = Color::rgb(0, 0, 255);

    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Frames(2)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, _: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let Some(red) = ctx.render_svgr(
            crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10" width="10" height="10">
                    <rect x="0" y="0" width="10" height="10" fill="#ff0000" />
                </svg>
            ),
            8,
            8,
        ) else {
            return crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"></svg>);
        };
        let Some(outer) = ctx.render_svgr(
            crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 20 20" width="20" height="20">
                    <rect x="0" y="0" width="20" height="20" fill="#00ff00" />
                    <image href={red.href()} x="0" y="0" width="10" height="10" />
                </svg>
            ),
            20,
            20,
        ) else {
            return crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="40" height="40"></svg>);
        };
        self.images.lock().unwrap().push(red);
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40" width="40" height="40">
                <image href={outer.href()} x="0" y="0" width="40" height="40" />
            </svg>
        )
    }
}

#[test]
fn svgr_images_nest_and_render_with_the_backend() {
    let video = Nested::default();
    let mut previewer = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    let frame = previewer.render(0, &mut renderer).unwrap();
    let pixel = |x: usize, y: usize| &frame.pixels[(y * 40 + x) * 4..][..4];
    // the red image fills the top left quarter of the green image, which fills the frame
    assert_eq!(pixel(10, 10), [255, 0, 0, 255]);
    assert_eq!(pixel(30, 30), [0, 255, 0, 255]);

    previewer.render(1, &mut renderer).unwrap();
    let images = video.images.lock().unwrap();
    assert_eq!(images.len(), 2);
    // a tree without `{}` renders once
    #[cfg(feature = "compile-time-svgtree")]
    assert!(std::sync::Arc::ptr_eq(&images[0].href(), &images[1].href()));
    assert_eq!(&images[0].image.data[..4], &[255, 0, 0, 255]);
    drop(images);

    let backend = crate::cpu::CpuRenderingBackend::default();
    let exported = crate::render_frame(0, &video, backend, &RenderOptions::default()).unwrap();
    assert_eq!(exported[(10 * 40 + 10) * 4..][..4], [255, 0, 0, 255]);
}

#[test]
fn svgr_images_need_a_render() {
    let svgr = crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="4" height="4"></svg>);
    assert!(crate::svgr_image::render_svgr(svgr, 4, 4).is_none());
}

#[test]
fn a_backend_without_a_rasterizer_gives_no_images() {
    let video = Nested::default();
    let mut previewer = Previewer::new(&video, &RenderOptions::default())
        .unwrap()
        .with_svgr_rasterizer(None);
    let frame = previewer
        .render(0, &mut CpuFrameRenderer::default())
        .unwrap();
    // `render_frame` falls back to an empty frame: the background
    assert_eq!(&frame.pixels[..4], &[0, 0, 255, 255]);
}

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
