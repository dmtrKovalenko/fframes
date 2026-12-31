//! Sampling the entrance pupil and the interval for which the shutter is open.

use std::f32::consts::TAU;

use glam::Vec2;
use rayon::prelude::*;

use crate::{Camera, LinearFrame, Renderer, Scene};

/// The shape of the entrance pupil. [`Camera::focus`] or [`crate::Lens`] sets
/// its radius. The default is a circle with no mechanical vignetting.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let iris = Aperture::polygon(7).rotate(0.2).aspect(0.67).vignetting(0.3);
/// let tracer = Renderer::new(1920, 1080).ray_traced().aperture(iris);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aperture {
    pub(crate) blades: u8,
    pub(crate) angle: f32,
    pub(crate) aspect: f32,
    pub(crate) vignetting: f32,
}

impl Default for Aperture {
    fn default() -> Self {
        Self {
            blades: 0,
            angle: 0.,
            aspect: 1.,
            vignetting: 0.,
        }
    }
}

impl Aperture {
    /// A regular polygon inscribed in the circular pupil. Fewer than three
    /// blades select the circular pupil.
    pub fn polygon(blades: u8) -> Self {
        Self {
            blades,
            ..Self::default()
        }
    }

    /// Rotates the iris counterclockwise in radians before the horizontal scale.
    pub fn rotate(mut self, radians: f32) -> Self {
        self.angle = radians;
        self
    }

    /// Sets the horizontal radius relative to the vertical radius. Values
    /// below one produce vertically elongated out-of-focus highlights.
    pub fn aspect(mut self, ratio: f32) -> Self {
        self.aspect = ratio.clamp(0.05, 20.);
        self
    }

    /// Clips the entrance pupil against a second circular stop. The stop
    /// shifts by this many radii at the corner of an unshifted frame.
    /// Clipped rays darken the image while preserving geometric coverage.
    pub fn vignetting(mut self, amount: f32) -> Self {
        self.vignetting = amount.clamp(0., 1.);
        self
    }

    /// Maps a uniform point in the unit square to an area-uniform pupil
    /// position suitable for [`crate::CameraRays::ray`]. Each blade spans
    /// one triangle of equal area.
    pub fn sample(&self, point: Vec2) -> Vec2 {
        let radius = point.x.sqrt();
        let direction = if self.blades < 3 {
            Vec2::from_angle(point.y * TAU)
        } else {
            let n = f32::from(self.blades);
            let sector = point.y * n;
            let angle = self.angle + (TAU / n) * sector.floor();
            let a = Vec2::from_angle(angle);
            let b = Vec2::from_angle(angle + TAU / n);
            a.lerp(b, sector.fract())
        };
        direction * radius * Vec2::new(self.aspect, 1.)
    }

    pub(crate) fn clipped(&self, pupil: Vec2, field: Vec2) -> bool {
        self.vignetting > 0.
            && (pupil / Vec2::new(self.aspect, 1.) + field * self.vignetting).length_squared() > 1.
    }
}

/// A shutter interval relative to a frame timestamp. A 180° shutter at 24 fps
/// exposes for 1/48 second. Positive phase moves the interval later in time.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let shutter = Shutter::new(180.).phase(0.1).ramp(0.2);
/// let renderer = Renderer::new(640, 360);
/// let frame = renderer.render_exposure(shutter, 4, |offset| {
///     let seconds = 2. + offset / 24.;
///     let eye = Camera::perspective(36.).orbit(Vec3::ZERO, 2., seconds * 40., 12.);
///     (Scene::new(), eye)
/// });
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shutter {
    span: f32,
    center: f32,
    ramp: f32,
}

impl Shutter {
    /// Opens for `degrees / 360` of a frame, centered on the frame timestamp.
    /// Zero freezes motion. The maximum is one full frame.
    pub fn new(degrees: f32) -> Self {
        Self {
            span: degrees.clamp(0., 360.) / 360.,
            center: 0.,
            ramp: 0.,
        }
    }

    /// Offsets the exposure center in frames.
    pub fn phase(mut self, frames: f32) -> Self {
        self.center = frames;
        self
    }

    /// The fraction spent opening and the same fraction closing. Zero gives
    /// a box filter. At 0.5 the exposure has a triangular response.
    pub fn ramp(mut self, fraction: f32) -> Self {
        self.ramp = fraction.clamp(0., 0.5);
        self
    }

    /// Evenly spaced quantiles of the exposure, expressed in frames. All
    /// samples carry equal weight, including those on the ramps. A closed
    /// shutter or zero samples yields a single sample at the exposure center.
    pub fn offsets(self, moments: usize) -> impl ExactSizeIterator<Item = f32> {
        let n = if self.span == 0. { 1 } else { moments.max(1) };
        (0..n).map(move |i| {
            // Invert the integral of a symmetric trapezoid on [0,1].
            let u = (i as f32 + 0.5) / n as f32;
            let area = u.min(1. - u) * (1. - self.ramp);
            let x = if area < 0.5 * self.ramp {
                (2. * self.ramp * area).sqrt()
            } else {
                area + 0.5 * self.ramp
            };
            self.center + self.span * (0.5 - x).copysign(u - 0.5)
        })
    }

    pub(crate) fn integrate(
        self,
        moments: usize,
        mut sample: impl FnMut(usize, f32) -> LinearFrame,
    ) -> LinearFrame {
        let mut offsets = self.offsets(moments);
        let mut average = sample(0, offsets.next().unwrap_or(self.center));
        for (i, offset) in offsets.enumerate() {
            let next = sample(i + 1, offset);
            let weight = 1. / (i + 2) as f32;
            average
                .pixels_mut()
                .par_iter_mut()
                .zip(next.pixels())
                .for_each(|(a, b)| {
                    *a += (*b - *a) * weight;
                });
        }
        average
    }
}

impl Renderer {
    /// Averages posed scenes in linear light. The offset passed to `moment`
    /// is in frames. The number of live poses stays constant even with a long
    /// shutter. Develop the result once, after the exposure is complete.
    pub fn render_exposure(
        &self,
        shutter: Shutter,
        moments: usize,
        mut moment: impl FnMut(f32) -> (Scene, Camera),
    ) -> LinearFrame {
        shutter.integrate(moments, |_, offset| {
            let (scene, camera) = moment(offset);
            self.render_linear(&scene, &camera)
        })
    }
}
