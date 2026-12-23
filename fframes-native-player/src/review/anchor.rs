//! Keep a review attached to the first pen-down point in video coordinates.
use std::time::Duration;

use fframes_skia_renderer::skia_safe::{
    BlurStyle, Canvas, Color, Contains, MaskFilter, Point, Rect,
};

use super::view::{ACCENT, paint, stroke};
use super::{Comment, Mark};
use crate::controls::fade;

pub(super) const ARRIVAL: Duration = Duration::from_millis(460);
const GAP: f32 = 24.;

impl Comment {
    pub(super) fn pin(&self, picture: Rect) -> Point {
        self.point(picture, self.anchor[0], self.anchor[1])
    }

    // A short stroke near the edge can leave just enough space on the
    // opposite side of its origin if we wrap the message a little earlier.
    pub(super) fn side_width(&self, picture: Rect, area: Rect, min: f32, max: f32) -> f32 {
        let pin = self.pin(picture);
        let end_x = match self.annotations.first() {
            Some(Mark::Rect { x, width, .. }) => self.point(picture, x + width / 2, 0).x,
            Some(Mark::Stroke { points }) => self.point(picture, points[points.len() / 2][0], 0).x,
            _ => return max,
        };
        let room = if end_x < pin.x {
            area.right - pin.x - GAP
        } else {
            pin.x - area.left - GAP
        };
        if room >= min { max.min(room) } else { max }
    }

    // Prefer a short horizontal link near the first line. Try above and below too,
    // so a box drawn towards the right gets its comment on the left.
    pub(super) fn attached_rect(
        &self,
        picture: Rect,
        area: Rect,
        size: (f32, f32),
        occupied: impl Fn(Rect) -> bool,
    ) -> Option<Rect> {
        let pin = self.pin(picture);
        let (w, h) = size;
        let mut best = None;
        let mut lowest = f32::INFINITY;
        let mut consider = |x: f32, y: f32, preference: f32| {
            let card = Rect::from_xywh(
                x.max(area.left).min(area.right - w),
                y.max(area.top).min(area.bottom - h),
                w,
                h,
            );
            if occupied(card) {
                return;
            }
            let joint = attachment(pin, card);
            let distance = (joint.x - pin.x).hypot(joint.y - pin.y);
            let mut cost = preference + (distance - GAP).abs();
            if card.with_outset((13., 13.)).contains(pin) {
                cost += 5000.;
            }
            if cost >= lowest {
                return;
            }
            cost += self.obstruction(picture, card.with_outset((6., 6.)));
            if cost < lowest {
                lowest = cost;
                best = Some(card);
            }
        };
        for (offset, penalty) in [(24., 0.), (h / 2., 3.), (h - 24., 6.)] {
            consider(pin.x + GAP, pin.y - offset, penalty);
            consider(pin.x - GAP - w, pin.y - offset, penalty + 1.);
        }
        for (offset, penalty) in [(w / 2., 8.), (28., 10.), (w - 28., 10.)] {
            consider(pin.x - offset, pin.y - h - GAP, penalty);
            consider(pin.x - offset, pin.y + GAP, penalty + 1.);
        }
        // Two comments can share a corner. Stack the second one nearby when
        // clamping the usual four positions would put them on top of each other.
        for x in [pin.x + GAP, pin.x - GAP - w] {
            consider(x, pin.y.max(area.top) + h + 8., 40.);
            consider(x, pin.y.min(area.bottom) - 2. * h - 8., 40.);
        }
        best
    }

    fn obstruction(&self, picture: Rect, card: Rect) -> f32 {
        let mut cost = 0.;
        for mark in &self.annotations {
            match mark {
                &Mark::Rect {
                    x,
                    y,
                    width,
                    height,
                } => {
                    let a = self.point(picture, x, y);
                    let b = self.point(picture, x + width, y + height);
                    let mut overlap = Rect::from_ltrb(a.x, a.y, b.x, b.y);
                    if overlap.intersect(card) {
                        cost += 100. + (overlap.width() * overlap.height()).sqrt();
                    }
                }
                Mark::Stroke { points } => {
                    let hits = points
                        .iter()
                        .filter(|&&[x, y]| card.contains(self.point(picture, x, y)))
                        .count();
                    if hits > 0 {
                        cost += 100. + 300. * hits as f32 / points.len() as f32;
                    }
                }
            }
        }
        cost
    }
}

