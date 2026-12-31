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
fn video_and_provider_images_keep_their_pixels_in_preview_and_export() {
    use std::sync::Arc;

    use crate::{
        DynamicMediaProvider, EncoderOptions, FFramesSyncedVideoFrame, FrameConvertOptions,
        ResizeVideoFrame,
        cpu::CpuRenderingBackend,
        ffmpeg_sys_fframes::AVPixelFormat::AV_PIX_FMT_ARGB,
        fframes_logger::FFramesLoggerVariant,
        media::{FFmpegDecoder, ImageMetadata, PreloadedImageData, VideoMedia},
    };

    const NAME: &str = "still.png";

    struct Layers {
        source: bool,
    }
    impl Video for Layers {
        const FPS: usize = 10;
        const WIDTH: usize = 64;
        const HEIGHT: usize = 32;
        const BACKGROUND_COLOR: Color = Color::rgb(0, 0, 255);

        fn duration(&self) -> crate::Duration<'_> {
            crate::Duration::Frames(4)
        }
        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }
        fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
            if self.source {
                return crate::svgr!(
                    <svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
                        <rect width="64" height="32" fill="#f00"/>
                    </svg>
                );
            }
            // One timestamp has two intrinsic sizes and the generated image reuses
            // a provider's ID. The last frame must invalidate a cached hold.
            let sample = frame.video_frame_at(ctx, "input", 0.0, None).unwrap();
            let full = sample.into_image();
            let small = sample
                .into_resized_image(&FrameConvertOptions {
                    resize: ResizeVideoFrame {
                        width: 8,
                        height: 8,
                    },
                })
                .unwrap();
            let green = if frame.index == 3 { 255 } else { 0 };
            let dynamic = Arc::new(PreloadedImageData::new(
                NAME.into(),
                1,
                1,
                &[255, green, 0, 255],
            ));
            crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
                    <image href={full.href()} width="16" />
                    <image x="16" href={small.href()} />
                    <image x="32" href={NAME} width="16" height="16" />
                    <image x="48" href={dynamic} width="16" height="16" />
                </svg>
            )
        }
    }

    let dir = std::env::temp_dir().join(format!("fframes-href-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let options = RenderOptions {
        logger: FFramesLoggerVariant::Silent,
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("qtrle"),
            pixel_format: AV_PIX_FMT_ARGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let backend = || CpuRenderingBackend {
        concurrency: 1,
        ..Default::default()
    };
    let input = dir.join("input.mov");
    crate::render(&input, &Layers { source: true }, backend(), &options).unwrap();
    let media = DynamicMediaProvider::default()
        .with_video(
            "input",
            VideoMedia {
                metadata: None,
                path: input,
            },
        )
        .with_image(
            NAME,
            ImageData::new_from_raw_data(
                Arc::new(PreloadedImageData::new(
                    NAME.into(),
                    1,
                    1,
                    &[0, 255, 0, 255],
                )),
                NAME.into(),
                ImageMetadata {
                    width: 1,
                    height: 1,
                },
            ),
        );
    let options = RenderOptions {
        media: Some(&media),
        ..options
    };
    let video = Layers { source: false };
    let output = dir.join("out.mov");
    crate::render(&output, &video, backend(), &options).unwrap();
    let check = |pixels: &[u8], index| {
        let pixel = |x: usize, y: usize| &pixels[(y * 64 + x) * 4..][..4];
        assert_eq!(pixel(8, 4), [255, 0, 0, 255]);
        assert_eq!(pixel(8, 12), [0, 0, 255, 255]);
        assert_eq!(pixel(20, 4), [255, 0, 0, 255]);
        assert_eq!(pixel(28, 4), [0, 0, 255, 255]);
        assert_eq!(pixel(40, 4), [0, 255, 0, 255]);
        assert_eq!(
            pixel(56, 4),
            [255, if index == 3 { 255 } else { 0 }, 0, 255]
        );
    };
    unsafe {
        let mut decoder = FFmpegDecoder::new(&output, Layers::FPS, 1).unwrap();
        for i in 0..4 {
            assert!(decoder.decode_up_to(i).unwrap());
            let pixels = decoder
                .get_raw_frame()
                .convert_last_decoded_frame_into_svg_image(None)
                .unwrap();
            check(&pixels.data, i);
        }
    }
    let mut preview = Previewer::new(&video, &options).unwrap();
    // SVG dumps use the original IDs, including for images with a shared name.
    let svg = preview.svg(0).unwrap();
    let xml = crate::roxmltree::Document::parse(&svg).unwrap();
    let hrefs: Vec<_> = xml
        .descendants()
        .filter_map(|node| node.attribute(("http://www.w3.org/1999/xlink", "href")))
        .collect();
    let video_id = crate::media::encode_video_resource("input.mov", 0);
    assert_eq!(hrefs, [video_id.as_str(), video_id.as_str(), NAME, NAME]);
    let mut renderer = CpuFrameRenderer::default();
    preview
        .render_each(&[0, 3, 1, 3, 2, 0, 3, 1], &mut renderer, |i, frame| {
            check(&frame.pixels, i as i64);
            Ok(())
        })
        .unwrap();
    check(
        &crate::render_frame(3, &video, backend(), &options).unwrap(),
        3,
    );
    drop(preview);
    std::fs::remove_dir_all(dir).unwrap();
}
