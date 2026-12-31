//! Bright and dark selections from one immutable raster. The first row of
//! panels shows coverage, the second reveals a translucent colored group.
use fframes::{
    AudioMap, Color, CpuFrameRenderer, Duration, FFramesContext, Frame, FrameRenderer, LumaMatte,
    Previewer, RenderOptions, Svgr, Video, media::ImageData, rendered_image, svgr,
};
use fframes_skia_renderer::{SkiaCpuCtx, SkiaFrameRenderer};

struct Ramp(ImageData<'static>);

impl Video for Ramp {
    const WIDTH: usize = 512;
    const HEIGHT: usize = 512;
    const FPS: usize = 1;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(2)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let matte = LumaMatte::new(svgr!(
            <image width="256" height="256" href={self.0.href()}/>
        ));
        let left = if frame.index == 0 {
            matte
        } else {
            matte.inverted()
        };
        let right = left.clone().inverted();
        let left_mask = left.clone().coverage(256, 256);
        let right_mask = right.clone().coverage(256, 256);
        // The opaque blue overlaps the translucent red. Masking both children
        // separately would change the result through the partial matte.
        let layer = svgr!(
            <rect width="256" height="256" fill="red" fill-opacity="0.5"/>
            <rect y="128" width="256" height="128" fill="blue"/>
        );
        let left_layer = left.reveal(256, 256, layer.clone());
        let right_layer = right.reveal(256, 256, layer);
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="512" height="512">
                {left_mask}
                <g transform="translate(256 0)">{right_mask}</g>
                <g transform="translate(0 256)">{left_layer}</g>
                <g transform="translate(256 256)">{right_layer}</g>
            </svg>
        )
    }
}

fn check(renderer: &mut dyn FrameRenderer) {
    let mut data = Vec::with_capacity(256 * 256 * 4);
    for a in 0..=255_u16 {
        for gray in 0..=255_u16 {
            let value = ((gray * a + 127) / 255) as u8;
            data.extend([value, value, value, a as u8]);
        }
    }
    let video = Ramp(rendered_image(256, 256, data));
    let mut preview = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let first = preview.render(0, renderer).unwrap().pixels;
    let second = preview.render(1, renderer).unwrap().pixels;
    assert!(preview.render(0, renderer).unwrap().pixels == first);

    for (i, pixel) in first.as_chunks::<4>().0.iter().enumerate() {
        let x = i % Ramp::WIDTH;
        let y = i / Ramp::WIDTH;
        let gray = if x < 256 { x } else { 511 - x };
        let alpha = y % 256;
        let weight = (gray * alpha) as f32 / 255.;
        let layer_alpha = if y < 256 || alpha >= 128 { 1. } else { 0.5 };
        let expected = weight * layer_alpha;
        assert!(
            (f32::from(pixel[3]) - expected).abs() <= 2.,
            "alpha at {x},{y}: {pixel:?}, expected {expected}"
        );
        if y < 256 {
            assert!(usize::from(pixel[3]) <= alpha);
            if gray == 255 {
                assert_eq!(usize::from(pixel[3]), alpha);
            }
        }
        if gray == 0 || alpha == 0 {
            assert_eq!(*pixel, [0; 4]);
        } else if pixel[3] != 0 {
            let color = if y < 256 {
                [255, 255, 255]
            } else if alpha < 128 {
                [255, 0, 0]
            } else {
                [0, 0, 255]
            };
            assert_eq!(pixel[..3], color, "color at {x},{y}");
        }
        let opposite = (i ^ 256) * 4;
        assert_eq!(pixel, &second[opposite..opposite + 4]);
    }
}

#[test]
fn external_matte_respects_every_gray_value_and_alpha() {
    check(&mut CpuFrameRenderer::default());
    let cpu = SkiaCpuCtx::new(Ramp::WIDTH, Ramp::HEIGHT);
    check(&mut SkiaFrameRenderer::new(&cpu));
}
