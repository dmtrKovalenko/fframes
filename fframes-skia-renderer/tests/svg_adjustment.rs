//! Preview the same immutable image twice. One instance uses all 256 mask levels,
//! the other has an independent unmasked mix. Neither may change source coverage.

use fframes::{
    AudioMap, Color, CpuFrameRenderer, Duration, FFramesContext, Frame, FrameRenderer, Previewer,
    RenderOptions, SvgAdjustment, Svgr, Video, media::ImageData, rendered_image, svgr,
};
use fframes_skia_renderer::{SkiaCpuCtx, SkiaFrameRenderer};

struct Ramp {
    source: ImageData<'static>,
    mask: ImageData<'static>,
}

const AMOUNTS: [f32; 7] = [0., 0.1, 0.5, 2., f32::NAN, 0., 1.];

impl Video for Ramp {
    const WIDTH: usize = 512;
    const HEIGHT: usize = 256;
    const FPS: usize = 1;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(AMOUNTS.len())
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let source = svgr!(<image width="256" height="256" href={self.source.href()}/>);
        // Exchange red and blue.
        let swap = SvgAdjustment::new(svgr!(
            <feColorMatrix values="0 0 1 0 0  0 1 0 0 0  1 0 0 0 0  0 0 0 1 0"/>
        ));
        let backdrop = (frame.index >= 5).then(|| {
            svgr!(
                <rect width="512" height="256" fill="#74dfc1" fill-opacity="0.8"/>
            )
        });
        let left = swap
            .clone()
            .amount(AMOUNTS[frame.index])
            .mask(svgr!(<image width="256" height="256" href={self.mask.href()}/>))
            .apply(256, 256, source.clone());
        let right = swap.amount(0.1).apply(256, 256, source);
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="512" height="256">
                {backdrop}
                {left}
                <g transform="translate(256 0)">{right}</g>
            </svg>
        )
    }
}

fn check(renderer: &mut dyn FrameRenderer) {
    let mut source = Vec::new();
    let mut mask = Vec::new();
    for y in 0..=255u8 {
        for x in 0..=255u8 {
            source.extend([x, x / 3, 0, x]);
            mask.extend([0, 0, 0, y]);
        }
    }
    let video = Ramp {
        source: rendered_image(256, 256, source),
        mask: rendered_image(256, 256, mask),
    };
    let mut preview = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let original = preview.render(0, renderer).unwrap().pixels;
    let full = preview.render(3, renderer).unwrap().pixels;
    for i in [1, 4, 2, 0, 3] {
        let pixels = preview.render(i, renderer).unwrap().pixels;
        if i == 3 {
            assert!(pixels == full, "seek to full correction changed pixels");
        }
        let amount = [0., 0.1, 0.5, 1., 0.][i];
        for (n, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let x = n % Ramp::WIDTH;
            let y = n / Ramp::WIDTH;
            let alpha = (x % 256) as u8;
            let weight = if x < 256 {
                amount * y as f32 / 255.
            } else {
                0.1
            };
            assert_eq!(pixel[3], alpha, "alpha at {x},{y} frame {i}");
            if weight == 0. || x >= 256 {
                assert_eq!(pixel, &original[4 * n..4 * n + 4]);
            }
            // The preview exposes straight RGBA. Compare in premultiplied bytes
            // so that rounding when alpha is tiny does not amplify the error.
            let a = f32::from(alpha);
            let expected = [a * (1. - weight), f32::from(alpha / 3), a * weight];
            for (channel, target) in pixel.iter().zip(expected) {
                let error = (f32::from(*channel) * a / 255. - target).abs();
                assert!(
                    error <= 2.,
                    "RGB at {x},{y} frame {i}: {pixel:?} vs {expected:?}"
                );
            }
        }
    }

    // A translucent backdrop exercises the final SrcOver as well as the
    // correction itself. The first row has zero mask coverage.
    let before = preview.render(5, renderer).unwrap().pixels;
    let after = preview.render(6, renderer).unwrap().pixels;
    assert!(before[..4 * Ramp::WIDTH] == after[..4 * Ramp::WIDTH]);
    assert!(
        before
            .as_chunks::<4>()
            .0
            .iter()
            .zip(after.as_chunks::<4>().0)
            .all(|(b, a)| b[3] == a[3])
    );
}

#[test]
fn masked_mix_preserves_alpha_and_other_instances() {
    check(&mut CpuFrameRenderer::default());
    let cpu = SkiaCpuCtx::new(Ramp::WIDTH, Ramp::HEIGHT);
    check(&mut SkiaFrameRenderer::new(&cpu));
}
