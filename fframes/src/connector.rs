use std::fmt::Write as _;

/// The outer bounds of one node, in the same SVG coordinates as its [`Connector`].
#[derive(Clone, Copy, Debug)]
pub struct ConnectorBounds {
    cx: f64,
    cy: f64,
    rx: f64,
    ry: f64,
    ellipse: bool,
}

impl ConnectorBounds {
    /// An axis-aligned rectangle, given its top left corner and size as in SVG.
    pub fn rect(x: f32, y: f32, width: f32, height: f32) -> Self {
        let rx = f64::from(width) / 2.;
        let ry = f64::from(height) / 2.;
        Self {
            cx: f64::from(x) + rx,
            cy: f64::from(y) + ry,
            rx,
            ry,
            ellipse: false,
        }
    }

    /// An axis-aligned ellipse, given its center and radii. Use equal radii for a circle.
    pub fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Self {
        Self {
            cx: cx.into(),
            cy: cy.into(),
            rx: rx.into(),
            ry: ry.into(),
            ellipse: true,
        }
    }

    fn valid(self) -> bool {
        [self.cx, self.cy, self.rx, self.ry]
            .into_iter()
            .all(f64::is_finite)
            && self.rx > 0.
            && self.ry > 0.
    }

    // Each supporting line gives a (distance, slope) pair in the connector's
    // coordinates. A flat end of half-width w clears the entire node if its
    // center is at least distance + slope * w from the node's center.
    fn supports(self, (x, y): (f64, f64)) -> impl Iterator<Item = (f64, f64)> + Clone {
        let (a, b) = (self.rx, self.ry);
        let lines = if self.ellipse {
            // Tangent at the intersection with the center line, and the
            // perpendicular tangent for wide ends on very flat ellipses.
            let span = (a * y).hypot(b * x);
            let radius = a * b / span;
            let slope = x * y * (a * a - b * b).abs() / (span * span);
            [
                Some((radius, slope)),
                Some(((a * x).hypot(b * y), 0.)),
                None,
            ]
        } else {
            // Either face, or the line through the far corner perpendicular
            // to the connector. A parallel face gives +infinity.
            [
                Some((a / x, y / x)),
                Some((b / y, x / y)),
                Some((a * x + b * y, 0.)),
            ]
        };
        lines.into_iter().flatten()
    }
}

/// A straight line or arrow between two nodes, clipped to keep their interiors visible.
///
/// Pass both nodes' current bounds in the same coordinate system. Include any
/// node outlines in the bounds or leave space for them with [`Self::gap`].
/// The result is the `d` attribute of a **filled** SVG path. Leave its stroke
/// off, as the path includes the width of the shaft and any arrowhead.
///
/// ```rust
/// use fframes::{Connector, ConnectorBounds, svgr};
///
/// let (x, y) = (240., 90.);
/// let arrow = Connector::between(
///     ConnectorBounds::rect(10., 20., 80., 40.),
///     ConnectorBounds::ellipse(x, y, 32., 20.),
/// )
/// .gap(5.)
/// .arrow(3., 14., 12.)
/// .map(|d| svgr!(<path d={d} fill="#00abc2" stroke="none"/>));
/// let diagram = svgr!(
///     <g fill="none" stroke="white">
///         <rect x="10" y="20" width="80" height="40"/>
///         <ellipse cx={x} cy={y} rx="32" ry="20"/>
///         {arrow}
///     </g>
/// );
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Connector {
    from: ConnectorBounds,
    to: ConnectorBounds,
    gap: f64,
}

impl Connector {
    /// Connect the centers of two nodes, showing only the part between their edges.
    pub fn between(from: ConnectorBounds, to: ConnectorBounds) -> Self {
        Self { from, to, gap: 0. }
    }

    /// Leave extra space along the line at each end, in SVG units. Defaults to zero.
    /// Even with no gap, a wide connector may stop short of a curved or slanted
    /// boundary to keep its corners outside.
    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap.into();
        self
    }

    /// SVG path data for a line with flat ends and the given full width.
    ///
    /// Returns `None` for non-finite inputs, non-positive sizes, negative gaps or
    /// if the bounds and gaps leave no visible line.
    pub fn line(self, width: f32) -> Option<String> {
        self.path(width, 0., width)
    }

    /// SVG path data for an arrow pointing towards the second node.
    ///
    /// Both widths are full widths. The head must be at least as wide as the shaft.
    /// Short arrows shrink the head and shaft width together. Invalid inputs and
    /// hidden connectors return `None` as for [`Self::line`].
    pub fn arrow(self, width: f32, head_length: f32, head_width: f32) -> Option<String> {
        if head_length <= 0. || head_width < width {
            return None;
        }
        self.path(width, head_length, head_width)
    }

    fn path(self, width: f32, head_length: f32, head_width: f32) -> Option<String> {
        if !self.from.valid()
            || !self.to.valid()
            || !self.gap.is_finite()
            || self.gap < 0.
            || ![width, head_length, head_width]
                .into_iter()
                .all(f32::is_finite)
            || width <= 0.
        {
            return None;
        }
        let dx = self.to.cx - self.from.cx;
        let dy = self.to.cy - self.from.cy;
        let distance = dx.hypot(dy);
        if distance == 0. {
            return None;
        }
        let (ux, uy) = (dx / distance, dy / distance);
        let direction = (ux.abs(), uy.abs());
        let shaft = f64::from(width) / 2.;
        let wing = f64::from(head_width) / 2.;
        let length = f64::from(head_length);
        let from = self.from.supports(direction);
        let to = self.to.supports(direction);
        let tolerance = 8. * f64::EPSILON * distance;
        let mut scale = 1.;
        if length > 0. {
            // Fit the head between a pair of supporting lines. At the source
            // the wings need space, at the target either the tip or a wing
            // is limiting. All three dimensions shrink by the same factor.
            let mut fit = 0_f64;
            for (left, left_slope) in from.clone() {
                for (right, right_slope) in to.clone() {
                    let room = distance - left - right - 2. * self.gap;
                    if room > tolerance {
                        let needed = left_slope * wing + length.max(right_slope * wing);
                        fit = fit.max(room / needed);
                    }
                }
            }
            if fit == 0. {
                return None;
            }
            scale = fit.min(1.);
        }
        let start = self.gap
            + from
                .map(|(d, slope)| d + slope * shaft * scale)
                .fold(f64::INFINITY, f64::min);
        let tip = distance
            - self.gap
            - to.map(|(d, slope)| d + (slope * wing - length).max(0.) * scale)
                .fold(f64::INFINITY, f64::min);
        if tip - start <= tolerance {
            return None;
        }
        let base = tip - length * scale;
        let vertices = if length > 0. { 7 } else { 4 };
        let mut path = String::with_capacity(vertices * 24);
        let mut vertex = |along: f64, across: f64| {
            let x = (self.from.cx + along * ux - across * scale * uy) as f32;
            let y = (self.from.cy + along * uy + across * scale * ux) as f32;
            if !x.is_finite() || !y.is_finite() {
                return None;
            }
            let command = if path.is_empty() { 'M' } else { 'L' };
            write!(path, "{command}{x} {y}").ok()
        };
        vertex(start, -shaft)?;
        vertex(base, -shaft)?;
        if length > 0. {
            vertex(base, -wing)?;
            vertex(tip, 0.)?;
            vertex(base, wing)?;
        }
        vertex(base, shaft)?;
        vertex(start, shaft)?;
        path.push('Z');
        Some(path)
    }
}

#[cfg(test)]
mod tests;
