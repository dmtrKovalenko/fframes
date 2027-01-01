//! Review overlays follow video time, including paused frames and backwards seeks.

use std::ops::Range;
use std::time::Instant;

use fframes::TimelineIndex;
use fframes_skia_renderer::skia_safe::{Canvas, Color, Contains, Font, Point, Rect};
use unicode_segmentation::UnicodeSegmentation;

use super::anchor;
use super::view::{INSET, paint};
use super::{Comment, Review};
use crate::controls::Controls;
use crate::motion::Easing;

const RADIUS_SECONDS: usize = 5;
const FADE_SECONDS: f32 = 1.2;
const LINE_HEIGHT: f32 = 18.;

pub(super) fn window(timeline: &TimelineIndex, frame: usize) -> Range<usize> {
    let radius = timeline.fps.max(1).saturating_mul(RADIUS_SECONDS);
    let mut start = frame.saturating_sub(radius);
    let mut end = frame
        .saturating_add(radius)
        .saturating_add(1)
        .min(timeline.duration_in_frames);
    // A transition note belongs to the intersection of its scenes. In a gap,
    // stop at either neighboring scene instead of carrying the note across it.
    let mut in_scene = false;
    for scene in timeline.scenes_at(frame) {
        in_scene = true;
        start = start.max(scene.frames.start);
        end = end.min(scene.frames.end);
    }
    if !in_scene {
        for scene in &timeline.scenes {
            if scene.frames.end <= frame {
                start = start.max(scene.frames.end);
            } else if scene.frames.start > frame {
                end = end.min(scene.frames.start);
            }
        }
    }
    start..end
}

impl Comment {
    fn opacity(&self, frame: usize) -> f32 {
        if !self.visible.contains(&frame) {
            return 0.;
        }
        if frame == self.frame {
            return 1.;
        }
        // Compress each ramp independently near a cut. Even a one-frame
        // scene shows its note at full opacity on the annotated frame.
        let boundary = if frame < self.frame {
            self.visible.start
        } else {
            self.visible.end - 1
        };
        let span = (self.frame.abs_diff(boundary) as f32).min(self.fps as f32 * FADE_SECONDS);
        let t = (frame.abs_diff(boundary) as f32 / span).min(1.);
        t * t * (3. - 2. * t)
    }
}

pub(super) struct Card {
    index: usize,
    rect: Rect,
    lines: Vec<String>,
    alpha: f32,
    displayed: Rect,
}

impl Review {
    pub fn card_at(&self, point: Point) -> Option<usize> {
        self.cards
            .iter()
            .find(|card| card.displayed.contains(point) && card.alpha > 0.1)
            .map(|card| card.index)
    }

    pub fn draw_playback(
        &mut self,
        canvas: &Canvas,
        controls: &Controls,
        frame: usize,
        dock_top: f32,
        now: Instant,
    ) {
        let mut area = self.picture;
        area.bottom = area.bottom.min(dock_top);
        let margin = (area.width() * 0.025).clamp(6., 18.);
        area = area.with_inset((margin, margin));
        // Retain the text layout and position while the note is visible. A second
        // comment fading in or out should never shift the one being read.
        if area != self.card_area {
            self.cards.clear();
            self.card_area = area;
        }
        if self.picture.is_empty() {
            return;
        }
        self.cards.retain_mut(|card| {
            card.alpha = self.comments[card.index].opacity(frame);
            card.alpha > 0.
        });
        let font = controls.font(false, 1.);
        for (index, note) in self.comments.iter().enumerate().rev() {
            let alpha = note.opacity(frame);
            if alpha <= 0. {
                continue;
            }
            note.draw_marks(canvas, self.picture, alpha, None);
            if self.cards.iter().any(|card| card.index == index) {
                continue;
            }
            if area.width() >= 105.
                && area.height() >= 46.
                && let Some(card) = self.place_card(index, &font, alpha)
            {
                self.cards.push(card);
            } else {
                anchor::dot(canvas, note.pin(self.picture), alpha, 1.);
            }
        }

        for card in &mut self.cards {
            let note = &self.comments[card.index];
            let pin = note.pin(self.picture);
            let just_sent = self
                .submitted
                .filter(|_| card.index + 1 == self.comments.len());
            // Playback follows video time. Submission also animates while paused.
            let mut t = 1.;
            card.displayed = card.rect;
            if let Some((at, source)) = just_sent {
                t = anchor::progress(now.saturating_duration_since(at));
                if !source.is_empty() && source.intersects(card.rect) && t < 0.75 {
                    // Keep the edge by the pin fixed as the composer folds into a note.
                    let weight = Easing::TRAVEL.apply(t / 0.75);
                    let blend = |a: f32, b: f32| a + (b - a) * weight;
                    card.displayed = Rect::from_ltrb(
                        blend(source.left, card.rect.left),
                        blend(source.top, card.rect.top),
                        blend(source.right, card.rect.right),
                        blend(source.bottom, card.rect.bottom),
                    );
                }
            }
            anchor::link(canvas, pin, card.displayed, card.alpha, t);
            card.draw(canvas, &font, t);
        }
    }

