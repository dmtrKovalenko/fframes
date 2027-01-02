use glam::{Mat4, Quat, Vec2, Vec3};

use crate::math::deg;

/// A perspective or orthographic camera, three.js `PerspectiveCamera` with `lookAt`.
///
/// A camera is a plain value. Build a new one for each frame:
///
/// ```rust
/// use fframes::three_d::{Camera, vec3};
///
/// let t = 1.5;
/// let camera = Camera::perspective(35.0).orbit(vec3(0.0, 1.0, 0.0), 6.0, 30.0 + t * 20.0, 12.0);
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Camera {
    /// The position in meters.
    pub position: Vec3,
    /// The point that the camera looks at.
    pub target: Vec3,
    /// The up direction before roll. Default +Y.
    pub up: Vec3,
    /// The rotation around the view direction in radians.
    pub roll: f32,
    /// The vertical field of view in degrees.
    pub fov: f32,
    /// The distance of the near clip plane in meters. Default 0.05.
    pub near: f32,
    /// The distance of the far clip plane in meters. Default 500.
    pub far: f32,
    /// `Some(height)` makes the camera orthographic. It then shows `height` meters
    /// vertically.
    pub ortho_height: Option<f32>,
    /// The image shift in normalized device units, as with a shift lens. `1.0` is half the
    /// frame. It frames a subject off center without a turn of the camera.
    pub shift: Vec2,
    /// The depth of field. Default `None`: everything is sharp.
    pub focus: Option<Focus>,
}

/// The depth of field: the distance that is sharp and the blur of everything else.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Focus {
    /// The distance from the camera that is sharp, in meters.
    pub distance: f32,
    /// The blur radius in pixels at 1080 lines, for things infinitely far behind the focus.
    /// Things in front blur by `blur * (focus / depth - 1)`.
    pub blur: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self::perspective(50.0)
    }
}

impl Camera {
    /// A perspective camera at `(0, 0, 5)` that looks at the origin. `fov_degrees` is the
    /// vertical field of view.
    pub fn perspective(fov_degrees: f32) -> Self {
        Self {
            position: Vec3::new(0.0, 0.0, 5.0),
            target: Vec3::ZERO,
            up: Vec3::Y,
            roll: 0.0,
            fov: fov_degrees,
            near: 0.05,
            far: 500.0,
            ortho_height: None,
            shift: Vec2::ZERO,
            focus: None,
        }
    }

    /// An orthographic camera at `(0, 0, 5)` that shows `height` meters vertically.
    pub fn orthographic(height: f32) -> Self {
        Self {
            ortho_height: Some(height),
            ..Self::default()
        }
    }

    /// Sets the position in meters.
    pub fn at(self, x: f32, y: f32, z: f32) -> Self {
        self.position(Vec3::new(x, y, z))
    }

    /// Sets the position in meters.
    pub fn position(mut self, position: Vec3) -> Self {
        self.position = position;
        self
    }

    /// Sets the point that the camera looks at.
    pub fn look_at(mut self, target: Vec3) -> Self {
        self.target = target;
        self
    }

    /// Sets the vertical field of view in degrees.
    pub fn fov(mut self, fov_degrees: f32) -> Self {
        self.fov = fov_degrees;
        self
    }

    /// Adds depth of field with the focus at `distance` meters.
    ///
    /// `blur` is the blur radius of the far background in pixels at 1080p. 6 is subtle, 16
    /// looks like a macro lens.
    pub fn focus(mut self, distance: f32, blur: f32) -> Self {
        self.focus = Some(Focus { distance, blur });
        self
    }

    /// Adds depth of field with the focus on `point`, see [`Camera::focus`].
    pub fn focus_on(self, point: Vec3, blur: f32) -> Self {
        let distance = (point - self.position).dot(self.forward()).max(0.05);
        self.focus(distance, blur)
    }

    /// Sets the rotation around the view direction in radians.
    pub fn roll(mut self, radians: f32) -> Self {
        self.roll = radians;
        self
    }

    /// Sets the distances of the near and far clip planes in meters.
    pub fn clip(mut self, near: f32, far: f32) -> Self {
        self.near = near;
        self.far = far;
        self
    }

    /// Puts the camera on a sphere around `target` and looks at the target.
    ///
    /// `distance` is the radius in meters. `azimuth` is the angle around Y in degrees: 0
    /// looks from +Z, 90 from +X. `elevation` is the angle above the horizon in degrees.
    pub fn orbit(mut self, target: Vec3, distance: f32, azimuth: f32, elevation: f32) -> Self {
        let (az, el) = (deg(azimuth), deg(elevation));
        self.target = target;
        self.position =
            target + Vec3::new(az.sin() * el.cos(), el.sin(), az.cos() * el.cos()) * distance;
        self
    }

    /// The unit view direction.
    pub fn forward(&self) -> Vec3 {
        (self.target - self.position).normalize_or(Vec3::NEG_Z)
    }

    /// The unit direction to the right of the image, after roll.
    pub fn right(&self) -> Vec3 {
        Quat::from_axis_angle(self.forward(), self.roll) * self.right_before_roll()
    }

