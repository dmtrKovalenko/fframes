use std::collections::VecDeque;
use std::ops::Range;
use std::time::{Duration, Instant};

use fframes_skia_renderer::skia_safe::{Canvas, Color, Font, Point, Rect};
use unicode_segmentation::UnicodeSegmentation;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::view::{ACCENT, paint};
use super::{Comment, Mark};

const LINE: f32 = 19.;

/// Keep one history for the draft so undo always changes the last thing edited.
enum Edit {
    Replace {
        range: Range<usize>,
        value: String,
        anchor: usize,
        cursor: usize,
    },
    RemoveMark,
    RestoreMark(Mark),
}

#[derive(Default)]
pub(super) struct Editor {
    anchor: usize,
    cursor: usize,
    pub preedit: String,
    pub caret: Point,
    // Each row holds byte boundaries and their positions in the window.
    rows: Vec<Vec<(usize, f32)>>,
    top: f32,
    first: usize,
    follow_cursor: bool,
    line_end: bool,
    goal_x: Option<f32>,
    undo: VecDeque<Edit>,
    redo: Vec<Edit>,
    typing: Option<Instant>,
    killed: String,
}

impl Editor {
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn move_to(&mut self, index: usize, extend: bool) {
        self.typing = None;
        self.goal_x = None;
        self.line_end = false;
        self.cursor = index;
        if !extend {
            self.anchor = index;
        }
        self.follow_cursor = true;
    }

    pub fn insert(&mut self, text: &mut String, value: &str) {
        self.replace(text, self.selection(), value);
    }

    fn record(&mut self, edit: Edit) {
        self.redo.clear();
        self.typing = None;
        if self.undo.len() >= 128 {
            self.undo.pop_front();
        }
        self.undo.push_back(edit);
    }

    pub fn mark_added(&mut self) {
        self.record(Edit::RemoveMark);
    }

    fn replace(&mut self, text: &mut String, range: Range<usize>, value: &str) {
        if range.is_empty() && value.is_empty() {
            return;
        }
        let end = range.start + value.len();
        let typing =
            range.is_empty() && value.len() <= 4 && value.chars().count() == 1 && value != "\n";
        if typing
            && self
                .typing
                .is_some_and(|t| t.elapsed() < Duration::from_millis(900))
            && let Some(Edit::Replace {
                range: previous, ..
            }) = self.undo.back_mut()
            && previous.end == range.start
        {
            previous.end = end;
        } else {
            self.record(Edit::Replace {
                range: range.start..end,
                value: text[range.clone()].to_owned(),
                anchor: self.anchor,
                cursor: self.cursor,
            });
        }
        text.replace_range(range, value);
        self.move_to(end, false);
        self.typing = typing.then(Instant::now);
        self.rows.clear();
    }

    pub fn history(&mut self, note: &mut Comment, redo: bool) {
        let edit = if redo {
            self.redo.pop()
        } else {
            self.undo.pop_back()
        };
        let Some(edit) = edit else { return };
        self.typing = None;
        let inverse = match edit {
            Edit::Replace {
                range,
                value,
                anchor,
                cursor,
            } => {
                let inverse = Edit::Replace {
                    range: range.start..range.start + value.len(),
                    value: note.text[range.clone()].to_owned(),
                    anchor: self.anchor,
                    cursor: self.cursor,
                };
                note.text.replace_range(range, &value);
                self.anchor = anchor;
                self.move_to(cursor, true);
                self.rows.clear();
                inverse
            }
            Edit::RemoveMark => {
                let Some(mark) = note.annotations.pop() else {
                    return;
                };
                Edit::RestoreMark(mark)
            }
            Edit::RestoreMark(mark) => {
                note.annotations.push(mark);
                Edit::RemoveMark
            }
        };
        if redo {
            self.undo.push_back(inverse);
        } else {
            self.redo.push(inverse);
        }
    }

    pub fn scroll(&mut self, dy: f64) {
        self.first = self
            .first
            .saturating_add_signed(if dy > 0. { -1 } else { 1 });
        self.follow_cursor = false;
    }

    fn closest(&self, row: usize, x: f32) -> Option<usize> {
        self.rows
            .get(row)?
            .iter()
            .min_by(|a, b| (a.1 - x).abs().total_cmp(&(b.1 - x).abs()))
            .map(|p| p.0)
    }