    fn place_card(&self, index: usize, font: &Font, alpha: f32) -> Option<Card> {
        let area = self.card_area;
        let note = &self.comments[index];
        let available = area.width().min(310.);
        let max_width = note.side_width(self.picture, area, 180., available);
        let max_lines = (((area.height() - 20.) / LINE_HEIGHT) as usize).clamp(1, 3);
        let mut lines = wrap(&note.text, font, max_width - 28., max_lines);
        // Avoid leaving one short word on its own if a more even pair fits.
        if lines.len() == 2 && !note.text.contains('\n') && !lines[1].ends_with('…') {
            let target = font.measure_str(note.text.trim(), None).0 * 0.62;
            let balanced = wrap(&note.text, font, target, 3);
            if balanced.len() == 2 {
                lines = balanced;
            }
        }
        let width = lines
            .iter()
            .map(|s| font.measure_str(s, None).0 + 28.)
            .fold(72., f32::max)
            .min(max_width);
        let height = (20. + LINE_HEIGHT * lines.len() as f32).min(area.height());
        let occupied = |rect| {
            self.cards
                .iter()
                .any(|card| card.rect.with_outset((7., 7.)).intersects(rect))
        };
        let mut rect = note.attached_rect(self.picture, area, (width, height), occupied);
        // Crowded frames use the remaining edge slots.
        let mut y = area.bottom - height;
        while rect.is_none() && y >= area.top {
            rect = [area.left, area.right - width]
                .into_iter()
                .map(|x| Rect::from_xywh(x, y, width, height))
                .find(|&r| !occupied(r));
            y -= height + 8.;
        }
        let rect = rect?;
        Some(Card {
            index,
            rect,
            displayed: rect,
            lines,
            alpha,
        })
    }
}

impl Card {
    fn draw(&self, canvas: &Canvas, font: &Font, t: f32) {
        let rect = self.displayed;
        anchor::layer(canvas, rect.with_outset((24., 24.)), self.alpha);
        anchor::surface(canvas, rect, 13., INSET.with_a(249));
        canvas.clip_rect(rect.with_inset((4., 4.)), None, false);
        anchor::layer(canvas, rect, 0.55 + 0.45 * anchor::ramp(t, 0., 0.34));
        let x = rect.left + 14.;
        let y = rect.top + 24.;
        for (i, line) in self.lines.iter().enumerate() {
            canvas.draw_str(
                line,
                (x, y + i as f32 * LINE_HEIGHT),
                font,
                &paint(Color::WHITE),
            );
        }
        canvas.restore();
        canvas.restore();
    }
}

