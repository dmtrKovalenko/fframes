use crate::math::{V3, v3};

/// A pinhole camera. Pixels count from the top left corner of the picture.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: V3,
    pub right: V3,
    pub up: V3,
    pub forward: V3,
    /// The focal length in pixels.
    pub focal: f32,
    pub center: [f32; 2],
    pub size: [usize; 2],
}

/// How long the shutter is open, in seconds.
pub const SHUTTER: f32 = 1.0 / 60.0;

/// How far something moves while the shutter is open around the second `t`. `at` tells where
/// it is.
pub fn travel(t: f32, at: impl Fn(f32) -> V3) -> V3 {
    at(t + 0.5 * SHUTTER) - at(t - 0.5 * SHUTTER)
}

/// The height of the picture that focal lengths and pixel sizes refer to.
pub const REFERENCE: f32 = 1080.0;

impl Camera {
    /// `focal` is in pixels of a picture 1080 pixels high. `roll` tilts the horizon.
    pub fn look_at(eye: V3, target: V3, focal: f32, roll: f32, size: [usize; 2]) -> Self {
        let forward = (target - eye).normalize();
        let right = forward.cross(V3::UP).normalize().turn(forward, roll);
        Self {
            eye,
            right,
            up: right.cross(forward),
            forward,
            focal: focal * size[1] as f32 / REFERENCE,
            center: [size[0] as f32 / 2.0, size[1] as f32 / 2.0],
            size,
        }
    }

    /// Pixel position and depth. Depth is negative behind the camera.
    #[inline]
    pub fn project(&self, p: V3) -> V3 {
        let q = p - self.eye;
        let z = q.dot(self.forward);
        let s = self.focal / z.max(1e-4);
        v3(
            self.center[0] + q.dot(self.right) * s,
            self.center[1] - q.dot(self.up) * s,
            z,
        )
    }

    /// The way in the picture of something at `p` that moves by `way`.
    pub fn moved(&self, p: V3, way: V3) -> [f32; 2] {
        let at = self.project(p);
        let closer = way.dot(self.forward);
        let k = 1.0 / at.z.max(0.05);
        [
            (way.dot(self.right) * self.focal - (at.x - self.center[0]) * closer) * k,
            (-way.dot(self.up) * self.focal - (at.y - self.center[1]) * closer) * k,
        ]
    }

    /// The direction through a pixel, scaled so that its depth is 1.
    #[inline]
    pub fn ray(&self, x: f32, y: f32) -> V3 {
        self.forward
            + self.right * ((x - self.center[0]) / self.focal)
            + self.up * ((self.center[1] - y) / self.focal)
    }

    /// Where a direction meets the picture, `None` behind the camera.
    #[inline]
    pub fn aim(&self, d: V3) -> Option<[f32; 2]> {
        let z = d.dot(self.forward);
        (z > 1e-3).then(|| {
            [
                self.center[0] + d.dot(self.right) * self.focal / z,
                self.center[1] - d.dot(self.up) * self.focal / z,
            ]
        })
    }

    /// The camera under the water that sees the reflection.
    pub fn mirrored(&self) -> Self {
        Self {
            eye: self.eye.mirror(),
            right: self.right.mirror(),
            up: self.up.mirror(),
            forward: self.forward.mirror(),
            ..*self
        }
    }

    /// The same view in a picture of another size.
    pub fn resized(&self, size: [usize; 2]) -> Self {
        let k = size[0] as f32 / self.size[0] as f32;
        Self {
            focal: self.focal * k,
            center: [self.center[0] * k, self.center[1] * k],
            size,
            ..*self
        }
    }
}