    pub fn place(&mut self, point: Point) {
        let row = self.first + ((point.y - self.top) / LINE) as usize;
        let row = row.min(self.rows.len().saturating_sub(1));
        if self.preedit.is_empty()
            && let Some(index) = self.closest(row, point.x)
        {
            self.move_to(index, false);
            self.line_end = self.rows[row].last().is_some_and(|p| p.0 == index);
        }
    }

    fn row(&self) -> usize {
        let row = self
            .rows
            .iter()
            .rposition(|line| line[0].0 <= self.cursor)
            .unwrap_or(0);
        // On a soft wrap one byte offset is both the end of the previous line
        // and the start of the next. Keep End and Cmd+Right on the chosen line.
        if self.line_end
            && row > 0
            && self.rows[row - 1]
                .last()
                .is_some_and(|p| p.0 == self.cursor)
        {
            row - 1
        } else {
            row
        }
    }

    fn paragraph(&self, text: &str) -> Range<usize> {
        let start = text[..self.cursor].rfind('\n').map_or(0, |i| i + 1);
        let end = text[self.cursor..]
            .find('\n')
            .map_or(text.len(), |i| self.cursor + i);
        start..end
    }

    fn line(&self, text: &str) -> Range<usize> {
        // A key repeat can arrive before the first layout after an edit.
        if let Some(line) = self.rows.get(self.row()) {
            line[0].0..line.last().unwrap().0
        } else {
            self.paragraph(text)
        }
    }

    fn vertical(&mut self, text: &str, up: bool, shift: bool) {
        let row = self.row();
        let target = if up {
            row.checked_sub(1)
        } else {
            Some(row + 1)
        };
        let x = self.goal_x.unwrap_or_else(|| {
            self.rows
                .get(row)
                .and_then(|line| line.iter().find(|p| p.0 == self.cursor))
                .map_or(self.caret.x, |p| p.1)
        });
        if let Some((i, pos)) = target.and_then(|i| self.closest(i, x).map(|pos| (i, pos))) {
            self.move_to(pos, shift);
            self.line_end = self.rows[i].last().is_some_and(|p| p.0 == pos);
            self.goal_x = Some(x);
        } else {
            self.move_to(if up { 0 } else { text.len() }, shift);
        }
    }

    fn delete_to(&mut self, text: &mut String, target: usize, kill: bool) {
        let mut range = self.selection();
        if range.is_empty() {
            range = self.cursor.min(target)..self.cursor.max(target);
        }
        if kill && !range.is_empty() {
            self.killed = text[range.clone()].to_owned();
        }
        self.replace(text, range, "");
    }

    fn transpose(&mut self, text: &mut String) {
        if !self.selection().is_empty() {
            return;
        }
        let line = self.paragraph(text);
        let mid = if self.cursor == line.end {
            previous(text, self.cursor)
        } else {
            self.cursor
        };
        if mid <= line.start {
            return;
        }
        let a = previous(text, mid);
        let b = next(text, mid);
        let swapped = format!("{}{}", &text[mid..b], &text[a..mid]);
        self.replace(text, a..b, &swapped);
    }

