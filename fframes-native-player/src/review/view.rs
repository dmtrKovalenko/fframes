use std::time::Instant;

use fframes_skia_renderer::skia_safe::{
    Canvas, Color, Contains, Paint, PaintCap, PaintJoin, PaintStyle, PathBuilder, Point, Rect,
};

use winit::event::MouseButton;

use super::anchor::{self, Pop, ramp};
use super::{Action, Comment, Feedback, Mark, Mode, Review};
use crate::controls::{Controls, fade};

pub(super) const ACCENT: Color = Color::from_rgb(255, 116, 48);
pub(super) const MUTED: Color = Color::from_rgb(177, 181, 192);
const SURFACE: Color = Color::from_rgb(32, 33, 38);
pub(super) const INSET: Color = Color::from_rgb(24, 25, 30);

pub(super) fn paint(color: Color) -> Paint {
    let mut p = Paint::default();
    p.set_anti_alias(true).set_color(color);
    p
}

pub(super) fn stroke(color: Color, width: f32) -> Paint {
    let mut p = paint(color);
    p.set_style(PaintStyle::Stroke)
        .set_stroke_width(width)
        .set_stroke_cap(PaintCap::Round)
        .set_stroke_join(PaintJoin::Round);
    p
}

impl Comment {
    pub(super) fn point(&self, picture: Rect, x: u32, y: u32) -> Point {
        Point::new(
            picture.left + x as f32 * picture.width() / self.width as f32,
            picture.top + y as f32 * picture.height() / self.height as f32,
        )
    }

    pub(super) fn draw_marks(
        &self,
        canvas: &Canvas,
        picture: Rect,
        alpha: f32,
        pending: Option<&Mark>,
    ) {
        if self.annotations.is_empty() && pending.is_none() {
            return;
        }
        let point = |x, y| self.point(picture, x, y);
        let shadow = fade(Color::BLACK.with_a(150), alpha);
        let accent = fade(ACCENT, alpha);
        let selection = Color::from_rgb(46, 142, 255);
        canvas.save();
        canvas.clip_rect(picture, None, false);
        for mark in self.annotations.iter().chain(pending) {
            match mark {
                &Mark::Rect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    let a = point(x, y);
                    let b = point(x + width, y + height);
                    let rect = Rect::from_ltrb(a.x, a.y, b.x, b.y);
                    canvas.draw_rect(rect, &paint(fade(selection.with_a(62), alpha)));
                    canvas.draw_rect(rect, &stroke(fade(selection, alpha), 1.25));
                }
                Mark::Stroke { points } => {
                    let mut path = PathBuilder::new();
                    path.move_to(point(points[0][0], points[0][1]));
                    for &[x, y] in &points[1..] {
                        path.line_to(point(x, y));
                    }
                    let path = path.detach();
                    canvas.draw_path(&path, &stroke(shadow, 5.));
                    canvas.draw_path(&path, &stroke(accent, 3.));
                }
            }
        }
        canvas.restore();
    }
}

impl Review {
    pub fn caret(&self) -> Point {
        self.transform.screen(self.editor.caret)
    }

    pub fn scroll(&mut self, dy: f64) {
        self.editor.scroll(dy);
    }

    pub(super) fn field(&self) -> Rect {
        let p = self.panel;
        Rect::from_ltrb(
            p.left + 3.,
            p.top + 5.,
            p.right - if self.editing() { 38. } else { 3. },
            p.bottom - 5.,
        )
    }

    // The only action in a draft appears once there's something to submit.
    fn send_button(&self) -> Option<Rect> {
        let Mode::Draft(note) = &self.mode else {
            return None;
        };
        let p = self.panel;
        (!note.text.trim().is_empty() || !note.annotations.is_empty())
            .then(|| Rect::from_xywh(p.right - 39., p.top + 5., 34., 34.))
    }

    pub(super) fn action_at(&self, point: Point) -> Option<Action> {
        (self.panel.contains(point) && self.send_button()?.contains(point)).then_some(Action::Send)
    }

