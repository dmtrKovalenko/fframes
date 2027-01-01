use crate::{Rotate, Transform, animation::Animatable};

/// A 2D view of a group of SVG elements. Put screen-fixed elements outside the group.
///
/// Animate the camera before computing its transform. When the zoom changes during a pan,
/// interpolating the two endpoint translations would move the subject off its mark.
///
/// ```
/// # use fframes::{Escaped, Svgr, lazy_static, usvgr};
/// # fn main() {
/// use fframes::{Camera2D, Frame, animation::Easing, svgr, timeline};
///
/// let wide = Camera2D { center: (100.0, 50.0), ..Camera2D::default() };
/// let detail = Camera2D::fit_rect((130.0, 30.0, 40.0, 20.0), (200.0, 100.0), 0.0).unwrap();
/// let pan = timeline!(at 0.0 => 1.0, animate wide => detail, Easing::Linear);
///
/// let frame = Frame::new(15, 15, 30);
/// let camera = frame.animate(&pan);
/// let _scene = svgr!(
///     <svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
///         <g transform={camera.transform_at((100.0, 50.0))}>
///             <circle cx="150" cy="40" r="8" fill="red" />
///         </g>
///         <rect x="8" y="8" width="6" height="4" fill="blue" />
///     </svg>
/// );
/// # }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera2D {
    /// World point to place at the chosen screen position.
    pub center: (f64, f64),
    /// Screen units per world unit. Keep this positive even if a spring overshoots.
    pub zoom: f64,
    /// Clockwise camera rotation in degrees. The world turns counterclockwise.
    /// Angles interpolate as written, so use 360.0 for a full turn from 0.0.
    pub rotation: f64,
}

impl Default for Camera2D {
    fn default() -> Self {
        Self {
            center: (0.0, 0.0),
            zoom: 1.0,
            rotation: 0.0,
        }
    }
}

impl Camera2D {
    /// Place the camera center at `(screen_x, screen_y)` in the parent SVG coordinate system.
    /// This only transforms the group. Use an SVG clip path to limit it to a smaller viewport.
    pub fn transform_at(self, (screen_x, screen_y): (f64, f64)) -> Transform {
        // SVG applies scale first, so rotate around the scaled focus before translating it.
        let focus = (self.center.0 * self.zoom, self.center.1 * self.zoom);
        Transform {
            translate_x: screen_x - focus.0,
            translate_y: screen_y - focus.1,
            rotate: Rotate {
                angle: -self.rotation,
                origin: Some(focus),
            },
            scale: self.zoom.into(),
            ..Transform::default()
        }
    }

    /// Fit a world rectangle `(x, y, width, height)` inside a viewport at the given rotation.
    /// Place it with [`Self::transform_at`] at the viewport's center. To leave a margin,
    /// subtract twice that margin from the viewport width and height before fitting.
    ///
    /// Returns `None` for non-finite inputs, non-positive dimensions or zoom, or a non-finite
    /// translation when centered in the viewport. Keep coordinates within renderer precision.
    pub fn fit_rect(
        (x, y, width, height): (f64, f64, f64, f64),
        (view_width, view_height): (f64, f64),
        rotation: f64,
    ) -> Option<Self> {
        let dimensions = [width, height, view_width, view_height];
        if !dimensions.into_iter().all(|n| n.is_finite() && n > 0.0)
            || !rotation.is_finite()
            || !(x + width).is_finite()
            || !(y + height).is_finite()
        {
            return None;
        }

        let (sin, cos) = rotation.to_radians().sin_cos();
        let rotated_width = width * cos.abs() + height * sin.abs();
        let rotated_height = width * sin.abs() + height * cos.abs();
        let zoom = (view_width / rotated_width).min(view_height / rotated_height);
        let camera = Self {
            center: (x + width / 2.0, y + height / 2.0),
            zoom,
            rotation,
        };
        // The pivot rotation also contributes to the final matrix translation.
        let transform = camera.transform_at((view_width / 2.0, view_height / 2.0));
        let (tx, ty) = transform.map_point((0.0, 0.0));
        (zoom.is_finite() && zoom > 0.0 && tx.is_finite() && ty.is_finite()).then_some(camera)
    }
}

impl Animatable for Camera2D {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        Self {
            center: (
                self.center.0.apply_progress(&to.center.0, progress),
                self.center.1.apply_progress(&to.center.1, progress),
            ),
            zoom: self.zoom.apply_progress(&to.zoom, progress),
            rotation: self.rotation.apply_progress(&to.rotation, progress),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_abs_diff_eq;

    fn project(camera: Camera2D, x: f64, y: f64) -> (f64, f64) {
        camera.transform_at((80.0, 55.0)).map_point((x, y))
    }

    #[test]
    fn rotation_keeps_the_focus_fixed_and_turns_the_world_the_other_way() {
        let camera = Camera2D::fit_rect((60.0, 20.0, 20.0, 40.0), (200.0, 100.0), 90.0).unwrap();
        assert_abs_diff_eq!(camera.zoom, 5.0, epsilon = 1e-12);
        let (x, y) = project(camera, 76.0, 40.0);
        assert_abs_diff_eq!(x, 80.0, epsilon = 1e-10);
        assert_abs_diff_eq!(y, 25.0, epsilon = 1e-10);
    }

    #[test]
    fn a_rotated_fit_contains_all_four_corners_and_touches_a_pair_of_edges() {
        for (width, height) in [(140.0, 90.0), (90.0, 140.0)] {
            for angle in [-30.0, 0.0, 45.0, 90.0, 210.0] {
                let rect = (-20.0, 40.0, 80.0, 30.0);
                let camera = Camera2D::fit_rect(rect, (width, height), angle).unwrap();
                let mut extent = 0.0_f64;
                for x in [-20.0, 60.0] {
                    for y in [40.0, 70.0] {
                        let (u, v) = project(camera, x, y);
                        let dx = (u - 80.0).abs() / (width / 2.0);
                        let dy = (v - 55.0).abs() / (height / 2.0);
                        extent = extent.max(dx).max(dy);
                    }
                }
                assert_abs_diff_eq!(extent, 1.0, epsilon = 1e-10);
            }
        }
    }

    #[test]
    fn invalid_fits_have_no_camera() {
        let rect = (0.0, 0.0, 10.0, 5.0);
        let size = (20.0, 10.0);
        assert!(Camera2D::fit_rect(rect, size, f64::NAN).is_none());
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(Camera2D::fit_rect((0.0, 0.0, bad, 5.0), size, 0.0).is_none());
            assert!(Camera2D::fit_rect(rect, (20.0, bad), 0.0).is_none());
        }
        assert!(Camera2D::fit_rect((f64::MAX, 0.0, 1.0, 1.0), size, 0.0).is_none());
        let max = f64::MAX;
        let far = (-max, 0.0, max / 2.0, max);
        assert!(Camera2D::fit_rect(far, (max, max), 0.0).is_none());
        // The translation alone is finite, but rotating around the scaled
        // center overflows the translation of the composed SVG matrix.
        let remote = (1.5e308, 1.5e308, 1e307, 1e307);
        assert!(Camera2D::fit_rect(remote, (1.5e307, 1.5e307), 45.0).is_none());
    }
}
