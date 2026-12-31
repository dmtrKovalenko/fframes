//! A photographic print from a linear frame. The normal renderer keeps its
//! existing output transform. This path operates once, after light accumulation.

use std::sync::{Arc, LazyLock};

use glam::{Vec3, Vec4};
use rayon::prelude::*;

use super::post::Image;
use super::{LinearFrame, Pixels};
use crate::Rgb;
use crate::color::linear_to_srgb;

const MIN_STOP: f32 = -20.;
const MAX_STOP: f32 = 16.;
const PER_STOP: usize = 128;
const INTERVALS: usize = (MAX_STOP - MIN_STOP) as usize * PER_STOP;

/// A monotone response from log2 scene light to linear display intensity.
/// Built once and shared between frames. The default keeps 18% gray near
/// 18% and rolls off highlights over several stops.
#[derive(Clone)]
pub struct ToneCurve(Arc<[f32]>);

impl std::fmt::Debug for ToneCurve {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ToneCurve")
            .field("black", &self.0[0])
            .field("white", &self.0[INTERVALS])
            .finish_non_exhaustive()
    }
}

impl Default for ToneCurve {
    fn default() -> Self {
        static CURVE: LazyLock<ToneCurve> = LazyLock::new(|| {
            ToneCurve::from_stops(&[
                (-16., 0.),
                (-9., 0.001),
                (-6., 0.012),
                (-4., 0.055),
                (-2.474, 0.18),
                (-1., 0.445),
                (0., 0.68),
                (1.5, 0.89),
                (3., 0.965),
                (6., 0.997),
                (9., 1.),
            ])
            .expect("ordered print curve")
        });
        CURVE.clone()
    }
}

impl ToneCurve {
    /// Interpolates exposure stops with a monotone cubic Hermite curve.
    /// Input stops must increase strictly within -20 to +16. Output values
    /// must be nondecreasing in `0..=1`. Returns `None` on invalid input
    /// or fewer than two points. The ends hold their values outside the range.
    ///
    /// ```rust
    /// use fframes::three_d::*;
    ///
    /// let soft = ToneCurve::from_stops(&[(-9., 0.), (-2., 0.24), (0., 0.64), (5., 1.)]);
    /// ```
    pub fn from_stops(points: &[(f32, f32)]) -> Option<Self> {
        if points.len() < 2
            || points
                .iter()
                .any(|&(x, y)| !(MIN_STOP..=MAX_STOP).contains(&x) || !(0. ..=1.).contains(&y))
            || points
                .windows(2)
                .any(|p| p[1].0 <= p[0].0 || p[1].1 < p[0].1)
        {
            return None;
        }
        let mut slopes = vec![0.; points.len()];
        for (i, triple) in points.windows(3).enumerate() {
            let (x, y) = triple[1];
            let (a, b) = (x - triple[0].0, triple[2].0 - x);
            let (left, right) = ((y - triple[0].1) / a, (triple[2].1 - y) / b);
            if left > 0. && right > 0. {
                // The weighted harmonic mean goes to zero beside a plateau.
                slopes[i + 1] = 3. * (a + b) / ((a + 2. * b) / left + (b + 2. * a) / right);
            }
        }
        let mut values = Vec::with_capacity(INTERVALS + 1);
        let mut i = 0;
        for index in 0..=INTERVALS {
            let x = MIN_STOP + index as f32 / PER_STOP as f32;
            while i + 2 < points.len() && x > points[i + 1].0 {
                i += 1;
            }
            let (x0, y0) = points[i];
            let (x1, y1) = points[i + 1];
            let width = x1 - x0;
            let t = ((x - x0) / width).clamp(0., 1.);
            let linear = y0 + (y1 - y0) * t * t * (3. - 2. * t);
            let cubic = width * t * (1. - t) * ((1. - t) * slopes[i] - t * slopes[i + 1]);
            let previous = values.last().copied().unwrap_or(y0);
            values.push((linear + cubic).clamp(previous, y1));
        }
        Some(Self(values.into()))
    }