    pub fn key(
        &mut self,
        text: &mut String,
        key: Key<&str>,
        typed: Option<&str>,
        mods: ModifiersState,
    ) {
        use NamedKey::*;
        let shift = mods.shift_key();
        let command = mods.super_key();
        let control = mods.control_key();
        let word = mods.alt_key() || (control && !cfg!(target_os = "macos"));
        let selection = self.selection();
        let cursor = self.cursor;

        // Cocoa's Control bindings are distinct from Command on macOS. Keep
        // Ctrl+A for select-all on other platforms and Ctrl+W for Vim users.
        if control
            && !command
            && let Key::Character(ch) = key
        {
            match ch {
                "a" | "A" if cfg!(target_os = "macos") => {
                    self.move_to(self.paragraph(text).start, shift);
                }
                "e" | "E" => self.move_to(self.paragraph(text).end, shift),
                "b" | "B" => self.move_to(previous(text, cursor), shift),
                "f" | "F" => self.move_to(next(text, cursor), shift),
                "p" | "P" | "n" | "N" => self.vertical(text, ch.eq_ignore_ascii_case("p"), shift),
                "h" | "H" => self.delete_to(text, previous(text, cursor), false),
                "d" | "D" => self.delete_to(text, next(text, cursor), false),
                "w" | "W" => self.delete_to(text, vim_word_start(&text[..cursor]), true),
                "u" | "U" => self.delete_to(text, self.paragraph(text).start, true),
                "k" | "K" => {
                    let end = self.paragraph(text).end;
                    self.delete_to(
                        text,
                        if cursor == end {
                            next(text, cursor)
                        } else {
                            end
                        },
                        true,
                    );
                }
                "y" | "Y" if cfg!(target_os = "macos") => {
                    if !self.killed.is_empty() {
                        self.insert(text, &self.killed.clone());
                    }
                }
                "t" | "T" => self.transpose(text),
                "o" | "O" => {
                    self.insert(text, "\n");
                    self.move_to(selection.start, false);
                }
                "a" | "A" => self.select_all(text),
                _ => {}
            }
            return;
        }

        match key {
            Key::Character("a" | "A") if command => self.select_all(text),
            Key::Named(Home | End) => self.move_to(
                if key == Key::Named(Home) {
                    0
                } else {
                    text.len()
                },
                shift,
            ),
            Key::Named(ArrowUp | ArrowDown) => {
                let up = key == Key::Named(ArrowUp);
                if command {
                    self.move_to(if up { 0 } else { text.len() }, shift);
                } else if mods.alt_key() {
                    let line = self.paragraph(text);
                    let target = if up && cursor == line.start && cursor > 0 {
                        text[..cursor - 1].rfind('\n').map_or(0, |i| i + 1)
                    } else if up {
                        line.start
                    } else if cursor == line.end && cursor < text.len() {
                        text[cursor + 1..]
                            .find('\n')
                            .map_or(text.len(), |i| cursor + 1 + i)
                    } else {
                        line.end
                    };
                    self.move_to(target, shift);
                } else {
                    self.vertical(text, up, shift);
                }
            }
            Key::Named(k @ (ArrowLeft | ArrowRight | Backspace | Delete)) => {
                let left = matches!(k, ArrowLeft | Backspace);
                let deleting = matches!(k, Backspace | Delete);
                let target = if command {
                    let line = self.line(text);
                    if left { line.start } else { line.end }
                } else if word {
                    word_boundary(text, cursor, left)
                } else if !shift && !selection.is_empty() {
                    if left { selection.start } else { selection.end }
                } else if left {
                    previous(text, cursor)
                } else {
                    next(text, cursor)
                };
                if deleting {
                    self.delete_to(text, target, false);
                } else {
                    self.move_to(target, shift);
                    self.line_end = command && !left;
                }
            }
            Key::Named(Space) if !command && !control => self.insert(text, " "),
            _ if !command && !control => {
                if let Some(value) = typed.filter(|s| !s.chars().any(char::is_control)) {
                    self.insert(text, value);
                }
            }
            _ => {}
        }
    }

    fn select_all(&mut self, text: &str) {
        self.anchor = 0;
        self.move_to(text.len(), true);
    }

