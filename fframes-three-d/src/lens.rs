//! Camera optics in world units. The rasterizer and ray renderer use the same
//! vertical field of view, focus plane and convention for lens shift.

use glam::{Vec2, Vec3};

use crate::Camera;

/// A thin lens and the height of the active area of the sensor.
///
/// ```rust
/// use fframes::three_d::*;
///
/// // Crop a 36 mm wide sensor to 16:9. The subject is 35 cm from the lens.
/// let lens = Lens { focal_length_mm: 85.0, sensor_height_mm: 20.25, f_stop: 4.0 };
/// let camera = lens.camera(0.35).unwrap().at(0., 0., 0.35);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lens {
    /// Focal length at infinity.
    pub focal_length_mm: f32,
    /// Height after cropping. The render aspect ratio sets the width.
    pub sensor_height_mm: f32,
    /// Focal length divided by entrance pupil diameter.
    pub f_stop: f32,
}

impl Lens {
    /// A perspective camera focused at `distance` meters along the optical axis.
    /// As the focus moves closer, the image distance increases and the field of
    /// view narrows. Exposure is independent of the aperture.
    ///
    /// Returns `None` for nonpositive or nonfinite inputs and subjects at or
    /// inside the focal length, where a real image cannot form.
    pub fn camera(self, distance: f32) -> Option<Camera> {
        let f = self.focal_length_mm / 1000.0;
        let height = self.sensor_height_mm / 1000.0;
        if distance <= f
            || ![distance, f, height, self.f_stop]
                .iter()
                .all(|x| x.is_finite() && *x > 0.0)
        {
            return None;
        }
        // 1 / image_distance = 1 / f - 1 / distance.
        let half_tan = 0.5 * (height / f) * ((distance - f) / distance);
        let fov = 2.0 * half_tan.atan().to_degrees();
        let radius = 0.5 * f / self.f_stop;
        let blur = radius * 540.0 / (half_tan * distance);
        if !(fov > 0.0 && fov < 180.0 && blur.is_finite()) {
            return None;
        }
        let mut camera = Camera::perspective(fov).focus(distance, blur);
        // Keep the subject between the clip planes at any focus distance.
        camera.near = camera.near.min(distance * 0.5);
        camera.far = camera.far.max(distance * 2.0);
        Some(camera)
    }
}

/// A ray with a unit direction and a visible interval in meters along it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ray {
    pub origin: Vec3,
    pub direction: Vec3,
    /// Distance to the start of the ray.
    pub min: f32,
    /// Distance to the end of the ray.
    pub max: f32,
}

impl Ray {
    /// An unbounded ray. A zero direction stays zero and misses the scene.
    pub fn new(origin: Vec3, direction: Vec3) -> Self {
        Self {
            origin,
            direction: direction.normalize_or_zero(),
            min: 0.0,
            max: f32::INFINITY,
        }
    }

    /// The point `distance` meters along the ray.
    pub fn at(&self, distance: f32) -> Vec3 {
        self.origin + distance * self.direction
    }
}

/// The precomputed basis for the rays of one view. See [`Camera::rays`].
#[derive(Debug, Clone, Copy)]
pub struct CameraRays {
    pub(crate) origin: Vec3,
    pub(crate) forward: Vec3,
    pub(crate) right: Vec3,
    pub(crate) up: Vec3,
    pub(crate) half_size: Vec2,
    pub(crate) shift: Vec2,
    pub(crate) ortho: bool,
    pub(crate) clip: Vec2,
    pub(crate) radius: f32,
    pub(crate) focus: f32,
}

impl Camera {
    /// Places `subject` at a normalized point in the frame by shifting the lens.
    /// `(0, 0)` is the top left, `(1, 1)` the bottom right. Use this to match two
    /// cuts or track a subject without changing perspective. The shift stays
    /// unchanged for a point behind the camera.
    pub fn compose(mut self, subject: Vec3, point: Vec2, aspect: f32) -> Self {
        if let Some(projected) = self.project(subject, aspect, 1.0)
            && projected.z > 0.0
            && aspect > 0.0
        {
            let change =
                (point - Vec2::new(projected.x / aspect, projected.y)) * Vec2::new(2.0, -2.0);
            if change.is_finite() {
                self.shift += change;
            }
        }
        self
    }

    /// Prepares rays for an image with width divided by height `aspect`.
    /// Reuse the result across all samples of the same view.
    pub fn rays(&self, aspect: f32) -> CameraRays {
        let forward = self.forward();
        let up = self.up_vector();
        let half = self.ortho_height.map_or_else(
            || (self.fov.to_radians() * 0.5).tan(),
            |height| height * 0.5,
        );
        let mut rays = CameraRays {
            origin: self.position,
            forward,
            right: forward.cross(up),
            up,
            half_size: Vec2::new(aspect * half, half),
            shift: self.shift,
            ortho: self.ortho_height.is_some(),
            clip: Vec2::new(self.near, self.far),
            radius: 0.0,
            focus: 1.0,
        };
        // A parallel view can start behind the camera. Rays measure from that plane then.
        if rays.ortho && self.near < 0.0 {
            rays.origin += forward * self.near;
            rays.clip = Vec2::new(0.0, self.far - self.near);
        }
        if let Some(focus) = self.focus
            && !rays.ortho
            && focus.distance > 0.0
            && focus.blur > 0.0
        {
            rays.focus = focus.distance;
            // Camera::focus specifies the blur radius at infinity in 1080p pixels.
            rays.radius = focus.blur * half * focus.distance / 540.0;
        }
        rays
    }
}

impl CameraRays {
    /// Traces through `uv` in normalized screen coordinates, measured from the
    /// top left. Use pixel centers, e.g. `(x + 0.5) / width`. The pupil position
    /// is a point on a unit disk. `Vec2::ZERO` gives the pinhole ray. Orthographic
    /// cameras and cameras without focus ignore the pupil.
    pub fn ray(&self, uv: Vec2, pupil: Vec2) -> Ray {
        let plane = ((uv - Vec2::splat(0.5)) * Vec2::new(2.0, -2.0) - self.shift) * self.half_size;
        let offset = plane.x * self.right + plane.y * self.up;
        let (origin, direction) = if self.ortho {
            (self.origin + offset, self.forward)
        } else {
            let lens = (pupil.x * self.right + pupil.y * self.up) * self.radius;
            (
                self.origin + lens,
                (self.forward + offset - lens / self.focus).normalize(),
            )
        };
        // Clip against the view planes, not spheres centered on the camera.
        let interval = self.clip / direction.dot(self.forward);
        Ray {
            origin,
            direction,
            min: interval.x,
            max: interval.y,
        }
    }
}
