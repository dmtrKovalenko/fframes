//! Keep Copy all feedback visible when its button is hidden or covered by a review.

use fframes_skia_renderer::skia_safe::{Canvas, Color, Contains, Rect};

use super::view::{INSET, paint};
use super::{Feedback, Review, anchor};
use crate::controls::Controls;

impl Review {
    pub fn draw_copy_feedback(
        &self,
        canvas: &Canvas,
        controls: &Controls,
        bounds: Rect,
        copy_button: Option<Rect>,
    ) {
        const PAD: f32 = 12.;
        const HEIGHT: f32 = 30.;

        let Some((Feedback::Export(message), _)) = self.feedback else {
            return;
        };
        let panel = self.transform.rect(self.panel);
        if bounds.is_empty()
            || copy_button.is_some_and(|rect| bounds.contains(rect) && !panel.intersects(rect))
        {
            return;
        }

        let font = controls.font(true, 1.);
        let width = font.measure_str(message, None).0 + 2. * PAD;
        let scale = (bounds.width() / (width + 2. * PAD))
            .min(bounds.height() / (HEIGHT + 2. * PAD))
            .min(1.);
        // Leave the timeline toggle at the top right and the draft field clear.
        let x = bounds.left + PAD * scale;
        let mut y = bounds.top + PAD * scale;
        let rect = Rect::from_xywh(x, y, width * scale, HEIGHT * scale);
        if panel.intersects(rect) {
            y = bounds.bottom - (HEIGHT + PAD) * scale;
        }

        canvas.save();
        canvas.translate((x, y));
        canvas.scale((scale, scale));
        anchor::surface(canvas, Rect::from_wh(width, HEIGHT), 10., INSET);
        let baseline = HEIGHT.midpoint(font.metrics().1.cap_height);
        canvas.draw_str(message, (PAD, baseline), &font, &paint(Color::WHITE));
        canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use fframes::TimelineIndex;
    use fframes_skia_renderer::skia_safe::{Point, surfaces};

    use super::*;
    use crate::studio::{Studio, StudioLayout};

    // Find the white text, ignoring the dark background and translucent border.
    fn message_top(
        review: &Review,
        controls: &Controls,
        size: (i32, i32),
        scale: f32,
        copy_button: Option<Rect>,
    ) -> Option<i32> {
        let (width, height) = size;
        let mut surface = surfaces::raster_n32_premul(size).unwrap();
        let canvas = surface.canvas();
        canvas.clear(Color::BLACK);
        canvas.scale((scale, scale));
        let bounds = Rect::from_wh(width as f32 / scale, height as f32 / scale);
        review.draw_copy_feedback(canvas, controls, bounds, copy_button);
        let pixels = surface.peek_pixels().unwrap();
        (0..height).find(|&y| (0..width).any(|x| pixels.get_color((x, y)).r() > 160))
    }

    #[test]
    fn copy_result_appears_only_without_a_visible_button_until_feedback_expires() {
        let controls = Controls::new();
        let mut review = Review::new(Instant::now());
        let button = Rect::from_xywh(6., 165., 101., 23.);
        let top = |review: &Review, button| message_top(review, &controls, (320, 240), 1., button);
        review.status(Feedback::Input("Copy failed"));
        assert_eq!(top(&review, None), None);
        for message in ["Copied all", "Copy failed"] {
            review.status(Feedback::Export(message));
            assert_eq!(review.copy_label(), message);
            assert_eq!(top(&review, Some(button)), None);
            assert!(top(&review, Some(button.with_offset((0., 60.)))).is_some());
            assert!((12..42).contains(&top(&review, None).unwrap()));
            assert!(message_top(&review, &controls, (86, 48), 1., None).is_some());
            assert!(review.expire_feedback(review.feedback_until().unwrap()));
            assert_eq!(top(&review, None), None);
        }
    }

    #[test]
    fn multiline_draft_covering_the_compact_button_shows_the_result_over_the_picture() {
        let controls = Controls::new();
        let timeline = fframes::ResolvedRenderingTimeline {
            audio_map: None,
            scenes: None,
            duration_in_frames: 90,
        };
        let time = fframes::TimeBase {
            fps: 30,
            sample_rate: 44100,
        };
        let model = Studio::new(time, &timeline, None, 0, 320. / 136.);
        let ui = StudioLayout::new(320., 240., model.tracks(), model.video_aspect, None).unwrap();
        let mut review = Review::new(Instant::now());
        review.picture = ui.stage;
        let pin = Point::new(160., 99.);
        review.begin("test", (320, 136), 2, &model.index, pin);
        review.commit("submitted");
        review.send(std::io::sink());
        review.begin("test", (320, 136), 2, &model.index, pin);
        review.commit("unsent\ndraft");
        review.status(Feedback::Export("Copied all"));

        let mut surface = surfaces::raster_n32_premul((320, 240)).unwrap();
        let canvas = surface.canvas();
        canvas.clear(Color::BLACK);
        let bounds = Rect::from_wh(320., 240.);
        let settled = Instant::now() + std::time::Duration::from_secs(1);
        review.draw(canvas, &controls, bounds, 2, settled);
        let button = ui.copy_button(&review).unwrap();
        assert!(review.panel_contains(button.center()));
        review.draw_copy_feedback(canvas, &controls, bounds, Some(button));
        let pixels = surface.peek_pixels().unwrap();
        assert!((12..42).any(|y| (12..140).any(|x| pixels.get_color((x, y)).r() > 160)));
    }

    #[test]
    fn copy_result_avoids_an_open_draft_at_double_scale() {
        let controls = Controls::new();
        let mut review = Review::new(Instant::now());
        review.picture = Rect::from_wh(320., 240.);
        review.begin(
            "test",
            (320, 240),
            2,
            &TimelineIndex::new(30, 90, None),
            Point::new(40., 60.),
        );
        review.commit("unsent");
        review.panel = Rect::from_xywh(10., 10., 300., 45.);
        review.status(Feedback::Export("Copied all"));
        let y = message_top(&review, &controls, (640, 480), 2., None).unwrap();
        assert!((396..456).contains(&y));
        assert_eq!(review.active().unwrap().text, "unsent");
    }
}