    pub fn draw(&mut self, canvas: &Canvas, font: &Font, field: Rect, text: &str, editing: bool) {
        let visible = ((field.height() - 16.) / LINE).round().max(1.) as usize;
        let left = field.left + 12.;
        self.top = field.top + 8.;
        self.rows.clear();
        let mut line = vec![(0, left)];
        let mut x = left;
        for (start, word) in text.split_word_bound_indices() {
            // Wrap whole words first. A single long word can still break at
            // grapheme boundaries without moving the caret into a UTF-8 sequence.
            if x > left
                && !word.trim().is_empty()
                && x + font.measure_str(word, None).0 > field.right - 12.
            {
                self.rows.push(line);
                line = vec![(start, left)];
                x = left;
            }
            for (offset, g) in word.grapheme_indices(true) {
                let i = start + offset;
                let width = font.measure_str(g, None).0;
                let newline = g.ends_with('\n');
                if newline || x + width > field.right - 12. {
                    let next = if newline { i + g.len() } else { i };
                    self.rows.push(line);
                    line = vec![(next, left)];
                    x = left;
                    if newline {
                        continue;
                    }
                }
                x += width;
                line.push((i + g.len(), x));
            }
        }
        self.rows.push(line);
        let current = self.row();
        if self.follow_cursor {
            self.first = self
                .first
                .clamp((current + 1).saturating_sub(visible), current);
        }
        self.first = self.first.min(self.rows.len().saturating_sub(visible));
        let selected = self.selection();
        canvas.save();
        canvas.clip_rect(field, None, false);
        for (i, line) in self.rows.iter().enumerate().skip(self.first).take(visible) {
            let y = self.top + (i - self.first) as f32 * LINE;
            let &(end, _) = line.last().unwrap();
            let at = |byte| {
                line.iter()
                    .find(|p| p.0 >= byte)
                    .unwrap_or_else(|| line.last().unwrap())
                    .1
            };
            if editing && !selected.is_empty() {
                canvas.draw_rect(
                    Rect::from_ltrb(at(selected.start), y, at(selected.end), y + LINE),
                    &paint(ACCENT.with_a(100)),
                );
            }
            canvas.draw_str(
                &text[line[0].0..end],
                (left, y + 14.),
                font,
                &paint(Color::WHITE),
            );
            if editing && i == current {
                let x = at(self.cursor);
                self.caret = Point::new(x, y);
                canvas.draw_str(&self.preedit, (x, y + 14.), font, &paint(ACCENT));
                canvas.draw_rect(Rect::from_xywh(x, y + 1., 1.5, 17.), &paint(ACCENT));
            }
        }
        if self.rows.len() > visible {
            let scale = LINE * visible as f32 / self.rows.len() as f32;
            canvas.draw_rect(
                Rect::from_xywh(
                    field.right - 5.,
                    self.top + self.first as f32 * scale,
                    2.,
                    scale * visible as f32,
                ),
                &paint(Color::WHITE.with_a(90)),
            );
        }
        canvas.restore();
    }
}

fn previous(text: &str, at: usize) -> usize {
    text[..at]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |p| p.0)
}

fn next(text: &str, at: usize) -> usize {
    at + text[at..].graphemes(true).next().map_or(0, str::len)
}

// Use Unicode word boundaries for Option, retaining punctuation and emoji as
// individual stops. Stop at a newline rather than deleting into another line.
fn word_boundary(text: &str, at: usize, left: bool) -> usize {
    let stop = |s: &str| !s.trim().is_empty() || s.contains('\n');
    if left {
        text[..at]
            .split_word_bound_indices()
            .rev()
            .find(|(_, s)| stop(s))
            .map_or(0, |(i, _)| i)
    } else {
        text[at..]
            .split_word_bound_indices()
            .find(|(_, s)| stop(s))
            .map_or(text.len(), |(i, s)| at + i + s.len())
    }
}

// Vim insert-mode Ctrl+W eats trailing spaces, then one run of keyword
// characters or punctuation. Never split a combining sequence or an emoji.
fn vim_word_start(before: &str) -> usize {
    let mut start = before.len();
    let mut keyword = None;
    for (i, g) in before.grapheme_indices(true).rev() {
        if g.contains('\n') {
            return if start == before.len() { i } else { start };
        }
        if g.trim().is_empty() {
            if keyword.is_some() {
                break;
            }
        } else {
            let is_keyword = g.starts_with(|c: char| c.is_alphanumeric() || c == '_');
            if keyword.is_some_and(|k| k != is_keyword) {
                break;
            }
            keyword = Some(is_keyword);
        }
        start = i;
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_delete_respects_the_selected_side_of_a_soft_wrap() {
        let mut editor = Editor {
            rows: vec![
                vec![(0, 0.), (1, 10.), (2, 20.)],
                vec![(2, 0.), (3, 10.), (4, 20.)],
            ],
            ..Editor::default()
        };
        let mut text = String::from("abcd");
        let cmd = ModifiersState::SUPER;
        editor.place(Point::new(20., 5.));
        assert_eq!(editor.row(), 0);
        editor.place(Point::new(0., LINE + 5.));
        assert_eq!(editor.row(), 1);
        editor.key(&mut text, Key::Named(NamedKey::ArrowUp), None, cmd);
        editor.key(&mut text, Key::Named(NamedKey::ArrowRight), None, cmd);
        assert_eq!(editor.selection(), 2..2);
        assert_eq!(editor.row(), 0);
        editor.key(&mut text, Key::Named(NamedKey::Backspace), None, cmd);
        assert_eq!(text, "cd");
    }
}
