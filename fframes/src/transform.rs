use usvgr::svgtree::{SvgAttributeValue, svgrtypes};

use crate::animation::Animatable;

/// An animatable SVG transform for `transform={...}` in `svgr!`.
///
/// The SVG list is `translate rotate scale skewX skewY`. A point passes through
/// those operations from right to left, with translation last. For a different
/// order, nest groups or write the SVG transform list as a string.
///
/// ```rust
/// use fframes::{Transform, svgr};
///
/// let card = Transform {
///     rotate: 45.0.into(),
///     ..Transform::translate(50, 40)
/// };
/// let corner = card.map_point((20.0, 10.0));
/// let scene = svgr!(
///     <svg xmlns="http://www.w3.org/2000/svg" width="100" height="80">
///         <g transform={card}><rect width="20" height="10" /></g>
///         <circle cx={corner.0} cy={corner.1} r="2" fill="red" />
///     </svg>
/// );
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Transform {
    pub translate_x: f64,
    pub translate_y: f64,
    pub rotate: Rotate,
    pub scale: Scale,
    pub skew_x: f64,
    pub skew_y: f64,
}

impl Transform {
    /// Create a new only translation transform
    pub fn translate(x: impl Into<f64>, y: impl Into<f64>) -> Self {
        Transform {
            translate_x: x.into(),
            translate_y: y.into(),
            ..Default::default()
        }
    }

    /// Create a new only rotation transform
    pub fn rotate(angle: impl Into<Rotate>) -> Self {
        Transform {
            rotate: angle.into(),
            ..Default::default()
        }
    }

    /// Create a new only scale transform
    pub fn scale(factor: impl Into<Scale>) -> Self {
        Transform {
            scale: factor.into(),
            ..Default::default()
        }
    }

    /// Create a new only skewX/skewY transformation
    pub fn skew(x: impl Into<f64>, y: impl Into<f64>) -> Self {
        Transform {
            skew_x: x.into(),
            skew_y: y.into(),
            ..Default::default()
        }
    }

    /// Maps a local point into its parent's SVG coordinates. For nested groups,
    /// apply the innermost transform first, as in `parent.map_point(child.map_point(p))`.
    ///
    /// This uses the same matrix as `transform={...}`, including [`Rotate::origin`].
    /// Separate SVG attributes such as `transform-origin` and `viewBox` are outside
    /// this calculation. A zero scale collapses points. Non-finite inputs or
    /// overflow can produce non-finite coordinates.
    pub fn map_point(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let m = self.matrix();
        (m.a * x + m.c * y + m.e, m.b * x + m.d * y + m.f)
    }

    /// Maps a point from the parent's coordinates back into this group's local space.
    /// Returns `None` for a singular transform or a non-finite inverse calculation.
    ///
    /// To attach a line in one group to a moving point in a sibling group, map
    /// the point to their shared parent and then into the line's group.
    ///
    /// ```rust
    /// use fframes::Transform;
    ///
    /// let target = Transform::translate(40, 20);
    /// let lines = Transform::scale(2.0);
    /// let anchor = target.map_point((8.0, 4.0));
    /// assert_eq!(lines.unmap_point(anchor), Some((24.0, 12.0)));
    /// ```
    pub fn unmap_point(&self, (x, y): (f64, f64)) -> Option<(f64, f64)> {
        // A collapsed axis can leave a small nonzero determinant after rounding
        // when both rotation and skew mix the axes.
        if self.scale.x == 0.0 || self.scale.y == 0.0 {
            return None;
        }
        let m = self.matrix();
        // A tiny uniform scale can underflow the inverse numerators even
        // when the determinant is nonzero. Normalize before multiplying.
        // With unequal scales, skew or rotation can put the smaller values
        // together in either a row or a column. Keep that direction intact.
        let rows = (m.a.abs().max(m.c.abs()), m.b.abs().max(m.d.abs()));
        let cols = (m.a.abs().max(m.b.abs()), m.c.abs().max(m.d.abs()));
        let ((rx, ry), (sx, sy)) = if rows.0.min(rows.1) < cols.0.min(cols.1) {
            (rows, (1.0, 1.0))
        } else {
            ((1.0, 1.0), cols)
        };
        let (a, b) = (m.a / (rx * sx), m.b / (ry * sx));
        let (c, d) = (m.c / (rx * sy), m.d / (ry * sy));
        let det = a * d - b * c;
        if det == 0.0 || !det.is_finite() {
            return None;
        }
        let (dx, dy) = ((x - m.e) / rx, (y - m.f) / ry);
        let local_x = (d * dx - c * dy) / det / sx;
        let local_y = (a * dy - b * dx) / det / sy;
        (local_x.is_finite() && local_y.is_finite()).then_some((local_x, local_y))
    }
}

