use glam::Vec4;
use rayon::prelude::*;

use super::{Pixels, Renderer, post};

/// Scene-linear, premultiplied RGBA before bloom, exposure and tone mapping.
///
/// A component above one carries highlight detail. Work on a linear frame to
/// combine exposures or apply a grade before [`Self::develop`].
///
/// ```rust
/// use fframes::three_d::*;
///
/// let renderer = Renderer::new(1280, 720);
/// let mut frame = renderer.render_linear(&Scene::new(), &Camera::default());
/// for pixel in frame.pixels_mut() {
///     pixel.z *= 0.92;
/// }
/// let image = frame.develop(&renderer).into_image();
/// ```
#[derive(Debug, Clone)]
pub struct LinearFrame {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) data: Vec<Vec4>,
}

impl LinearFrame {
    /// Takes ownership of row-major linear pixels, starting at the top left.
    /// Returns `None` for zero dimensions or an incorrect number of pixels.
    pub fn from_rgba(width: u32, height: u32, data: Vec<Vec4>) -> Option<Self> {
        let size = (width as usize).checked_mul(height as usize)?;
        (size > 0 && size == data.len()).then_some(Self {
            width,
            height,
            data,
        })
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// The pixel at `(x, y)` is at `y * width + x`.
    pub fn pixels(&self) -> &[Vec4] {
        &self.data
    }

    /// Mutable access to the premultiplied linear pixels.
    pub fn pixels_mut(&mut self) -> &mut [Vec4] {
        &mut self.data
    }

    /// Composites `layer` over this frame using premultiplied alpha. Returns
    /// `false` and leaves this frame unchanged when the sizes differ. Light
    /// with zero coverage is additive.
    #[must_use]
    pub fn overlay(&mut self, layer: &Self) -> bool {
        if self.width != layer.width || self.height != layer.height {
            return false;
        }
        self.data
            .par_iter_mut()
            .zip(&layer.data)
            .for_each(|(dst, src)| {
                *dst = *src + *dst * (1.0 - src.w);
            });
        true
    }

    /// Converts to the premultiplied sRGB pixels that fframes displays. Applies
    /// the given renderer's bloom, exposure and tone mapping at this frame's size.
    pub fn develop(mut self, renderer: &Renderer) -> Pixels {
        let (width, height) = (self.width as usize, self.height as usize);
        if let Some(bloom) = &renderer.bloom {
            post::bloom(&mut self.data, width, height, bloom);
        }
        Pixels {
            width: self.width,
            height: self.height,
            rgba: post::encode(
                &self.data,
                width,
                height,
                renderer.exposure,
                renderer.tone_mapping,
            ),
        }
    }
}
