//! Guided spatial and temporal reconstruction of a linear exposure.

use glam::{Vec2, Vec3, Vec4};
use rayon::prelude::*;

use crate::LinearFrame;

use super::{GuideFrame, SurfaceGuide};

/// Edge-aware reconstruction, before bloom or film response. The filter
/// changes scene light only. It preserves the current coverage and excludes
/// backgrounds and additive-only pixels.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let renderer = Renderer::new(640, 360);
/// let tracer = renderer.clone().ray_traced().samples(4);
/// let scene = Scene::new();
/// let pose = RayScene::new(&scene);
/// let eye = Camera::default();
/// let guides = renderer.guide_pass().capture(&pose, &eye, None);
/// let mut light = tracer.render_prepared(&pose, &eye);
/// assert!(Denoiser::default().filter(&mut light, &guides, None));
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Denoiser {
    /// Number of spatial passes, clamped to five. The taps spread farther
    /// apart on each pass. Zero leaves only temporal accumulation.
    pub passes: u32,
    /// Fraction of each spatial estimate mixed into the current pixel.
    pub strength: f32,
    /// Relative light differences that the spatial filter treats as noise.
    /// Smaller values keep more texture and more noise.
    pub range: f32,
    /// Maximum weight of a previous exposure, capped at 0.98.
    pub history: f32,
}

impl Default for Denoiser {
    fn default() -> Self {
        Self {
            passes: 3,
            strength: 0.85,
            range: 0.45,
            history: 0.8,
        }
    }
}

impl Denoiser {
    /// Filters `frame` in place using an extra frame and a normal per pixel. Supply the
    /// previous linear result and its guides only when the current guides
    /// contain motion to that view. Omit history at cuts or when evaluating
    /// unrelated frames in parallel. No state persists in the renderer.
    ///
    /// Returns `false` without touching `frame` if any dimensions disagree.
    #[must_use]
    pub fn filter(
        &self,
        frame: &mut LinearFrame,
        guides: &GuideFrame,
        previous: Option<(&LinearFrame, &GuideFrame)>,
    ) -> bool {
        let size = (frame.width(), frame.height());
        let matches = |g: &GuideFrame| (g.width(), g.height()) == size;
        if !matches(guides)
            || previous.is_some_and(|(old, g)| (old.width(), old.height()) != size || !matches(g))
        {
            return false;
        }
        let passes = if self.strength > 0. && self.range > 0. {
            self.passes.min(5)
        } else {
            0
        };
        let history = previous.filter(|_| self.history > 0. && guides.has_motion());
        if history.is_none() && passes == 0 {
            return true;
        }
        let mut next = frame.clone();
        let width = size.0 as usize;
        if let Some((old, old_guides)) = history {
            let current = View { frame, guides };
            let past = View {
                frame: old,
                guides: old_guides,
            };
            let limit = self.history.min(0.98);
            next.pixels_mut()
                .par_chunks_mut(width)
                .enumerate()
                .for_each(|(y, row)| {
                    for (x, pixel) in row.iter_mut().enumerate() {
                        if let Some((rgb, confidence)) = current.reproject(x, y, &past) {
                            let alpha = pixel.w;
                            *pixel = pixel.lerp((rgb * alpha).extend(alpha), limit * confidence);
                        }
                    }
                });
            std::mem::swap(frame, &mut next);
        }
        // Every pass reads the normal of a pixel nine times. Decode them once.
        let normals: Vec<Vec3> = if passes > 0 {
            guides.surfaces().par_iter().map(|g| g.normal()).collect()
        } else {
            Vec::new()
        };
        for pass in 0..passes {
            // Odd strides keep successive passes from isolating the two
            // parities of a fine alternating pattern.
            let step = (1_usize << pass) | 1;
            let view = View { frame, guides };
            let strength = self.strength.min(1.);
            let sigma = self.range / (step as f32).sqrt();
            next.pixels_mut()
                .par_chunks_mut(width)
                .enumerate()
                .for_each(|(y, row)| {
                    for (x, pixel) in row.iter_mut().enumerate() {
                        *pixel = view.spatial(&normals, x, y, step, sigma, strength);
                    }
                });
            std::mem::swap(frame, &mut next);
        }
        true
    }
}

struct View<'a> {
    frame: &'a LinearFrame,
    guides: &'a GuideFrame,
}

