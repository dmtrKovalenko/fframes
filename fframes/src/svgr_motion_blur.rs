use crate::{FFramesContext, Svgr, media::ImageData};

#[cfg(all(test, not(target_arch = "wasm32"), feature = "cpu_renderer"))]
mod tests;

impl FFramesContext<'_, '_> {
    /// Renders a moving SVG layer with motion blur. Use the result like an image
    /// from [`render_svgr`](Self::render_svgr), for example inside a sharp overlay.
    ///
    /// `moment` builds a complete SVG at each offset, in fractions of a frame.
    /// The offsets are evenly spaced at the centers of `samples` intervals over
    /// one frame, so four samples use `-0.375, -0.125, 0.125, 0.375`. Multiply
    /// the offset by 0.5 for a 180° shutter. Only the motion you compute with
    /// the offset changes. The frame index, media playback and audio keep their
    /// original timing.
    ///
    /// Enable `compile-time-svgtree` to use `href` across native renderers.
    /// See [`render_svgr`](Self::render_svgr) for backend-specific requirements.
    ///
    /// ```
    /// # pub use fframes::*;
    /// # fn main() {}
    /// # fn draw(ctx: &FFramesContext<'_, '_>, frame: Frame) {
    /// let ball = ctx.render_svgr_motion_blur(320, 80, 8, |offset| {
    ///     let t = frame.seconds() + offset * 0.5 / frame.fps as f32;
    ///     svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="320" height="80">
    ///         <circle cx={40.0 + t * 240.0} cy="40" r="12" fill="red" />
    ///     </svg>)
    /// });
    /// if let Some(ball) = ball {
    ///     let layer = svgr!(<image width="320" height="80" href={ball.href()} />);
    /// }
    /// # }
    /// ```
    ///
    /// Zero or one sample draws the center once. Reduced-quality browser playback
    /// also uses the center. The browser uses the CPU SVG rasterizer and requires
    /// embedded images or data URLs, as with `render_svgr`.
    ///
    /// Multiple samples are averaged in linear light with premultiplied alpha on
    /// the CPU. This reads back each GPU texture and uses 16 bytes per pixel for
    /// the accumulator, so size the layer to the moving content. Returns `None`
    /// for an empty size, a failed sample or a cancelled render.
    pub fn render_svgr_motion_blur<'s>(
        &self,
        width: u32,
        height: u32,
        samples: usize,
        mut moment: impl FnMut(f32) -> Svgr<'s>,
    ) -> Option<ImageData<'static>> {
        let aborted = || {
            self.abort_signal
                .is_some_and(crate::AbortSignal::is_aborted)
        };
        if width == 0 || height == 0 || aborted() {
            return None;
        }

        #[cfg(target_arch = "wasm32")]
        let samples = if crate::media::WEB_IMAGE_DIVISOR.get() > 2 {
            1
        } else {
            samples
        };
        let mut sample = |offset| {
            let svg = moment(offset);
            (!aborted()).then_some(svg)
        };
        if samples <= 1 {
            let image = self.render_svgr(sample(0.0)?, width, height)?;
            return (!aborted()).then_some(image);
        }

        #[cfg(all(target_arch = "wasm32", not(feature = "cpu_renderer")))]
        return None;

        #[cfg(any(not(target_arch = "wasm32"), feature = "cpu_renderer"))]
        {
            let count = usize::try_from(u64::from(width) * u64::from(height)).ok()?;
            let mut sum = Vec::new();
            for i in 0..samples {
                let svg = sample((i as f32 + 0.5) / samples as f32 - 0.5)?;
                #[cfg(not(target_arch = "wasm32"))]
                {
                    let image = self.render_svgr(svg, width, height)?;
                    let pixels = crate::image_pixels(&image.href())?;
                    if (pixels.width, pixels.height) != (width, height) {
                        return None;
                    }
                    accumulate(&mut sum, count, &pixels.data)?;
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let cache = self
                        .font_source
                        .and_then(crate::FontSource::editor_svg_cache);
                    let pixels = self.web_svg_pixels(&svg.value, width, height, cache)?;
                    accumulate(&mut sum, count, pixels.data())?;
                }
                if aborted() {
                    return None;
                }
            }
            let rgba = sum
                .into_iter()
                .flat_map(|color| encode(color, samples))
                .collect();
            #[cfg(not(target_arch = "wasm32"))]
            let image = crate::rendered_image(width, height, rgba);
            #[cfg(target_arch = "wasm32")]
            let image = {
                let size = svgr::tiny_skia::IntSize::from_wh(width, height)?;
                let pixmap = svgr::tiny_skia::Pixmap::from_vec(rgba, size)?;
                ImageData::from_web_png(&pixmap.encode_png().ok()?, width, height)
            };
            (!aborted()).then_some(image)
        }
    }
}

// Convert straight sRGB to linear light before applying coverage. Transparent
// black and opaque red average to half-covered red at full intensity.
#[cfg(any(not(target_arch = "wasm32"), feature = "cpu_renderer"))]
fn accumulate(sum: &mut Vec<[f32; 4]>, count: usize, rgba: &[u8]) -> Option<()> {
    static LINEAR: std::sync::LazyLock<[f32; 256]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|i| {
            let v = i as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
    });
    let (pixels, rest) = rgba.as_chunks::<4>();
    if pixels.len() != count || !rest.is_empty() {
        return None;
    }
    if sum.is_empty() {
        sum.try_reserve_exact(count).ok()?;
        sum.resize(count, [0.0; 4]);
    }

    let linear = &*LINEAR;
    for (dst, &[r, g, b, a]) in sum.iter_mut().zip(pixels) {
        if a == 0 {
            continue;
        }
        let alpha = usize::from(a);
        let channel = |c| {
            let index = (usize::from(c) * 255 + alpha / 2) / alpha;
            linear[index.min(255)] * f32::from(a)
        };
        dst[0] += channel(r);
        dst[1] += channel(g);
        dst[2] += channel(b);
        dst[3] += f32::from(a);
    }
    Some(())
}

#[cfg(any(not(target_arch = "wasm32"), feature = "cpu_renderer"))]
fn encode([r, g, b, a]: [f32; 4], samples: usize) -> [u8; 4] {
    if a == 0.0 {
        return [0; 4];
    }
    let alpha = (a / samples as f32).round();
    let channel = |c: f32| {
        let v = (c / a).min(1.0);
        let srgb = if v <= 0.003_130_8 {
            v * 12.92
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (srgb * alpha).round() as u8
    };
    [channel(r), channel(g), channel(b), alpha as u8]
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn svg_exposure_preserves_saturated_edges_at_half_coverage() {
    for a in [1, 128, 255] {
        let mut color = Vec::new();
        accumulate(&mut color, 1, &[a, 0, 0, a]).unwrap();
        accumulate(&mut color, 1, &[0; 4]).unwrap();
        let alpha = a.div_ceil(2);
        assert_eq!(encode(color[0], 2), [alpha, 0, 0, alpha]);
    }
}