fn attachment(pin: Point, rect: Rect) -> Point {
    let corner = 16_f32.min(rect.width() * 0.4).min(rect.height() * 0.4);
    let mut joint = Point::new(
        pin.x.clamp(rect.left, rect.right),
        pin.y.clamp(rect.top, rect.bottom),
    );
    if pin.x < rect.left || pin.x > rect.right {
        joint.y = pin.y.clamp(rect.top + corner, rect.bottom - corner);
    } else {
        joint.x = pin.x.clamp(rect.left + corner, rect.right - corner);
    }
    joint
}

// An underdamped step with a single small overshoot. Apply the same transform
// to drawing and hit-testing, including during the first few animation frames.
#[derive(Clone, Copy)]
pub(super) struct Pop {
    pivot: Point,
    scale: f32,
}

impl Default for Pop {
    fn default() -> Self {
        Self {
            pivot: Point::default(),
            scale: 1.,
        }
    }
}

impl Pop {
    pub fn open(pivot: Point, t: f32) -> Self {
        let phase = 9.5 * t;
        let tail = (-0.88 * phase).exp() * (phase.cos() + 0.88 * phase.sin());
        let scale = if t >= 1. { 1. } else { 1. - 0.64 * tail };
        Self { pivot, scale }
    }

    pub fn apply(self, canvas: &Canvas) {
        canvas.translate((self.pivot.x, self.pivot.y));
        canvas.scale((self.scale, self.scale));
        canvas.translate((-self.pivot.x, -self.pivot.y));
    }

    pub fn local(self, point: Point) -> Point {
        self.pivot + (point - self.pivot) * (1. / self.scale)
    }

    pub fn screen(self, point: Point) -> Point {
        self.pivot + (point - self.pivot) * self.scale
    }

    pub fn rect(self, rect: Rect) -> Rect {
        let a = self.screen(Point::new(rect.left, rect.top));
        Rect::from_xywh(
            a.x,
            a.y,
            rect.width() * self.scale,
            rect.height() * self.scale,
        )
    }
}

pub(super) fn progress(elapsed: Duration) -> f32 {
    (elapsed.as_secs_f32() / ARRIVAL.as_secs_f32()).min(1.)
}

pub(super) fn ramp(t: f32, start: f32, end: f32) -> f32 {
    let x = ((t - start) / (end - start)).clamp(0., 1.);
    x * x * (3. - 2. * x)
}

pub(super) fn link(canvas: &Canvas, pin: Point, rect: Rect, alpha: f32, t: f32) {
    let end = attachment(pin, rect);
    let tip = pin + (end - pin) * ramp(t, 0., 0.27);
    canvas.draw_line(pin, tip, &stroke(fade(Color::BLACK.with_a(110), alpha), 4.));
    canvas.draw_line(pin, tip, &stroke(fade(ACCENT, alpha), 2.));
    dot(canvas, pin, alpha, t);
}

pub(super) fn dot(canvas: &Canvas, pin: Point, alpha: f32, t: f32) {
    if t < 1. {
        let wave = 1. - (1. - t).powi(3);
        canvas.draw_circle(
            pin,
            8. + 23. * wave,
            &stroke(fade(ACCENT, alpha * (1. - t)), 2.),
        );
    }
    canvas.draw_circle(pin, 10., &paint(fade(ACCENT.with_a(55), alpha)));
    canvas.draw_circle(pin, 7., &paint(fade(Color::BLACK.with_a(140), alpha)));
    canvas.draw_circle(pin, 6., &paint(fade(Color::WHITE, alpha)));
    canvas.draw_circle(pin, 4.5, &paint(fade(ACCENT, alpha)));
}