    fn draw_button(&self, canvas: &Canvas) {
        let Some(rect) = self.send_button() else {
            return;
        };
        let hover = self
            .pointer
            .is_some_and(|pt| rect.contains(self.transform.local(pt)));
        let c = rect.center();
        let (x, y) = (c.x, c.y);
        canvas.draw_circle(c, 13., &paint(if hover { Color::WHITE } else { ACCENT }));
        let ink = stroke(INSET, 1.8);
        canvas.draw_line((x, y + 5.5), (x, y - 5.), &ink);
        canvas.draw_line((x - 5., y), (x, y - 5.), &ink);
        canvas.draw_line((x + 5., y), (x, y - 5.), &ink);
    }

    pub fn draw(
        &mut self,
        canvas: &Canvas,
        controls: &Controls,
        bounds: Rect,
        frame: usize,
        now: Instant,
    ) {
        let dim = self.backdrop.value(now);
        if dim > 0. {
            canvas.draw_rect(bounds, &paint(fade(Color::BLACK.with_a(25), dim)));
        }
        let Some(note) = self.active() else { return };
        if note.frame != frame {
            return;
        }
        let pin = note.pin(self.picture);
        let pending = self
            .gesture
            .as_ref()
            .and_then(|gesture| gesture.mark.as_ref());
        note.draw_marks(canvas, self.picture, 1., pending);
        // A right drag shows only the marks. Reveal the input on release.
        if self
            .gesture
            .as_ref()
            .is_some_and(|gesture| gesture.button == MouseButton::Right)
        {
            return;
        }
        let t = anchor::progress(now.saturating_duration_since(self.reveal));
        if now < self.reveal {
            anchor::dot(canvas, pin, 1., 1.);
            return;
        }
        let drawing = pending.is_some();
        let editing = self.editing();
        let safe = bounds.with_inset((10., 10.));
        if safe.width() < 100. || safe.height() < 45. {
            return;
        }
        let width = note.side_width(self.picture, safe, 274., safe.width().min(310.));
        let font = controls.font(false, 1.);
        let multiline = note.text.contains('\n')
            || font.measure_str(&note.text, None).0 > width - if editing { 65. } else { 30. };
        let tip = match self.feedback {
            Some((Feedback::Input(message), _)) => Some(message),
            _ if editing
                && self
                    .archive
                    .as_ref()
                    .is_some_and(|archive| archive.incomplete) =>
            {
                Some(super::archive::STOPPED)
            }
            _ if editing && note.annotations.is_empty() && !multiline => {
                Some("Feel free to draw something for a model")
            }
            _ => None,
        };
        let height = if multiline { 83. } else { 45. } + if tip.is_some() { 20. } else { 0. };
        let alpha;
        if drawing {
            // Keep the field still as it vanishes, even as the stroke crosses it.
            anchor::dot(canvas, pin, 1., 1.);
            alpha = 1. - ramp(t, 0., 0.21);
            if alpha <= 0. || self.panel.is_empty() {
                return;
            }
        } else {
            let size = (width, safe.height().min(height));
            let Some(panel) = note.attached_rect(self.picture, safe, size, |_| false) else {
                return;
            };
            self.panel = panel;
            self.transform = Pop::open(pin, t);
            anchor::link(canvas, pin, self.transform.rect(panel), 1., t);
            alpha = ramp(t, 0., 0.27);
        }
        let p = self.panel;
        canvas.save();
        self.transform.apply(canvas);
        anchor::layer(canvas, p.with_outset((26., 26.)), alpha);
        anchor::surface(canvas, p, 14., SURFACE);
        canvas.clip_rect(p, None, false);
        let text_t = if drawing { 1. } else { ramp(t, 0.08, 0.42) };
        anchor::layer(canvas, p, text_t);
        canvas.translate((0., 4. * (1. - text_t)));
        let mut field = self.field();
        if tip.is_some() {
            field.bottom -= 20.;
        }
        let text = match &self.mode {
            Mode::Draft(note) => &note.text,
            Mode::Sent(i) => &self.comments[*i].text,
            Mode::Closed => unreachable!(),
        };
        if text.is_empty() && self.editor.preedit.is_empty() {
            let hint = if editing {
                "Add a comment…"
            } else {
                "Annotation"
            };
            canvas.draw_str(
                hint,
                (field.left + 15., field.top + 22.),
                &font,
                &paint(MUTED),
            );
        }
        self.editor.draw(canvas, &font, field, text, editing);
        self.draw_button(canvas);
        canvas.restore();
        if let Some(tip) = tip {
            let progress = if drawing { 1. } else { ramp(t, 0.23, 0.7) };
            let small = controls.font(false, 12. / 14.);
            canvas.draw_str(
                tip,
                (p.left + 15., p.bottom - 15. + 4. * (1. - progress)),
                &small,
                &paint(fade(MUTED, progress)),
            );
        }
        canvas.restore();
        canvas.restore();
    }
    /// Shows the result of Copy all over the picture unless its button is visible.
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
        if copy_button.is_some_and(|rect| bounds.contains(rect) && !panel.intersects(rect)) {
            return;
        }
        let font = controls.font(true, 1.);
        let width = font.measure_str(message, None).0 + 2. * PAD;
        // The timeline toggle is at the top right. Move below an open note.
        let mut rect = Rect::from_xywh(bounds.left + PAD, bounds.top + PAD, width, HEIGHT);
        if panel.intersects(rect) {
            rect = rect.with_offset((0., bounds.height() - HEIGHT - 2. * PAD));
        }
        anchor::surface(canvas, rect, 10., INSET);
        let baseline = rect.top + HEIGHT.midpoint(font.metrics().1.cap_height);
        canvas.draw_str(
            message,
            (rect.left + PAD, baseline),
            &font,
            &paint(Color::WHITE),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes::TimelineIndex;
    use fframes_skia_renderer::skia_safe::surfaces;

    #[test]
    fn drawing_is_available_from_the_empty_field_and_keeps_the_click_anchor() {
        let mut surface = surfaces::raster_n32_premul((960, 540)).unwrap();
        let controls = Controls::new();
        let timeline = TimelineIndex::new(30, 300, None);
        for width in [320., 450., 960.] {
            let mut review = Review::new(Instant::now());
            let bounds = Rect::from_wh(width, 540.);
            review.picture = bounds;
            let pin = Point::new(width - 10., 240.);
            review.begin("test", (width as u32, 540), 10, &timeline, pin);
            let now = Instant::now() + std::time::Duration::from_secs(1);
            review.draw(surface.canvas(), &controls, bounds, 10, now);
            assert!(review.send_button().is_none());
            assert!(bounds.contains(review.panel));
            assert!(!review.panel.contains(pin));
            let next_stroke = Point::new(review.panel.right - 22., review.panel.top + 22.);
            review.press(pin, false);
            review.move_to(Some(review.panel.center()));
            review.release(winit::event::MouseButton::Left);
            let note = review.active().unwrap();
            assert_eq!(note.pin(bounds), pin);
            assert!(matches!(&note.annotations[..], [Mark::Stroke { .. }]));
            assert_eq!(review.press(next_stroke, false), None);
            review.move_to(Some(pin));
            review.release(winit::event::MouseButton::Left);
            assert_eq!(review.active().unwrap().annotations.len(), 2);
            review.commit("First line\nSecond\nThird\nLast");
            review.draw(
                surface.canvas(),
                &controls,
                bounds,
                10,
                Instant::now() + std::time::Duration::from_secs(1),
            );
            let target = review.send_button().unwrap().center();
            assert_eq!(review.press(target, false), Some(Action::Send));
            review.send(std::io::sink());
            review.view(0);
            review.draw(
                surface.canvas(),
                &controls,
                bounds,
                10,
                Instant::now() + std::time::Duration::from_secs(1),
            );
            assert!(review.send_button().is_none());
            assert_eq!(review.press(review.panel.center(), false), None);
        }
    }
    #[test]
    fn copy_result_shows_over_the_picture_only_without_a_visible_button() {
        let controls = Controls::new();
        let bounds = Rect::from_wh(320., 240.);
        let button = Rect::from_xywh(6., 165., 101., 23.);
        let mut review = Review::new(Instant::now());
        review.status(Feedback::Export("Copied all"));
        let shown = |review: &Review, button| {
            let mut surface = surfaces::raster_n32_premul((320, 240)).unwrap();
            surface.canvas().clear(Color::BLACK);
            review.draw_copy_feedback(surface.canvas(), &controls, bounds, button);
            let pixels = surface.peek_pixels().unwrap();
            (0..240).any(|y| (0..320).any(|x| pixels.get_color((x, y)).r() > 160))
        };
        assert!(!shown(&review, Some(button)));
        assert!(shown(&review, None));
        review.panel = button;
        assert!(shown(&review, Some(button)));
    }
}