// Keep the full message in the clickable review, even on narrow portrait frames.
fn wrap(text: &str, font: &Font, width: f32, limit: usize) -> Vec<String> {
    let mut rest = text.trim();
    if rest.is_empty() {
        return vec!["Annotation".into()];
    }
    let mut lines = Vec::new();
    while !rest.is_empty() && lines.len() < limit {
        let mut end = 0;
        let mut space = None;
        let mut advance = 0.;
        for (offset, g) in rest.grapheme_indices(true) {
            if g.ends_with('\n') {
                break;
            }
            if g.trim().is_empty() {
                space = Some(offset);
            }
            advance += font.measure_str(g, None).0;
            if advance > width && end > 0 {
                end = space.unwrap_or(end);
                break;
            }
            end = offset + g.len();
        }
        let mut line = rest[..end].trim_end().to_owned();
        rest = rest[end..].trim_start();
        if lines.len() + 1 == limit && !rest.is_empty() {
            let room = width - font.measure_str("…", None).0;
            while font.measure_str(&line, None).0 > room {
                let Some((i, _)) = line.grapheme_indices(true).next_back() else {
                    break;
                };
                line.truncate(i);
            }
            line.push('…');
        }
        lines.push(line);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use fframes::TimelineScene;
    use fframes_skia_renderer::skia_safe::surfaces;

    fn timeline(scenes: &[Range<usize>]) -> TimelineIndex {
        let mut time = TimelineIndex::new(24, 1000, None);
        for (index, frames) in scenes.iter().enumerate() {
            time.scenes.push(TimelineScene {
                name: format!("Scene {index}"),
                full_name: String::new(),
                index,
                frames: frames.clone(),
            });
        }
        time
    }

    fn note(time: &TimelineIndex, frame: usize) -> Review {
        let mut review = Review::new(Instant::now());
        review.picture = Rect::from_xywh(10., 20., 640., 360.);
        review.begin("demo", (1920, 1080), frame, time, Point::new(450., 100.));
        review.commit("Hold this beat");
        review.send(std::io::sink());
        review
    }

    #[test]
    fn five_seconds_each_way_and_symmetric_when_seeking_without_scenes() {
        let review = note(&timeline(&[]), 300);
        let comment = &review.comments[0];
        assert_eq!(comment.visible, 180..421);
        assert!(comment.opacity(179) == 0. && comment.opacity(421) == 0.);
        assert_eq!(comment.opacity(300), 1.);
        for step in 1..=120 {
            let after = comment.opacity(300 + step);
            assert!(after <= comment.opacity(300 + step - 1));
            assert!((after - comment.opacity(300 - step)).abs() < f32::EPSILON);
        }
        assert!((0.4..0.6).contains(&comment.opacity(406)));
    }

    #[test]
    fn clipped_at_cuts_overlaps_gaps_and_single_frame_scenes() {
        let time = timeline(&[0..60, 60..200, 180..250, 290..291, 291..1000]);
        assert_eq!(window(&time, 59), 0..60);
        assert_eq!(window(&time, 60), 60..181);
        assert_eq!(window(&time, 185), 180..200);
        assert_eq!(window(&time, 270), 250..290);
        assert_eq!(window(&time, 990), 870..1000);
        for frame in [0, 59, 60, 180, 199, 290, 999] {
            let review = note(&time, frame);
            let comment = &review.comments[0];
            assert_eq!(comment.opacity(frame), 1.);
            assert_eq!(comment.opacity(comment.visible.end), 0.);
        }
        let review = note(&time, 185);
        let comment = &review.comments[0];
        assert_eq!(comment.opacity(179), 0.);
        assert!((0. ..1.).contains(&comment.opacity(183)));
        assert!(comment.opacity(183) < comment.opacity(184));
        assert!(comment.opacity(195) > comment.opacity(196));
        assert_eq!(comment.opacity(200), 0.);
    }

    #[test]
    fn cards_are_clickable_only_in_scene_and_move_around_marks() {
        let time = timeline(&[0..200, 200..500]);
        let mut review = note(&time, 195);
        assert!(!review.is_open());
        review.begin("demo", (1920, 1080), 196, &time, Point::new(55., 330.));
        review.commit("Another note");
        review.send(std::io::sink());
        let mut surface = surfaces::raster_n32_premul((680, 400)).unwrap();
        let controls = Controls::new();
        let now = Instant::now() + anchor::ARRIVAL;
        review.draw_playback(surface.canvas(), &controls, 196, 360., now);
        assert_eq!(review.cards.len(), 2);
        let (a, b) = (review.cards[0].rect, review.cards[1].rect);
        assert!(!a.intersects(b));
        assert!(!a.contains(Point::new(55., 330.)));
        assert!(a.bottom < 360. && b.bottom < 360.);
        assert_eq!(review.card_at(a.center()), Some(1));
        review.draw_playback(surface.canvas(), &controls, 200, 360., now);
        assert_eq!(review.card_at(a.center()), None);
        review.draw_playback(surface.canvas(), &controls, 195, 360., now);
        let index = review.card_at(b.center()).unwrap();
        assert_eq!(review.view(index), Some(195));
        assert_eq!(review.card_at(b.center()), None);
    }
}