// Avoid allocating offscreen layers once an animation has settled.
pub(super) fn layer(canvas: &Canvas, rect: Rect, alpha: f32) {
    if alpha >= 1. {
        canvas.save();
    } else {
        canvas.save_layer_alpha_f(rect, alpha);
    }
}

pub(super) fn surface(canvas: &Canvas, rect: Rect, radius: f32, color: Color) {
    let mut shadow = paint(Color::BLACK.with_a(85));
    shadow.set_mask_filter(MaskFilter::blur(BlurStyle::Normal, 8., false));
    canvas.draw_round_rect(rect.with_offset((0., 5.)), radius, radius, &shadow);
    canvas.draw_round_rect(rect, radius, radius, &paint(color));
    canvas.draw_round_rect(rect, radius, radius, &stroke(Color::WHITE.with_a(48), 1.));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Action, Review};
    use fframes::TimelineIndex;
    use std::time::Instant;

    fn draft(point: Point) -> Review {
        let mut review = Review::new(Instant::now());
        review.picture = Rect::from_wh(1000., 600.);
        review.begin(
            "test",
            (1000, 600),
            100,
            &TimelineIndex::new(30, 300, None),
            point,
        );
        review
    }

    #[test]
    fn reverse_drag_keeps_the_original_corner_through_resize_and_undo() {
        let mut review = draft(Point::new(640., 320.));
        review.press(Point::new(640., 320.), true);
        review.move_to(Some(Point::new(420., 140.)));
        review.release(winit::event::MouseButton::Left);
        let note = review.active().unwrap();
        let area = review.picture;
        let pin = note.pin(area);
        let rect = note
            .attached_rect(area, area, (264., 74.), |_| false)
            .unwrap();
        assert_eq!(pin, Point::new(640., 320.));
        assert!((rect.left - pin.x - GAP).abs() < 0.01);
        assert_eq!(
            note.pin(Rect::from_xywh(10., 15., 500., 300.)),
            Point::new(330., 175.)
        );
        review.press(Point::new(90., 105.), false);
        review.move_to(Some(Point::new(160., 110.)));
        review.release(winit::event::MouseButton::Left);
        review.act(Action::Undo);
        assert_eq!(review.active().unwrap().pin(area), pin);
        review.act(Action::Undo);
        assert_eq!(review.active().unwrap().pin(area), pin);
        review.press(Point::new(200., 240.), false);
        assert_eq!(review.active().unwrap().pin(area), pin);
    }

    #[test]
    fn edge_pins_flip_inward_and_a_second_card_finds_a_free_side() {
        for (x, y) in [(0., 0.), (999., 0.), (0., 599.), (999., 599.), (500., 300.)] {
            let review = draft(Point::new(x, y));
            let note = review.active().unwrap();
            let area = review.picture.with_inset((10., 10.));
            let place = |other: Option<Rect>| {
                note.attached_rect(review.picture, area, (230., 56.), |r| {
                    other.is_some_and(|o| o.intersects(r))
                })
                .unwrap()
            };
            let a = place(None);
            let b = place(Some(a));
            assert!(!a.intersects(b));
            for card in [a, b] {
                assert!(area.contains(card));
                assert!(!card.contains(Point::new(x, y)));
            }
        }
    }

    #[test]
    fn short_notes_keep_a_valid_link_during_the_whole_spring() {
        let pin = Point::new(90., 50.);
        let rect = Rect::from_xywh(114., 26., 154., 56.);
        for step in 0..=60 {
            let pop = Pop::open(pin, step as f32 / 60.);
            let joint = attachment(pin, pop.rect(rect));
            assert!(joint.x.is_finite() && joint.y.is_finite());
            let button = rect.center();
            let local = pop.local(pop.screen(button));
            assert!((button.x - local.x).abs() < 0.001 && (button.y - local.y).abs() < 0.001);
        }
    }
}
