//! A preview guide for edges that may be covered by another player's controls.

use fframes_skia_renderer::skia_safe::{Canvas, ClipOp, Color, Paint, PaintStyle, Rect};

use crate::error::{PlayerError, PlayerResult};

const VARIABLE: &str = "FFRAMES_PREVIEW_SAFE_AREA";

#[derive(Clone, Copy)]
pub(crate) struct SafeArea {
    // Normalized coordinates within the picture, independent of window size and DPI.
    bounds: Rect,
    visible: bool,
}

impl SafeArea {
    pub(crate) fn configured() -> PlayerResult<Option<Self>> {
        let Some(value) = std::env::var_os(VARIABLE) else {
            return Ok(None);
        };
        let guide = value.to_str().and_then(Self::parse).ok_or_else(|| {
            PlayerError::Window(format!(
                "{VARIABLE} expects left,top,right,bottom margins as nonnegative fractions, \
                 e.g. 0.06,0.12,0.18,0.24. Opposite margins must add up to less than 1."
            ))
        })?;
        Ok(Some(guide))
    }

    fn parse(value: &str) -> Option<Self> {
        let mut fields = value.split(',');
        let mut margins = [0_f32; 4];
        for margin in &mut margins {
            *margin = fields.next()?.trim().parse().ok()?;
            if !margin.is_finite() || *margin < 0. {
                return None;
            }
        }
        let [left, top, right, bottom] = margins;
        if fields.next().is_some() || left + right >= 1. || top + bottom >= 1. {
            return None;
        }
        Some(Self {
            bounds: Rect::from_ltrb(left, top, 1. - right, 1. - bottom),
            visible: true,
        })
    }

    pub(crate) fn toggle(&mut self) {
        self.visible = !self.visible;
    }

    pub(super) fn draw(&self, canvas: &Canvas, picture: Rect, scale: f32) {
        if !self.visible {
            return;
        }
        let safe = Rect::from_ltrb(
            picture.left + picture.width() * self.bounds.left,
            picture.top + picture.height() * self.bounds.top,
            picture.left + picture.width() * self.bounds.right,
            picture.top + picture.height() * self.bounds.bottom,
        );

        // One mask, including corners. Keep the entire guide outside the safe area.
        canvas.save();
        canvas.clip_rect(picture, None, false);
        canvas.clip_rect(safe, ClipOp::Difference, false);
        canvas.draw_color(Color::BLACK.with_a(104), None);
        let mut rim = Paint::default();
        rim.set_style(PaintStyle::Stroke).set_anti_alias(true);
        for (width, color) in [(4., Color::BLACK), (2., Color::WHITE)] {
            rim.set_color(color.with_a(212))
                .set_stroke_width(width * scale);
            canvas.draw_rect(safe, &rim);
        }
        canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes_skia_renderer::skia_safe::surfaces;

    #[test]
    fn margins_must_leave_a_nonempty_picture() {
        assert!(SafeArea::parse("0, 0, 0, 0").is_some());
        for invalid in [
            "",
            "0.1,0.2,0.3",
            "0.1,0.2,,0.3",
            "0,0,0,0,",
            "10%,0,0,0",
            "NaN,0,0,0",
            "0,0,inf,0",
            "0,0,0,-0.1",
            "0.1,0,0.9,0",
            "0,0.35,0,0.7",
        ] {
            assert!(SafeArea::parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn rim_contrasts_with_light_and_dark_footage_and_leaves_the_canvas_unclipped() {
        let guide = SafeArea::parse("0.2,0,0,0").unwrap();
        let mut surface = surfaces::raster_n32_premul((100, 100)).unwrap();
        let picture = Rect::from_wh(100., 100.);
        for background in [Color::BLACK, Color::WHITE] {
            surface.canvas().clear(background);
            guide.draw(surface.canvas(), picture, 1.);
            let pixels = surface.peek_pixels().unwrap();
            assert!(pixels.get_color((18, 50)).r() < 60);
            assert!(pixels.get_color((19, 50)).r() > 200);
            assert_eq!(pixels.get_color((20, 50)), background);

            // Subsequent UI must still be able to paint over the picture.
            surface.canvas().draw_color(Color::RED, None);
            assert_eq!(
                surface.peek_pixels().unwrap().get_color((50, 50)),
                Color::RED
            );
        }
    }

    #[test]
    fn guide_only_shades_the_four_margins_of_the_fitted_picture() {
        let mut guide = SafeArea::parse("0.1, 0.2, 0.3, 0.4").unwrap();
        let mut surface = surfaces::raster_n32_premul((320, 320)).unwrap();
        for (width, height, scale) in [(100., 200., 1.), (200., 100., 1.5), (200., 200., 2.)] {
            let picture = Rect::from_xywh(40., 50., width, height);
            let canvas = surface.canvas();
            canvas.clear(Color::WHITE);
            guide.draw(canvas, picture, scale);
            let pixels = surface.peek_pixels().unwrap();
            let at = |x: f32, y: f32| {
                pixels.get_color(((40. + x * width) as i32, (50. + y * height) as i32))
            };
            let shade = at(0.05, 0.1);
            assert_ne!(shade, Color::WHITE);
            for (x, y) in [(0.05, 0.4), (0.5, 0.1), (0.8, 0.4), (0.5, 0.8)] {
                assert_eq!(at(x, y), shade);
            }
            for (x, y) in [(-0.1, 0.5), (1.1, 0.5), (0.1, 0.2), (0.69, 0.59)] {
                assert_eq!(at(x, y), Color::WHITE);
            }

            guide.toggle();
            surface.canvas().clear(Color::WHITE);
            guide.draw(surface.canvas(), picture, scale);
            assert_eq!(
                surface.peek_pixels().unwrap().get_color((45, 60)),
                Color::WHITE
            );
            guide.toggle();
        }
    }
}