impl Animatable for Transform {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        Transform {
            translate_x: self.translate_x.apply_progress(&to.translate_x, progress),
            translate_y: self.translate_y.apply_progress(&to.translate_y, progress),
            rotate: Rotate {
                angle: self.rotate.angle.apply_progress(&to.rotate.angle, progress),
                origin: match (self.rotate.origin, to.rotate.origin) {
                    (Some((x, y)), Some((target_x, target_y))) => Some((
                        x.apply_progress(&target_x, progress),
                        y.apply_progress(&target_y, progress),
                    )),
                    (from, to) => from.or(to),
                },
            },
            scale: Scale {
                x: self.scale.x.apply_progress(&to.scale.x, progress),
                y: self.scale.y.apply_progress(&to.scale.y, progress),
            },
            skew_x: self.skew_x.apply_progress(&to.skew_x, progress),
            skew_y: self.skew_y.apply_progress(&to.skew_y, progress),
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct Rotate {
    pub angle: f64,
    /// Two explicit origins interpolate with the angle. A single origin
    /// stays fixed throughout the rotation.
    pub origin: Option<(f64, f64)>,
}

impl From<f32> for Rotate {
    fn from(angle: f32) -> Self {
        Rotate {
            angle: f64::from(angle),
            origin: None,
        }
    }
}

impl From<f64> for Rotate {
    fn from(angle: f64) -> Self {
        Rotate {
            angle,
            origin: None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Scale {
    pub x: f64,
    pub y: f64,
}

impl Default for Scale {
    fn default() -> Self {
        Scale { x: 1.0, y: 1.0 }
    }
}

impl From<f64> for Scale {
    fn from(value: f64) -> Self {
        Scale { x: value, y: value }
    }
}

impl From<f32> for Scale {
    fn from(value: f32) -> Self {
        Scale {
            x: f64::from(value),
            y: f64::from(value),
        }
    }
}

impl From<(f64, f64)> for Scale {
    fn from((x, y): (f64, f64)) -> Self {
        Scale { x, y }
    }
}

#[inline(never)]
fn multiply(ts1: &svgrtypes::Transform, ts2: &svgrtypes::Transform) -> svgrtypes::Transform {
    svgrtypes::Transform {
        a: ts1.a * ts2.a + ts1.c * ts2.b,
        b: ts1.b * ts2.a + ts1.d * ts2.b,
        c: ts1.a * ts2.c + ts1.c * ts2.d,
        d: ts1.b * ts2.c + ts1.d * ts2.d,
        e: ts1.a * ts2.e + ts1.c * ts2.f + ts1.e,
        f: ts1.b * ts2.e + ts1.d * ts2.f + ts1.f,
    }
}

impl Transform {
    fn matrix(&self) -> svgrtypes::Transform {
        let Self {
            translate_x,
            translate_y,
            scale,
            rotate,
            skew_x,
            skew_y,
        } = *self;
        let mut final_transform = svgrtypes::Transform::default();

        // Apply translate transformation
        if translate_x != 0.0 || translate_y != 0.0 {
            final_transform = multiply(
                &final_transform,
                &svgrtypes::Transform {
                    a: 1.0,
                    b: 0.0,
                    c: 0.0,
                    d: 1.0,
                    e: translate_x,
                    f: translate_y,
                },
            );
        }

        // Apply rotation transformation
        if rotate.angle != 0.0 {
            let rotate_rad = rotate.angle.to_radians();
            let cos_angle = rotate_rad.cos();
            let sin_angle = rotate_rad.sin();

            if let Some((ox, oy)) = rotate.origin {
                final_transform = multiply(
                    &final_transform,
                    &svgrtypes::Transform {
                        a: 1.0,
                        b: 0.0,
                        c: 0.0,
                        d: 1.0,
                        e: ox,
                        f: oy,
                    },
                );

                final_transform = multiply(
                    &final_transform,
                    &svgrtypes::Transform {
                        a: cos_angle,
                        b: sin_angle,
                        c: -sin_angle,
                        d: cos_angle,
                        e: 0.0,
                        f: 0.0,
                    },
                );

                final_transform = multiply(
                    &final_transform,
                    &svgrtypes::Transform {
                        a: 1.0,
                        b: 0.0,
                        c: 0.0,
                        d: 1.0,
                        e: -ox,
                        f: -oy,
                    },
                );
            } else {
                // Simple rotation around origin
                final_transform = multiply(
                    &final_transform,
                    &svgrtypes::Transform {
                        a: cos_angle,
                        b: sin_angle,
                        c: -sin_angle,
                        d: cos_angle,
                        e: 0.0,
                        f: 0.0,
                    },
                );
            }
        }

        // Apply scale transformation
        if scale.x != 1.0 || scale.y != 1.0 {
            final_transform = multiply(
                &final_transform,
                &svgrtypes::Transform {
                    a: scale.x,
                    b: 0.0,
                    c: 0.0,
                    d: scale.y,
                    e: 0.0,
                    f: 0.0,
                },
            );
        }

        // Apply skewX transformation
        if skew_x != 0.0 {
            final_transform = multiply(
                &final_transform,
                &svgrtypes::Transform {
                    a: 1.0,
                    b: 0.0,
                    c: skew_x.to_radians().tan(),
                    d: 1.0,
                    e: 0.0,
                    f: 0.0,
                },
            );
        }

        // Apply skewY transformation
        if skew_y != 0.0 {
            final_transform = multiply(
                &final_transform,
                &svgrtypes::Transform {
                    a: 1.0,
                    b: skew_y.to_radians().tan(),
                    c: 0.0,
                    d: 1.0,
                    e: 0.0,
                    f: 0.0,
                },
            );
        }

        final_transform
    }
}

impl From<Transform> for SvgAttributeValue<'static> {
    fn from(transform: Transform) -> Self {
        Self::Transform(transform.matrix())
    }
}

impl std::fmt::Display for Transform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut first = true;

        if self.translate_x != 0.0 || self.translate_y != 0.0 {
            write!(f, "translate({} {})", self.translate_x, self.translate_y)?;
            first = false;
        }

        if self.rotate.angle != 0.0 {
            if !first {
                write!(f, " ")?;
            }
            first = false;

            if let Some((rotate_origin_x, rotate_origin_y)) = self.rotate.origin {
                write!(
                    f,
                    "rotate({} {} {})",
                    self.rotate.angle, rotate_origin_x, rotate_origin_y
                )?;
            } else {
                write!(f, "rotate({})", self.rotate.angle)?;
            }
        }

        if self.scale.x != 1.0 || self.scale.y != 1.0 {
            if !first {
                write!(f, " ")?;
            }
            first = false;

            if self.scale.x == self.scale.y {
                write!(f, "scale({})", self.scale.x)?;
            } else {
                write!(f, "scale({} {})", self.scale.x, self.scale.y)?;
            }
        }

        if self.skew_x != 0.0 {
            if !first {
                write!(f, " ")?;
            }
            first = false;

            write!(f, "skewX({})", self.skew_x)?;
        }

        if self.skew_y != 0.0 {
            if !first {
                write!(f, " ")?;
            }

            write!(f, "skewY({})", self.skew_y)?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use approx::assert_relative_eq;

    #[test]
    fn point_mapping_uses_svg_order_and_the_rotation_pivot() {
        let transform = Transform {
            rotate: Rotate {
                angle: 90.0,
                origin: Some((5.0, 7.0)),
            },
            scale: (-2.0, 3.0).into(),
            skew_x: 45.0,
            skew_y: -45.0,
            ..Transform::translate(30, 8)
        };
        // (2,4) -> (2,2) -> (4,2) -> (-8,6) -> (6,-6) -> (36,2).
        let (x, y) = transform.map_point((2.0, 4.0));
        assert_relative_eq!(x, 36.0, epsilon = 1e-10);
        assert_relative_eq!(y, 2.0, epsilon = 1e-10);
        let (x, y) = transform.unmap_point((36.0, 2.0)).unwrap();
        assert_relative_eq!(x, 2.0, epsilon = 1e-10);
        assert_relative_eq!(y, 4.0, epsilon = 1e-10);
    }

    #[test]
    fn point_inverse_avoids_underflow_and_overflow_in_intermediate_products() {
        let point = (1e-10, -2e-10);
        for transform in [
            Transform::scale(1e-160),
            Transform::scale(1e200),
            Transform::scale((-1e-200, 1e200)),
            Transform {
                skew_x: 45.0,
                ..Transform::scale((1e200, 1e-200))
            },
            Transform {
                skew_y: 45.0,
                ..Transform::scale((1e-200, 1e200))
            },
        ] {
            let (x, y) = transform.unmap_point(transform.map_point(point)).unwrap();
            assert_relative_eq!(x, point.0, epsilon = 0.0, max_relative = 1e-12);
            assert_relative_eq!(y, point.1, epsilon = 0.0, max_relative = 1e-12);
        }
    }

    #[test]
    fn point_inverse_distinguishes_small_scales_from_collapsed_axes() {
        let small = Transform::scale(1e-12);
        let (x, y) = small.unmap_point((2e-12, -3e-12)).unwrap();
        assert_relative_eq!(x, 2.0);
        assert_relative_eq!(y, -3.0);
        let collapsed = Transform {
            rotate: 50.0.into(),
            skew_y: 44.0,
            ..Transform::scale((0.0, 2.0))
        };
        assert_eq!(collapsed.unmap_point((0.0, 0.0)), None);
        assert_eq!(
            Transform::scale((2.0, 0.0)).map_point((2.0, 4.0)),
            (4.0, 0.0)
        );
        assert_eq!(Transform::default().unmap_point((f64::NAN, 1.0)), None);
        assert_eq!(
            Transform::scale(f64::INFINITY).unmap_point((1.0, 1.0)),
            None
        );
    }

    #[test]
    fn transform_translate_only() {
        let transform = Transform {
            translate_x: 10.0,
            translate_y: 20.0,
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        assert_relative_eq!(t.a, 1.0);
        assert_relative_eq!(t.b, 0.0);
        assert_relative_eq!(t.c, 0.0);
        assert_relative_eq!(t.d, 1.0);
        assert_relative_eq!(t.e, 10.0);
        assert_relative_eq!(t.f, 20.0);
    }

    #[test]
    fn transform_scale_only() {
        let transform = Transform {
            scale: Scale::from((2.0, 3.0)),
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        assert_relative_eq!(t.a, 2.0);
        assert_relative_eq!(t.b, 0.0);
        assert_relative_eq!(t.c, 0.0);
        assert_relative_eq!(t.d, 3.0);
        assert_relative_eq!(t.e, 0.0);
        assert_relative_eq!(t.f, 0.0);
    }

    #[test]
    fn transform_rotate_only() {
        let transform = Transform {
            rotate: Rotate::from(90.0),
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        assert_relative_eq!(t.a, 0.0, epsilon = 1e-10);
        assert_relative_eq!(t.b, 1.0);
        assert_relative_eq!(t.c, -1.0);
        assert_relative_eq!(t.d, 0.0, epsilon = 1e-10);
        assert_relative_eq!(t.e, 0.0);
        assert_relative_eq!(t.f, 0.0);
    }

    #[test]
    fn transform_rotate_with_origin() {
        let transform = Transform {
            rotate: Rotate {
                angle: 30.0,
                origin: Some((10.0, 20.0)),
            },
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        assert_relative_eq!(t.a, 0.866_025_403_784_438_7, epsilon = 1e-10);
        assert_relative_eq!(t.b, 0.499_999_999_999_999_94, epsilon = 1e-10);
        assert_relative_eq!(t.c, -0.499_999_999_999_999_94, epsilon = 1e-10);
        assert_relative_eq!(t.d, 0.866_025_403_784_438_7, epsilon = 1e-10);
        assert_relative_eq!(t.e, 11.339_745_962_155_611, epsilon = 1e-10);
        assert_relative_eq!(t.f, -2.320_508_075_688_774_6, epsilon = 1e-10);
    }

    #[test]
    fn rotation_matrix_preserves_the_interpolated_pivot() {
        let from = Transform::rotate(Rotate {
            angle: 90.0,
            origin: Some((-20.0, 30.0)),
        });
        let to = Transform::rotate(Rotate {
            angle: 90.0,
            origin: Some((60.0, -10.0)),
        });
        // A spring can overshoot. The pivot follows the same progress as the angle.
        for (progress, x, y) in [(0.25, 0.0, 20.0), (0.5, 20.0, 10.0), (1.25, 80.0, -20.0)] {
            let SvgAttributeValue::Transform(t) = from.apply_progress(&to, progress).into() else {
                panic!("Expected a transform attribute");
            };
            assert_relative_eq!(t.a * x + t.c * y + t.e, x, epsilon = 1e-10);
            assert_relative_eq!(t.b * x + t.d * y + t.f, y, epsilon = 1e-10);
        }
    }

    #[test]
    fn translate_and_scale() {
        let transform = Transform {
            translate_x: 10.0,
            translate_y: 20.0,
            scale: Scale::from((2.0, 3.0)),
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        assert_relative_eq!(t.a, 2.0);
        assert_relative_eq!(t.b, 0.0);
        assert_relative_eq!(t.c, 0.0);
        assert_relative_eq!(t.d, 3.0);
        assert_relative_eq!(t.e, 10.0);
        assert_relative_eq!(t.f, 20.0);
    }

    #[test]
    fn translate_rotate_scale() {
        let transform = Transform {
            translate_x: 10.0,
            translate_y: 20.0,
            rotate: Rotate::from(90.0),
            scale: Scale::from(2.0),
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        // Scaling and rotation leave the origin fixed. Translation comes last.
        let x = 0.0;
        let y = 0.0;
        let new_x = t.a * x + t.c * y + t.e;
        let new_y = t.b * x + t.d * y + t.f;

        assert_relative_eq!(new_x, 10.0, epsilon = 1e-10);
        assert_relative_eq!(new_y, 20.0, epsilon = 1e-10);
    }

    #[test]
    fn skew_transformations() {
        let transform = Transform {
            skew_x: 45.0,
            skew_y: 30.0,
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        // Check skew values
        assert_relative_eq!(t.c, 1.0, epsilon = 1e-10);
        assert_relative_eq!(t.b, 0.57735, epsilon = 1e-5);
    }

    #[test]
    fn translate_sclae_skew() {
        let transform = Transform {
            translate_x: 25.,
            translate_y: 215.,
            scale: 2.0.into(),
            skew_x: 45.0,
            ..Default::default()
        };

        let SvgAttributeValue::Transform(t) = transform.into() else {
            panic!("Expected a transform attribute");
        };

        assert_relative_eq!(t.a, 2.0, epsilon = 1e-10);
        assert_relative_eq!(t.b, 0., epsilon = 1e-10);
        assert_relative_eq!(t.c, 1.999_999_999_999_999_8, epsilon = 1e-10);
        assert_relative_eq!(t.d, 2.0, epsilon = 1e-10);
        assert_relative_eq!(t.e, 25.0, epsilon = 1e-10);
        assert_relative_eq!(t.f, 215.0, epsilon = 1e-10);
    }
}