    /// Evaluates the curve for a nonnegative linear light value. For example,
    /// 0.5 is one stop below the reference value 1.
    pub fn sample(&self, light: f32) -> f32 {
        let stop = light.max(0.).log2().clamp(MIN_STOP, MAX_STOP);
        let x = (stop - MIN_STOP) * PER_STOP as f32;
        let i = (x as usize).min(INTERVALS - 1);
        self.0[i] + (self.0[i + 1] - self.0[i]) * (x - i as f32)
    }
}

/// Light redistributed around highlights before the film response.
/// A constant field stays constant. A red-biased fraction simulates light
/// scattering back through the emulsion.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Halation {
    /// Fraction of each channel scattered out of each pixel, in `0..=1`.
    pub scatter: Rgb,
    /// Fraction passed to each successively wider filter, in `0..=1`.
    pub spread: f32,
}

impl Default for Halation {
    fn default() -> Self {
        Self {
            scatter: Rgb::linear(0.06, 0.022, 0.012),
            spread: 0.64,
        }
    }
}

impl LinearFrame {
    /// Redistributes light in place. The filter reuses the renderer's pyramid
    /// starting at half resolution and leaves coverage untouched.
    pub fn halation(&mut self, parameters: Halation) {
        let scatter = parameters.scatter.0.clamp(Vec3::ZERO, Vec3::ONE).extend(0.);
        if scatter == Vec4::ZERO {
            return;
        }
        let spread = parameters.spread.clamp(0., 1.);
        let (width, height) = (self.width as usize, self.height as usize);
        let (w, h) = (width.div_ceil(2), height.div_ceil(2));
        let mut small = vec![Vec4::ZERO; w * h];
        small.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let i = (2 * y) * width;
            let j = (2 * y + 1).min(height - 1) * width;
            for (x, px) in row.iter_mut().enumerate() {
                let a = x * 2;
                let b = (a + 1).min(width - 1);
                *px = (self.data[i + a] + self.data[i + b] + self.data[j + a] + self.data[j + b])
                    * 0.25;
            }
        });
        let mut levels = Image {
            width: w,
            height: h,
            data: small,
        }
        .mip_chain();
        let Some(mut halo) = levels.pop() else {
            return;
        };
        while let Some(mut fine) = levels.pop() {
            fine.data.par_iter_mut().for_each(|p| *p *= 1. - spread);
            fine.add_upsampled(&halo, spread);
            halo = fine;
        }
        self.data
            .par_chunks_mut(width)
            .enumerate()
            .for_each(|(y, row)| {
                let v = (y as f32 + 0.5) / (2 * h) as f32;
                for (x, pixel) in row.iter_mut().enumerate() {
                    let u = (x as f32 + 0.5) / (2 * w) as f32;
                    *pixel += (halo.sample(u, v) - *pixel) * scatter;
                }
            });
    }
}

/// Optional display transform for a complete linear exposure. Use in place
/// of [`LinearFrame::develop`] so that highlights pass through only one curve.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let film = Film {
///     exposure: -0.5,
///     saturation: 0.92,
///     halation: Some(Halation::default()),
///     grain: 1.2,
///     ..Film::default()
/// };
/// let scene = Scene::new();
/// let raw = Renderer::new(640, 360).render_linear(&scene, &Camera::default());
/// let image = film.print(raw).into_image();
/// ```
#[derive(Clone, Debug)]
pub struct Film {
    /// Exposure compensation in stops.
    pub exposure: f32,
    /// Per-channel gains in linear light.
    pub balance: Rgb,
    /// Zero for monochrome, one for the original chroma.
    pub saturation: f32,
    /// How much the channels share a single tone curve input. Zero applies
    /// the curve independently. One preserves hue until gamut compression.
    pub coupling: f32,
    pub curve: ToneCurve,
    /// Optional light spread before tone mapping.
    pub halation: Option<Halation>,
    /// Monochrome grain amplitude in 8-bit display values, strongest at mid gray.
    pub grain: f32,
    /// Vary between frames for moving grain. A fixed seed is reproducible.
    pub seed: u32,
}