impl View<'_> {
    fn at(&self, x: usize, y: usize) -> (SurfaceGuide, Vec4) {
        let i = y * self.frame.width() as usize + x;
        (self.guides.surfaces()[i], self.frame.pixels()[i])
    }

    fn reproject(&self, x: usize, y: usize, past: &View<'_>) -> Option<(Vec3, f32)> {
        let motion = self.guides.motion(x as u32, y as u32)?;
        let (guide, center) = self.at(x, y);
        if center.w <= 1e-5 {
            return None;
        }
        let p = Vec2::new(x as f32, y as f32) + motion.offset;
        let origin = p.floor();
        let fraction = p - origin;
        let mut sum = Vec3::ZERO;
        let mut weight = 0.;
        // Bilinear interpolation with per-tap visibility validation. A
        // missing tap reduces confidence instead of admitting its color.
        for dy in 0..2 {
            for dx in 0..2 {
                let u = origin.x as i64 + dx;
                let v = origin.y as i64 + dy;
                if u < 0
                    || v < 0
                    || u >= i64::from(past.frame.width())
                    || v >= i64::from(past.frame.height())
                {
                    continue;
                }
                let (g, pixel) = past.at(u as usize, v as usize);
                if !guide.same_subject(g)
                    || (g.depth - motion.depth).abs() > motion.depth * 0.02
                    || (pixel.w - center.w).abs() > 0.1
                    || pixel.w <= 1e-5
                    || guide.normal().dot(g.normal()) < 0.85
                    || guide.color_distance(g) > 0.02
                {
                    continue;
                }
                let a = 1. - (dx as f32 - fraction.x).abs();
                let b = 1. - (dy as f32 - fraction.y).abs();
                weight += a * b;
                sum += pixel.truncate() * (a * b / pixel.w);
            }
        }
        if weight < 0.01 {
            return None;
        }
        // Clamp to the new neighborhood. Moving light and changed shadow
        // boundaries can invalidate history even on the same triangle.
        let (mut low, mut high) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        let mut mean = Vec3::ZERO;
        let mut second = Vec3::ZERO;
        let mut count = 0.;
        for v in y.saturating_sub(1)..=(y + 1).min(self.frame.height() as usize - 1) {
            for u in x.saturating_sub(1)..=(x + 1).min(self.frame.width() as usize - 1) {
                let (g, pixel) = self.at(u, v);
                if !guide.same_subject(g) || pixel.w <= 1e-5 || guide.color_distance(g) > 0.02 {
                    continue;
                }
                let rgb = pixel.truncate() / pixel.w;
                low = low.min(rgb);
                high = high.max(rgb);
                mean += rgb;
                second += rgb * rgb;
                count += 1.;
            }
        }
        mean /= count;
        let spread = (second / count - mean * mean)
            .max(Vec3::ZERO)
            .map(f32::sqrt)
            * 1.5;
        let color = (sum / weight)
            .clamp(mean - spread, mean + spread)
            .clamp(low, high);
        Some((color, weight.min(1.)))
    }

    fn spatial(
        &self,
        normals: &[Vec3],
        x: usize,
        y: usize,
        step: usize,
        sigma: f32,
        strength: f32,
    ) -> Vec4 {
        let (guide, center) = self.at(x, y);
        if guide.node().is_none() || center.w <= 1e-5 {
            return center;
        }
        let rgb = center.truncate() / center.w;
        let mut sum = rgb * 4.;
        let mut total = 4.;
        let width = self.frame.width() as usize;
        let normal = normals[y * width + x];
        let threshold = (0.01 * guide.depth * step as f32).max(1e-6);
        let range2 = (sigma * sigma).max(1e-8);
        for v in [y.wrapping_sub(step), y, y + step] {
            if v >= self.frame.height() as usize {
                continue;
            }
            for u in [x.wrapping_sub(step), x, x + step] {
                if u >= width || (x == u && y == v) {
                    continue;
                }
                let (g, pixel) = self.at(u, v);
                if !guide.same_subject(g) || pixel.w <= 1e-5 || (pixel.w - center.w).abs() > 0.1 {
                    continue;
                }
                let sample = pixel.truncate() / pixel.w;
                let depth = (g.depth - guide.depth) / threshold;
                let geometry =
                    depth * depth + normal.distance_squared(normals[v * width + u]) * 16.;
                let albedo = guide.color_distance(g) * 48.;
                let light = sample.distance_squared(rgb)
                    / (0.0001 + sample.length_squared() + rgb.length_squared());
                let kernel = if u == x || v == y { 2. } else { 1. };
                let weight = kernel * (-geometry - albedo - light / range2).exp();
                total += weight;
                sum += sample * weight;
            }
        }
        (rgb.lerp(sum / total, strength) * center.w).extend(center.w)
    }
}
