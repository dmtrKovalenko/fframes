//! A keyboard reference for the preview. Draw in logical pixels above the player chrome.

use fframes_skia_renderer::skia_safe::{Canvas, Color, Font, Paint, Rect};

use super::{BRAND_HOVER, Controls, HAIRLINE, SURFACE_ELEVATED, TEXT, TEXT_SECONDARY};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ShortcutPage {
    Playback,
    Review,
}

const PLAYBACK: [(&str, &str); 9] = [
    ("Play or pause", "Space"),
    ("Seek one second", "Left / Right or h / l"),
    ("Step one frame", ", / . or j / k"),
    ("Previous / next scene", "[ / ]"),
    ("First / last frame", "Home / End or g / G"),
    ("Jump to 0-90%", "0-9"),
    ("Loop / full screen", "r / f"),
    ("Timeline / focus", "t / Shift+T (windowed)"),
    ("Toggle dock / quit", "b / Esc"),
];

const REVIEW: [(&str, &str); 9] = [
    ("Start a comment", "Right-click"),
    ("Draw a rectangle", "Shift+right-drag"),
    ("Send comment", "Enter"),
    ("New line", "Shift+Enter"),
    (
        "Undo / redo",
        if cfg!(target_os = "macos") {
            "Cmd+Z / Cmd+Shift+Z"
        } else {
            "Ctrl+Z / Ctrl+Shift+Z"
        },
    ),
    ("Discard or close", "Esc"),
    ("Browse notes", "Click marker, Left / Right"),
    ("Play from open note", "Space"),
    (
        "Copy all sent notes",
        if cfg!(target_os = "macos") {
            "Cmd+Shift+C"
        } else {
            "Ctrl+Shift+C"
        },
    ),
];

const TO_PLAYBACK: &str = "Tab   Playback shortcuts";
const TO_REVIEW: &str = "Tab   Review shortcuts";
const CLOSE: &str = "Esc   Close";

// Keep the same width across pages. The widest pair needs 14px of side
// padding on each edge and a 16px gutter, even with a wide system font.
fn sheet_width(body: &Font, keys: &Font) -> f32 {
    let footer = keys
        .measure_str(TO_PLAYBACK, None)
        .0
        .max(keys.measure_str(TO_REVIEW, None).0)
        + keys.measure_str(CLOSE, None).0;
    PLAYBACK
        .iter()
        .chain(&REVIEW)
        .map(|(action, key)| body.measure_str(action, None).0 + keys.measure_str(key, None).0)
        .fold(footer, f32::max)
        .max(256.)
        + 44.
}

impl ShortcutPage {
    pub fn next(self) -> Self {
        match self {
            Self::Playback => Self::Review,
            Self::Review => Self::Playback,
        }
    }

    pub fn draw(self, canvas: &Canvas, controls: &Controls, bounds: Rect) {
        if bounds.is_empty() {
            return;
        }
        let (title, next, rows) = match self {
            Self::Playback => ("Playback shortcuts", TO_REVIEW, &PLAYBACK),
            Self::Review => ("Review shortcuts", TO_PLAYBACK, &REVIEW),
        };
        let body = controls.font(false, 13. / 14.);
        let keys = controls.font(true, 13. / 14.);
        let heading = controls.font(true, 15. / 14.);
        let width = sheet_width(&body, &keys);
        let scale = (bounds.width() / (width + 20.))
            .min(bounds.height() / 240.)
            .min(1.25);
        let mut paint = Paint::default();
        paint
            .set_anti_alias(true)
            .set_color(Color::BLACK.with_a(140));
        canvas.draw_rect(bounds, &paint);
        canvas.save();
        canvas.translate((
            bounds.center_x() - width * scale / 2.,
            bounds.center_y() - 110. * scale,
        ));
        canvas.scale((scale, scale));
        let panel = Rect::from_wh(width, 220.);
        canvas.draw_round_rect(panel, 14., 14., paint.set_color(SURFACE_ELEVATED));
        for y in [30., 193.] {
            canvas.draw_rect(
                Rect::from_xywh(14., y, width - 28., 1.),
                paint.set_color(HAIRLINE),
            );
        }
        canvas.draw_str(title, (14., 21.), &heading, paint.set_color(TEXT));
        for (i, &(action, key)) in rows.iter().enumerate() {
            let y = 45. + 17. * i as f32;
            canvas.draw_str(action, (14., y), &body, paint.set_color(TEXT_SECONDARY));
            let x = width - 14. - keys.measure_str(key, None).0;
            canvas.draw_str(key, (x, y), &keys, paint.set_color(TEXT));
        }
        canvas.draw_str(next, (14., 211.), &keys, paint.set_color(BRAND_HOVER));
        let x = width - 14. - keys.measure_str(CLOSE, None).0;
        canvas.draw_str(CLOSE, (x, 211.), &keys, paint.set_color(TEXT));
        canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes_skia_renderer::skia_safe::surfaces;

    #[test]
    fn both_columns_and_page_controls_fit_the_smallest_window_at_either_scale() {
        let controls = Controls::new();
        let width = sheet_width(
            &controls.font(false, 13. / 14.),
            &controls.font(true, 13. / 14.),
        );
        let fit = 320. / (width + 20.);
        for page in [ShortcutPage::Playback, ShortcutPage::Review] {
            for scale in [1, 2] {
                let mut surface = surfaces::raster_n32_premul((320 * scale, 240 * scale)).unwrap();
                let canvas = surface.canvas();
                canvas.clear(Color::BLACK);
                canvas.scale((scale as f32, scale as f32));
                page.draw(canvas, &controls, Rect::from_wh(320., 240.));
                let pixels = surface.peek_pixels().unwrap();
                let text = |left, right, baseline: i32| {
                    let baseline = 120. + (baseline - 110) as f32 * fit;
                    let top = (baseline - 12. * fit).floor() as i32;
                    (top * scale..baseline.ceil() as i32 * scale).any(|y| {
                        (left * scale..right * scale).any(|x| pixels.get_color((x, y)).r() > 130)
                    })
                };
                assert!(text(20, 200, 21));
                for y in (45..=181).step_by(17).chain([211]) {
                    assert!(text(20, 80, y), "{page:?} left row at {y}");
                    assert!(text(240, 300, y), "{page:?} right row at {y}");
                }
            }
        }
    }
}