impl Default for Film {
    fn default() -> Self {
        Self {
            exposure: 0.,
            balance: Rgb::WHITE,
            saturation: 1.,
            coupling: 0.7,
            curve: ToneCurve::default(),
            halation: None,
            grain: 0.,
            seed: 0,
        }
    }
}

impl Film {
    /// Balances a sampled neutral patch while preserving its luminance.
    /// Ignores a patch with a missing or invalid channel.
    pub fn white_balance(mut self, patch: Rgb) -> Self {
        if patch.0.is_finite() && patch.0.min_element() > 0. {
            self.balance = Rgb(patch.luminance() / patch.0);
        }
        self
    }

    fn response(&self, rgb: Vec3) -> Vec3 {
        let y = Rgb(rgb).luminance();
        let color = Vec3::splat(y)
            .lerp(rgb, self.saturation.max(0.))
            .max(Vec3::ZERO);
        let shared = 0.36 * color.max_element() + 0.64 * y;
        let driver = color.lerp(Vec3::splat(shared), self.coupling.clamp(0., 1.));
        let mapped = driver.map(|x| self.curve.sample(x));
        let base = mapped * (color + 1e-8) / (driver + 1e-8);
        if base.max_element() <= 1. {
            return base;
        }
        // Pull over-range colors towards gray while keeping their hue.
        let gray = self.curve.sample(y);
        let chroma = (1. - gray) / (base.max_element() - gray).max(1e-6);
        Vec3::splat(gray).lerp(base, chroma.clamp(0., 1.))
    }

    /// Maps a single straight scene color to linear display RGB. Light spread,
    /// grain and dithering are applied only by [`Self::print`].
    pub fn map(&self, color: Rgb) -> Rgb {
        Rgb(self.response((color.0 * self.balance.0).max(Vec3::ZERO) * self.exposure.exp2()))
    }

    /// Converts a linear frame to premultiplied sRGB bytes. Dither is applied
    /// before rounding. Zero-coverage additive light gains enough alpha to
    /// remain representable in an image.
    pub fn print(&self, mut frame: LinearFrame) -> Pixels {
        if let Some(parameters) = self.halation {
            frame.halation(parameters);
        }
        let gain = self.balance.0 * self.exposure.exp2();
        let mut rgba = vec![0_u8; frame.data.len() * 4];
        rgba.par_chunks_mut(4)
            .zip(frame.data.par_iter())
            .enumerate()
            .for_each(|(i, (out, p))| {
                let color = (p.truncate() * gain).max(Vec3::ZERO);
                let alpha = if p.w > 0. {
                    p.w.min(1.)
                } else {
                    color.max_element().min(1.)
                };
                if alpha <= 0. {
                    return;
                }
                let rgb = self.response(color / alpha).map(linear_to_srgb);
                let mut key = i as u32 ^ self.seed;
                let dither = noise(&mut key) - 0.5;
                let mut offset = dither;
                if self.grain > 0. {
                    let luma = Rgb(rgb).luminance();
                    offset += self.grain
                        * 4.
                        * luma
                        * (1. - luma)
                        * (noise(&mut key) + noise(&mut key) - 1.);
                }
                let a = (255. * alpha).round();
                out[3] = a as u8;
                for j in 0..3 {
                    out[j] = ((rgb[j] + offset / 255.) * a).round().clamp(0., a) as u8;
                }
            });
        Pixels {
            width: frame.width,
            height: frame.height,
            rgba,
        }
    }
}

fn noise(state: &mut u32) -> f32 {
    *state = state.wrapping_add(0x9e37_79b9);
    let mut x = *state;
    x = (x ^ (x >> 16)).wrapping_mul(0x7feb_352d);
    x = (x ^ (x >> 15)).wrapping_mul(0x846c_a68b);
    ((x ^ (x >> 16)) >> 8) as f32 * (1. / 16_777_216.)
}