    fn right_before_roll(&self) -> Vec3 {
        let forward = self.forward();
        forward.cross(self.up).try_normalize().unwrap_or_else(|| {
            // Even with a parallel up vector, keep a complete orthonormal basis.
            if forward.y.abs() > 0.99 {
                let right = Vec3::X - forward.x * forward;
                right.normalize()
            } else {
                forward.cross(Vec3::Y).normalize()
            }
        })
    }

    /// The unit up direction of the image, after roll.
    pub fn up_vector(&self) -> Vec3 {
        let forward = self.forward();
        let up = self.right_before_roll().cross(forward);
        Quat::from_axis_angle(forward, self.roll) * up
    }

    /// The transform from world space to camera space. A camera at its target looks down
    /// -Z.
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_to_rh(self.position, self.forward(), self.up_vector())
    }

    /// The projection for an image with the width to height ratio `aspect`.
    pub fn projection_matrix(&self, aspect: f32) -> Mat4 {
        let projection = match self.ortho_height {
            Some(height) => {
                let h = height * 0.5;
                let w = h * aspect;
                Mat4::orthographic_rh(-w, w, -h, h, self.near, self.far)
            }
            None => Mat4::perspective_rh(deg(self.fov), aspect, self.near, self.far),
        };
        if self.shift == Vec2::ZERO {
            projection
        } else {
            Mat4::from_translation(self.shift.extend(0.0)) * projection
        }
    }

    /// The transform from world space to clip space.
    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection_matrix(aspect) * self.view_matrix()
    }

    /// The position of a world point on a `width` x `height` image.
    ///
    /// `x` and `y` are pixels. `z` is signed depth in meters, positive in front of
    /// the camera. A perspective camera returns `None` at depths of 1 µm or less.
    /// An orthographic camera also projects points behind it.
    ///
    /// Coordinates can fall outside the image and the near and far planes.
    /// Use [`Camera::project_in_view`] to skip labels outside a view.
    pub fn project(&self, world: Vec3, width: f32, height: f32) -> Option<Vec3> {
        self.project_point(world, width, height, false)
    }

    /// Projects a world point into a view placed at `origin` (top left) with
    /// dimensions `size`. Use the displayed image rectangle in SVG units, with
    /// the same aspect ratio as the render. The returned `x` and `y` include the
    /// offset. The signed depth `z` is in meters, as in [`Camera::project`].
    ///
    /// Returns `None` for a nonpositive size, non-finite projection or an anchor
    /// outside the view's six clip planes. Only the anchor is tested. Geometry
    /// can still cover it and a label can extend beyond the image.
    ///
    /// ```rust
    /// use fframes::three_d::{Camera, Vec3, vec2};
    ///
    /// // For a point on a moving node, use scene.local_to_world(node, local).
    /// let camera = Camera::default();
    /// let label = camera.project_in_view(Vec3::ZERO, vec2(100.0, 20.0), vec2(320.0, 180.0));
    /// assert_eq!(label.unwrap().truncate(), vec2(260.0, 110.0));
    /// ```
    pub fn project_in_view(&self, world: Vec3, origin: Vec2, size: Vec2) -> Option<Vec3> {
        if !size.is_finite() || size.min_element() <= 0.0 || !origin.is_finite() {
            return None;
        }
        let point = self.project_point(world, size.x, size.y, true)? + origin.extend(0.0);
        point.is_finite().then_some(point)
    }

    fn project_point(
        &self,
        world: Vec3,
        width: f32,
        height: f32,
        clip_to_view: bool,
    ) -> Option<Vec3> {
        let view = self.view_matrix();
        let world = world.extend(1.0);
        let clip = self.projection_matrix(width / height) * view * world;
        // Keep the historical cutoff for `project`. For an inset, the near plane sets
        // the minimum visible depth, even when it is less than one micrometer.
        let min_w = if clip_to_view { 0.0 } else { 1e-6 };
        if clip.w <= min_w {
            return None;
        }
        // Check depth in camera space. With a distant far plane, clip.z can round
        // to clip.w even for anchors well beyond that plane.
        let depth = -(view * world).z;
        if clip_to_view
            && (!clip.is_finite()
                || clip.x.abs() > clip.w
                || clip.y.abs() > clip.w
                || !(self.near..=self.far).contains(&depth))
        {
            return None;
        }
        let ndc = clip / clip.w;
        Some(Vec3::new(
            (ndc.x * 0.5 + 0.5) * width,
            (0.5 - ndc.y * 0.5) * height,
            depth,
        ))
    }

    /// The size in pixels of an object `world_size` meters across at `world`, on an image
    /// `height` pixels high.
    pub fn pixel_size(&self, world: Vec3, world_size: f32, height: f32) -> f32 {
        if let Some(h) = self.ortho_height {
            world_size / h * height
        } else {
            let depth = (self.view_matrix() * world.extend(1.0)).z.abs().max(1e-4);
            world_size / (2.0 * depth * (deg(self.fov) * 0.5).tan()) * height
        }
    }
}
