//! Frame-local feedback. A draft lives only in the player until explicitly submitted.

mod anchor;
mod archive;
mod attachment;
mod editor;
mod output;
mod playback;
mod view;

use std::io::{self, Write};
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use fframes::TimelineIndex;
use fframes_skia_renderer::skia_safe::{Contains, Point, Rect};
use serde::Serialize;
use winit::event::MouseButton;
use winit::keyboard::{Key, ModifiersState, NamedKey, PhysicalKey};
use winit::window::CursorIcon;

use crate::motion::{Easing, Tween};
use crate::presenter::Presenter;
use editor::Editor;
pub(crate) use output::OutputFormat;

#[derive(Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Mark {
    Rect {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    },
    Stroke {
        // Include the footprint for agents without sending hundreds of points.
        #[serde(rename = "bounds", serialize_with = "output::stroke_bounds")]
        points: Vec<[u32; 2]>,
    },
}

// Measure the click tolerance in window points, independent of video resolution.
// Keep the live selection separate from the comment until the button comes up.
struct Gesture {
    button: MouseButton,
    start: Point,
    rectangle: bool,
    mark: Option<Mark>,
}

impl Gesture {
    fn update(&mut self, picture: Rect, size: (u32, u32), point: Point) {
        let delta = point - self.start;
        if delta.x.abs().max(delta.y.abs()) < 3. && (self.rectangle || self.mark.is_none()) {
            self.mark = None;
            return;
        }
        let start = pixel(picture, size, self.start);
        let end = pixel(picture, size, point);
        if self.rectangle {
            self.mark = Some(Mark::Rect {
                x: start[0].min(end[0]),
                y: start[1].min(end[1]),
                width: start[0].abs_diff(end[0]).max(1),
                height: start[1].abs_diff(end[1]).max(1),
            });
        } else if let Some(Mark::Stroke { points }) = &mut self.mark {
            let last = points.last().unwrap();
            if last[0].abs_diff(end[0]).max(last[1].abs_diff(end[1])) < 2 {
                return;
            }
            // Bound the size of a stroke without losing its endpoint.
            if points.len() >= 512 {
                *points = points.iter().step_by(2).copied().collect();
            }
            points.push(end);
        } else {
            self.mark = Some(Mark::Stroke {
                points: vec![start, end],
            });
        }
    }
}

#[derive(Serialize)]
struct Scene {
    name: String,
    index: usize,
    local_frame: usize,
}

#[derive(Serialize)]
struct Comment {
    // Put feedback and the annotated frame before metadata in truncated tool output.
    event: &'static str,
    text: String,
    frame: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    image_path: Option<PathBuf>,
    // Keep the new PNG open until the send finishes so we can recognize a replacement.
    #[serde(skip)]
    pending_image: Option<std::fs::File>,
    id: usize,
    video: String,
    scenes: Vec<Scene>,
    timecode: String,
    fps: usize,
    seconds: f64,
    width: u32,
    height: u32,
    coordinates: &'static str,
    // The right-click position is independent of any subsequent drawing.
    anchor: [u32; 2],
    annotations: Vec<Mark>,
    #[serde(skip)]
    visible: Range<usize>,
}

impl Comment {
    fn json(&self) -> String {
        // Only strings, finite numbers and lists, with no dynamic map keys.
        serde_json::to_string(self).expect("serializable review")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Close,
    Undo,
    Redo,
    CopyAll,
    Send,
    View(usize),
    New,
}

enum Feedback {
    Input(&'static str),
    Export(&'static str),
}

enum Mode {
    Closed,
    Draft(Box<Comment>),
    Sent(usize),
}

pub(crate) struct Review {
    output: OutputFormat,
    archive: Option<archive::Archive>,
    mode: Mode,
    comments: Vec<Comment>,
    cards: Vec<playback::Card>,
    card_area: Rect,
    editor: Editor,
    gesture: Option<Gesture>,
    // Shared with the presenter. Neither marks nor the exported data include letterboxing.
    pub picture: Rect,
    panel: Rect,
    pointer: Option<Point>,
    clipboard: Option<arboard::Clipboard>,
    copy_key: Option<PhysicalKey>,
    feedback: Option<(Feedback, Instant)>,
    reveal: Instant,
    backdrop: Tween,
    submitted: Option<(Instant, Rect)>,
    transform: anchor::Pop,
}

impl Review {
    pub fn new(now: Instant) -> Self {
        Self {
            output: OutputFormat::Json,
            archive: None,
            mode: Mode::Closed,
            comments: vec![],
            cards: vec![],
            card_area: Rect::default(),
            editor: Editor::default(),
            gesture: None,
            picture: Rect::default(),
            panel: Rect::default(),
            pointer: None,
            clipboard: None,
            copy_key: None,
            feedback: None,
            reveal: now,
            backdrop: Tween::at(0., now),
            submitted: None,
            transform: anchor::Pop::default(),
        }
    }

    pub fn with_output(mut self, output: OutputFormat) -> Self {
        self.output = output;
        self
    }

    pub fn is_open(&self) -> bool {
        !matches!(self.mode, Mode::Closed)
    }

    pub fn editing(&self) -> bool {
        matches!(self.mode, Mode::Draft(_))
    }

    pub fn sent_count(&self) -> usize {
        self.comments.len()
    }

    pub fn copy_label(&self) -> String {
        match &self.feedback {
            Some((Feedback::Export(label), _)) => (*label).to_owned(),
            _ => format!("Copy all ({})", self.sent_count()),
        }
    }

    // Always copy JSON in submission order, including comments outside the current scene.
    fn export(&self) -> String {
        let mut lines = String::new();
        for note in &self.comments {
            lines.push_str(&note.json());
            lines.push('\n');
        }
        lines
    }

    pub fn frames(&self) -> impl DoubleEndedIterator<Item = (usize, usize)> + '_ {
        self.comments
            .iter()
            .enumerate()
            .map(|(i, note)| (i, note.frame))
    }

    pub fn summary(&self, index: usize) -> String {
        let note = &self.comments[index];
        let text = note.text.trim().lines().next().unwrap_or("Annotation");
        format!("{}   {text}", note.timecode)
    }

    fn active(&self) -> Option<&Comment> {
        match &self.mode {
            Mode::Closed => None,
            Mode::Draft(draft) => Some(draft),
            Mode::Sent(index) => self.comments.get(*index),
        }
    }

    pub fn begin(
        &mut self,
        video: &str,
        size: (u32, u32),
        frame: usize,
        timeline: &TimelineIndex,
        point: Point,
    ) {
        let fps = timeline.fps.max(1);
        let s = frame / fps;
        let timecode = format!(
            "{:02}:{:02}:{:02}:{:02}",
            s / 3600,
            s / 60 % 60,
            s % 60,
            frame % fps
        );
        let scenes = timeline
            .scenes_at(frame)
            .map(|scene| Scene {
                name: scene.name.clone(),
                index: scene.index,
                local_frame: frame - scene.frames.start,
            })
            .collect();
        self.show(Mode::Draft(Box::new(Comment {
            event: "fframes.review",
            id: self.comments.len() + 1,
            video: video.to_owned(),
            frame,
            fps,
            seconds: frame as f64 / fps as f64,
            timecode,
            scenes,
            width: size.0,
            height: size.1,
            coordinates: "video_pixels_top_left",
            anchor: pixel(self.picture, size, point),
            annotations: vec![],
            image_path: None,
            pending_image: None,
            text: String::new(),
            visible: playback::window(timeline, frame),
        })));
    }

    fn show(&mut self, mode: Mode) {
        self.editor = Editor::default();
        self.pointer = None;
        self.panel = Rect::default();
        self.cards.clear();
        self.feedback = None;
        self.gesture = None;
        self.mode = mode;
        let now = Instant::now();
        self.reveal = now;
        self.submitted = None;
        self.transform = anchor::Pop::default();
        let amount = if self.is_open() { 1. } else { 0. };
        self.backdrop
            .go(amount, Duration::from_millis(210), Easing::ARRIVAL, now);
    }

    pub fn view(&mut self, index: usize) -> Option<usize> {
        let frame = self.comments.get(index)?.frame;
        self.show(Mode::Sent(index));
        Some(frame)
    }

    pub fn close(&mut self) {
        self.show(Mode::Closed);
    }

    pub fn animating(&self, now: Instant) -> bool {
        self.backdrop.is_moving(now)
            || (self.is_open() && now.saturating_duration_since(self.reveal) < anchor::ARRIVAL)
            || self
                .submitted
                .is_some_and(|(at, _)| now.saturating_duration_since(at) < anchor::ARRIVAL)
    }

    pub fn feedback_until(&self) -> Option<Instant> {
        self.feedback.as_ref().map(|(_, until)| *until)
    }

    pub fn expire_feedback(&mut self, now: Instant) -> bool {
        if self.feedback_until().is_some_and(|end| now >= end) {
            self.feedback = None;
            return true;
        }
        false
    }

    fn status(&mut self, feedback: Feedback) {
        self.feedback = Some((feedback, Instant::now() + Duration::from_millis(1600)));
    }

    fn clipboard(&mut self) -> Result<&mut arboard::Clipboard, arboard::Error> {
        if self.clipboard.is_none() {
            self.clipboard = Some(arboard::Clipboard::new()?);
        }
        Ok(self.clipboard.as_mut().unwrap())
    }

    fn copy(&mut self, text: String, success: Feedback) -> bool {
        let ok = self.clipboard().and_then(|c| c.set_text(text)).is_ok();
        self.status(match (ok, success) {
            (true, message) => message,
            (false, Feedback::Input(_)) => Feedback::Input("Copy failed"),
            (false, Feedback::Export(_)) => Feedback::Export("Copy failed"),
        });
        ok
    }

    pub fn submit(
        &mut self,
        frame: usize,
        tree: Option<&fframes::usvgr::Tree>,
        presenter: Option<&mut Presenter>,
    ) {
        let Mode::Draft(note) = &mut self.mode else {
            return;
        };
        if let Some(archive) = &self.archive
            && let Err(error) = archive.check()
        {
            let _ = writeln!(
                io::stderr(),
                "fframes review: cannot save in {}: {error}",
                archive.directory.to_string_lossy().escape_debug()
            );
            self.status(Feedback::Input(if archive.incomplete {
                archive::STOPPED
            } else {
                "Not sent. Restore the folder."
            }));
            return;
        }
        if !note.annotations.is_empty() {
            let (Some(tree), Some(presenter)) = (tree.filter(|_| frame == note.frame), presenter)
            else {
                self.status(Feedback::Input("Frame unavailable. Try again."));
                return;
            };
            let image = presenter.review_frame(tree, (note.width, note.height));
            if let Err(error) =
                image.and_then(|surface| note.attach(surface, self.archive.as_ref()))
            {
                let _ = writeln!(io::stderr(), "fframes review: {error}");
                self.status(Feedback::Input("Couldn’t save image. Try again."));
                return;
            }
        }
        self.send(io::stdout().lock());
    }

    pub(crate) fn send(&mut self, mut out: impl Write) {
        let Mode::Draft(note) = &mut self.mode else {
            return;
        };
        if note.text.trim().is_empty() && note.annotations.is_empty() {
            self.status(Feedback::Input("Add a note or mark"));
            return;
        }
        let mut emit = |note: &Comment| {
            writeln!(out, "{}", self.output.format(note))?;
            out.flush()
        };
        let result = match &mut self.archive {
            Some(archive) => archive.send(note, emit),
            None => emit(note),
        };
        let image = note.pending_image.take();
        if let Err(error) = result {
            // With 2>&1 a disconnected reader closes both streams. Diagnostics
            // must never interrupt cleanup or prevent the draft from reopening.
            let _ = writeln!(io::stderr(), "fframes review: {error}");
            if matches!(&self.archive, Some(archive) if archive.incomplete) {
                // The last row might still reference this PNG. Preserve both for recovery.
                self.status(Feedback::Input(archive::STOPPED));
                return;
            }
            if let (Some(path), Some(file)) = (note.image_path.take(), image)
                && let Err(error) = attachment::discard(&path, file, self.archive.as_ref())
                && error.kind() != io::ErrorKind::NotFound
            {
                let _ = writeln!(
                    io::stderr(),
                    "fframes review: cannot remove unsent image {}: {error}",
                    path.to_string_lossy().escape_debug()
                );
                self.status(Feedback::Input("Check review folder"));
                return;
            }
            self.status(Feedback::Input("Send failed"));
            return;
        }
        if let Mode::Draft(note) = std::mem::replace(&mut self.mode, Mode::Closed) {
            self.comments.push(*note);
        }
        let source = self.transform.rect(self.panel);
        self.close();
        self.submitted = Some((Instant::now(), source));
    }

    pub fn act(&mut self, action: Action) {
        self.feedback = None;
        match action {
            Action::Undo | Action::Redo => {
                if let Mode::Draft(note) = &mut self.mode
                    && self.gesture.take().is_none()
                {
                    self.editor.history(note, action == Action::Redo);
                }
            }
            Action::CopyAll => {
                if !self.comments.is_empty() {
                    self.copy(self.export(), Feedback::Export("Copied all"));
                }
            }
            Action::Send | Action::Close | Action::New | Action::View(_) => {
                unreachable!("handled by player")
            }
        }
    }

    // Remembers the pressed key: releasing Shift or Ctrl before C must not turn
    // a repeat into a draft copy or a typed character.
    pub fn copy_shortcut(
        &mut self,
        key: Key<&str>,
        physical: PhysicalKey,
        mods: ModifiersState,
    ) -> bool {
        if self.editor.preedit.is_empty()
            && (mods.control_key() || mods.super_key())
            && matches!(key, Key::Character("c" | "C"))
        {
            self.copy_key = Some(physical);
            return true;
        }
        false
    }

    /// Whether a key event only repeats a copy shortcut. A release or a new press ends it.
    pub fn held_copy(&mut self, physical: PhysicalKey, repeat: bool) -> bool {
        if self.copy_key != Some(physical) {
            return false;
        }
        if !repeat {
            self.copy_key = None;
        }
        repeat
    }

    pub fn key(
        &mut self,
        key: Key<&str>,
        text: Option<&str>,
        mods: ModifiersState,
    ) -> Option<Action> {
        let command = mods.control_key() || mods.super_key();
        if !self.editor.preedit.is_empty() {
            return None;
        }
        if key == Key::Named(NamedKey::Escape) {
            return Some(Action::Close);
        }
        if command
            && matches!(key, Key::Character("C" | "c"))
            && (mods.shift_key() || !self.editing())
        {
            return (!self.comments.is_empty()).then_some(Action::CopyAll);
        }
        if let Mode::Sent(i) = self.mode {
            return match key {
                Key::Named(NamedKey::ArrowLeft) if i > 0 => Some(Action::View(i - 1)),
                Key::Named(NamedKey::ArrowRight) if i + 1 < self.comments.len() => {
                    Some(Action::View(i + 1))
                }
                Key::Named(arrow @ (NamedKey::ArrowUp | NamedKey::ArrowDown))
                    if mods.is_empty() =>
                {
                    self.scroll(if arrow == NamedKey::ArrowUp { 1. } else { -1. });
                    None
                }
                _ => None,
            };
        }
        let Mode::Draft(note) = &mut self.mode else {
            return None;
        };
        match key {
            Key::Named(NamedKey::Enter) if !mods.shift_key() && !mods.alt_key() => {
                return Some(Action::Send);
            }
            Key::Named(NamedKey::Enter) => self.editor.insert(&mut note.text, "\n"),
            Key::Character("z" | "Z") if command => {
                return Some(if mods.shift_key() {
                    Action::Redo
                } else {
                    Action::Undo
                });
            }
            Key::Character("y" | "Y") if mods.control_key() && !cfg!(target_os = "macos") => {
                return Some(Action::Redo);
            }
            Key::Character("v" | "V") if command => {
                match self.clipboard().and_then(arboard::Clipboard::get_text) {
                    Ok(value) => self.commit(&value),
                    Err(_) => self.status(Feedback::Input("Paste failed")),
                }
            }
            Key::Character("c" | "C" | "x" | "X") if command => {
                let range = self.editor.selection();
                if range.is_empty() {
                    return None;
                }
                let value = note.text[range].to_owned();
                if self.copy(value, Feedback::Input("Copied"))
                    && matches!(key, Key::Character("x" | "X"))
                {
                    self.commit("");
                }
            }
            _ => self.editor.key(&mut note.text, key, text, mods),
        }
        None
    }

    pub fn commit(&mut self, text: &str) {
        self.editor.preedit.clear();
        if let Mode::Draft(note) = &mut self.mode {
            self.editor.insert(&mut note.text, text);
        }
    }

    pub fn preedit(&mut self, text: String) {
        self.editor.preedit = text;
    }

    pub fn cursor(&self, point: Point) -> CursorIcon {
        if !self.is_open() {
            return CursorIcon::Default;
        }
        if self.gesture.is_some() {
            return CursorIcon::Crosshair;
        }
        let local = self.transform.local(point);
        if self.action_at(local).is_some() {
            CursorIcon::Pointer
        } else if self.editing() && self.field().contains(local) {
            CursorIcon::Text
        } else if self.editing() && self.picture.contains(point) {
            CursorIcon::Crosshair
        } else {
            CursorIcon::Default
        }
    }

    pub fn panel_contains(&self, point: Point) -> bool {
        self.panel.contains(self.transform.local(point))
    }

    pub fn right_press(&mut self, point: Point, rectangle: bool) {
        if self.editing() && self.gesture.is_none() && !self.panel_contains(point) {
            self.gesture = Some(Gesture {
                button: MouseButton::Right,
                start: point,
                rectangle,
                mark: None,
            });
        }
    }

    pub fn press(&mut self, point: Point, rectangle: bool) -> Option<Action> {
        if self.gesture.is_some() {
            return None;
        }
        let local = self.transform.local(point);
        if let Some(action) = self.action_at(local) {
            return Some(action);
        }
        if self.panel.contains(local) {
            if self.field().contains(local) {
                self.editor.place(local);
            }
        } else if !self.editing() {
            return Some(Action::Close);
        } else if self.picture.contains(point) {
            self.gesture = Some(Gesture {
                button: MouseButton::Left,
                start: point,
                rectangle,
                mark: None,
            });
        } else {
            return self.dismiss_empty();
        }
        None
    }

    fn dismiss_empty(&self) -> Option<Action> {
        (self.editor.preedit.is_empty()
            && matches!(&self.mode, Mode::Draft(note) if note.text.trim().is_empty()))
        .then_some(Action::Close)
    }

    pub fn focus_lost(&mut self) -> Option<Action> {
        self.gesture = None;
        // Keep marks the user already finished.
        match &self.mode {
            Mode::Draft(note) if !note.annotations.is_empty() => None,
            _ => self.dismiss_empty(),
        }
    }

    pub fn release(&mut self, button: MouseButton) -> Option<Action> {
        let gesture = self.gesture.take_if(|gesture| gesture.button == button)?;
        let Mode::Draft(note) = &mut self.mode else {
            return None;
        };
        if let Some(mark) = gesture.mark {
            note.annotations.push(mark);
            self.editor.mark_added();
        } else if button == MouseButton::Left {
            return self.dismiss_empty();
        }
        self.panel = Rect::default();
        self.reveal = Instant::now();
        if button == MouseButton::Left {
            // Leave room for a second stroke over the previous send button.
            self.reveal += Duration::from_millis(90);
        }
        None
    }

    pub fn move_to(&mut self, point: Option<Point>) {
        self.pointer = point;
        let (Mode::Draft(note), Some(gesture), Some(p)) = (&self.mode, &mut self.gesture, point)
        else {
            return;
        };
        let was_drawing = gesture.mark.is_some();
        gesture.update(self.picture, (note.width, note.height), p);
        if !was_drawing && gesture.mark.is_some() {
            self.reveal = Instant::now();
        }
    }
}

fn pixel(picture: Rect, size: (u32, u32), p: Point) -> [u32; 2] {
    let axis = |value: f32, start: f32, length: f32, size: u32| {
        (((value - start) / length * size as f32).round() as u32).min(size.saturating_sub(1))
    };
    [
        axis(p.x, picture.left, picture.width(), size.0),
        axis(p.y, picture.top, picture.height(), size.1),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Review {
        let mut review = Review::new(Instant::now());
        let mut timeline = TimelineIndex::new(30, 900, None);
        for (index, frames) in [0..390, 360..900].into_iter().enumerate() {
            timeline.scenes.push(fframes::TimelineScene {
                name: format!("Scene {index}"),
                full_name: String::new(),
                index,
                frames,
            });
        }
        review.picture = Rect::from_xywh(100., 50., 960., 540.);
        review.begin("Demo", (1920, 1080), 386, &timeline, Point::new(800., 400.));
        review
    }

    #[derive(Default)]
    struct Output {
        bytes: Vec<u8>,
        flushes: usize,
    }

    impl Write for Output {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            self.bytes.write(data)
        }

        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            Ok(())
        }
    }

    #[test]
    fn terminal_puts_feedback_first_and_keeps_copy_all_machine_readable() {
        let mut review = draft().with_output(OutputFormat::Terminal { color: false });
        let Mode::Draft(note) = &mut review.mode else {
            unreachable!()
        };
        note.text = "make it to the moon\n→ here\x1b[2J".into();
        note.image_path = Some("/tmp/fframes-review/123.png".into());
        let mut out = Output::default();
        review.send(&mut out);
        assert_eq!(out.flushes, 1);
        let plain = String::from_utf8(out.bytes).unwrap();
        assert!(plain.starts_with(
            "Review 1  make it to the moon   frame 386\n          → here\\u{1b}[2J\n"
        ));
        assert!(plain.contains("Demo / Scene 0 (local 386) / Scene 1 (local 26)"));
        assert!(plain.contains("00:00:12:26  pin (1400, 700)"));
        assert!(plain.ends_with("PNG  /tmp/fframes-review/123.png\n"));
        assert!(!plain.contains('\x1b'));
        let json = review.export();
        assert!(json.starts_with("{\"event\":\"fframes.review\",\"text\":\"make it to the moon"));
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["text"], "make it to the moon\n→ here\x1b[2J");
    }

    #[test]
    fn two_pins_on_the_same_frame_remain_distinct_in_both_formats() {
        let mut review =
            Review::new(Instant::now()).with_output(OutputFormat::Terminal { color: false });
        review.picture = Rect::from_wh(1920., 1080.);
        let timeline = TimelineIndex::new(30, 720, None);
        let mut out = Output::default();
        for (text, point) in [
            ("make it to the moon", Point::new(999., 760.)),
            ("make this 69", Point::new(405., 521.)),
        ] {
            review.begin("signal-lab", (1920, 1080), 214, &timeline, point);
            review.commit(text);
            review.send(&mut out);
        }
        assert_eq!(out.flushes, 2);
        let terminal = String::from_utf8(out.bytes).unwrap();
        let mut headers = terminal.lines().filter(|line| line.starts_with("Review "));
        assert_eq!(
            headers.next(),
            Some("Review 1  make it to the moon   frame 214")
        );
        assert_eq!(
            headers.next(),
            Some("Review 2  make this 69          frame 214")
        );
        let notes: Vec<serde_json::Value> = review
            .export()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(notes.len(), 2);
        assert_eq!(notes[0]["anchor"], serde_json::json!([999, 760]));
        assert_eq!(notes[1]["anchor"], serde_json::json!([405, 521]));
        assert_ne!(notes[0]["id"], notes[1]["id"]);
    }

    #[test]
    fn drawing_only_review_gives_the_agent_a_region_without_raw_points() {
        let mut review = draft().with_output(OutputFormat::Terminal { color: true });
        review.right_press(Point::new(800., 400.), false);
        review.move_to(Some(Point::new(780., 430.)));
        review.move_to(Some(Point::new(750., 410.)));
        review.release(MouseButton::Right);
        let mut out = Output::default();
        review.send(&mut out);
        let terminal = String::from_utf8(out.bytes).unwrap();
        assert!(terminal.contains("\x1b[") && terminal.contains("Annotation"));
        let event: serde_json::Value = serde_json::from_str(&review.export()).unwrap();
        assert_eq!(
            event["annotations"][0],
            serde_json::json!({
                "type":"stroke", "bounds":{"x":1300, "y":700, "width":100, "height":60}
            })
        );
    }

    #[test]
    fn one_flushed_line_matches_copy_including_overlapping_scenes() {
        let mut review = draft();
        review.commit("Move \"this\"\n→ here");
        review.right_press(Point::new(800., 400.), true);
        review.move_to(Some(Point::new(120., 100.)));
        review.release(MouseButton::Right);
        let expected = review.active().unwrap().json();
        let mut out = Output::default();
        review.send(&mut out);
        review.send(&mut out);
        assert_eq!(out.flushes, 1);
        let line = String::from_utf8(out.bytes).unwrap();
        assert_eq!(line, format!("{expected}\n"));
        assert_eq!(line.lines().count(), 1);
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["event"], "fframes.review");
        assert_eq!(value["text"], "Move \"this\"\n→ here");
        assert_eq!(value["timecode"], "00:00:12:26");
        assert_eq!(value["frame"], 386);
        assert_eq!(value["anchor"], serde_json::json!([1400, 700]));
        assert_eq!(value["scenes"][0]["local_frame"], 386);
        assert_eq!(value["scenes"][1]["local_frame"], 26);
        assert_eq!(
            value["annotations"][0],
            serde_json::json!({"type":"rect","x":40,"y":100,"width":1360,"height":600})
        );
        review.close();
        assert_eq!(review.view(0), Some(386));
        assert_eq!(review.active().unwrap().json(), expected);
        assert!(!review.editing());
    }

    #[test]
    fn copy_in_a_draft_takes_only_the_selection_until_the_key_is_released() {
        let copy = Key::Character("c");
        let mut review = draft();
        review.commit("text");
        review.key(Key::Character("a"), None, ModifiersState::SUPER);
        let copy_all = ModifiersState::CONTROL | ModifiersState::SHIFT;
        assert_eq!(review.key(copy.clone(), None, copy_all), None);
        assert!(review.clipboard.is_none());

        review.send(io::sink());
        let timeline = TimelineIndex::new(30, 900, None);
        review.begin("Demo", (1920, 1080), 12, &timeline, Point::new(400., 240.));
        review.commit("unsent");
        assert_eq!(
            review.key(copy.clone(), None, ModifiersState::CONTROL),
            None
        );

        let c = winit::keyboard::KeyCode::KeyC.into();
        assert!(review.copy_shortcut(copy, c, ModifiersState::CONTROL));
        assert!(review.held_copy(c, true));
        assert!(!review.held_copy(c, false));
        assert!(!review.held_copy(c, true));
    }

    #[test]
    fn copy_all_matches_stdout_across_frames_and_excludes_the_draft() {
        let mut review = draft();
        let mut out = Output::default();
        let command = ModifiersState::SUPER;
        assert_eq!(review.key(Key::Character("c"), None, command), None);
        review.commit("First\nline");
        review.press(Point::new(300., 200.), false);
        review.move_to(Some(Point::new(340., 210.)));
        review.release(MouseButton::Left);
        review.send(&mut out);
        let timeline = TimelineIndex::new(30, 900, None);
        let start = Point::new(400., 240.);
        review.begin("Demo", (1920, 1080), 12, &timeline, start);
        review.right_press(start, true);
        review.move_to(Some(Point::new(500., 310.)));
        review.release(MouseButton::Right);
        review.send(&mut out);
        assert_eq!(review.copy_label(), "Copy all (2)");
        assert_eq!(
            review.key(Key::Character("c"), None, command),
            Some(Action::CopyAll)
        );
        review.view(0);
        assert_eq!(
            review.key(Key::Character("c"), None, command),
            Some(Action::CopyAll)
        );
        review.begin("Demo", (1920, 1080), 800, &timeline, start);
        review.commit("unsent");
        review.key(Key::Character("a"), None, command);
        assert_eq!(
            review.key(Key::Character("C"), None, command | ModifiersState::SHIFT),
            Some(Action::CopyAll)
        );
        let exported = review.export();
        assert_eq!(exported.lines().count(), 2);
        assert_eq!(exported.as_bytes(), out.bytes);
    }

    #[test]
    fn outside_click_dismisses_blank_draft_without_adding_a_dot() {
        let mut review = draft();
        let click = Point::new(580., 320.);
        review.commit("  ");
        review.press(click, false);
        review.move_to(Some(Point::new(581., 319.)));
        assert_eq!(review.release(MouseButton::Left), Some(Action::Close));
        assert_eq!(review.active().unwrap().annotations, [] as [Mark; 0]);
        assert_eq!(
            review.press(Point::new(10., 20.), false),
            Some(Action::Close)
        );
        assert_eq!(review.focus_lost(), Some(Action::Close));
        review.commit("keep me");
        review.press(click, false);
        assert_eq!(review.release(MouseButton::Left), None);
        assert_eq!(review.active().unwrap().annotations, [] as [Mark; 0]);
        assert_eq!(review.focus_lost(), None);
    }

    #[test]
    fn focus_loss_keeps_completed_marks_and_cancels_the_current_drag() {
        let mut review = draft();
        review.right_press(Point::new(800., 400.), false);
        review.move_to(Some(Point::new(750., 410.)));
        review.release(MouseButton::Right);
        let original = review.active().unwrap().json();

        review.press(Point::new(300., 200.), true);
        review.move_to(Some(Point::new(360., 220.)));
        assert_eq!(review.focus_lost(), None);
        assert_eq!(review.release(MouseButton::Left), None);
        assert_eq!(review.active().unwrap().json(), original);
    }

    #[test]
    fn right_drag_draws_freehand_from_the_press_before_the_input_opens() {
        let mut review = draft();
        review.right_press(Point::new(800., 400.), false);
        review.move_to(Some(Point::new(780., 430.)));
        review.move_to(Some(Point::new(750., 410.)));
        let stroke = Mark::Stroke {
            points: vec![[1400, 700], [1360, 760], [1300, 720]],
        };
        assert_eq!(
            review.gesture.as_ref().unwrap().mark.as_ref(),
            Some(&stroke)
        );
        review.release(MouseButton::Right);
        assert_eq!(review.active().unwrap().annotations, [stroke]);
        assert!(review.editing());
    }

    #[test]
    fn shift_right_drag_previews_the_region_then_commits_only_on_right_release() {
        let mut review = draft();
        let start = Point::new(800., 400.);
        review.right_press(start, true);
        review.move_to(Some(Point::new(120., 100.)));
        let selection = Mark::Rect {
            x: 40,
            y: 100,
            width: 1360,
            height: 600,
        };
        assert_eq!(review.release(MouseButton::Left), None);
        assert_eq!(
            review.gesture.as_ref().unwrap().mark.as_ref(),
            Some(&selection)
        );
        assert_eq!(review.active().unwrap().annotations, [] as [Mark; 0]);
        assert_eq!(review.release(MouseButton::Right), None);
        assert_eq!(review.active().unwrap().annotations, [selection]);
        review.press(Point::new(300., 230.), false);
        assert_eq!(review.release(MouseButton::Left), Some(Action::Close));
    }

    #[test]
    fn a_right_click_with_jitter_opens_the_input_without_a_mark() {
        let mut review = draft();
        review.right_press(Point::new(800., 400.), false);
        review.move_to(Some(Point::new(801., 398.)));
        assert_eq!(review.release(MouseButton::Right), None);
        assert!(review.editing());
        assert_eq!(review.active().unwrap().annotations, [] as [Mark; 0]);
    }

    #[test]
    fn clips_strokes_and_undo_preserves_anchor() {
        let mut review = draft();
        review.press(Point::new(120., 60.), false);
        review.move_to(Some(Point::new(1500., 0.)));
        review.release(MouseButton::Left);
        review.move_to(Some(Point::new(200., 80.)));
        assert_eq!(
            review.active().unwrap().annotations,
            [Mark::Stroke {
                points: vec![[40, 20], [1919, 0]]
            }]
        );
        review.act(Action::Undo);
        let note = review.active().unwrap();
        assert_eq!(note.anchor, [1400, 700]);
        assert_eq!(note.annotations, [] as [Mark; 0]);
    }

    #[test]
    fn failed_output_preserves_draft_and_cancel_discards_it() {
        let mut review = draft();
        let mut output = Vec::new();
        review.send(&mut output);
        assert_eq!(output, [] as [u8; 0]);
        review.commit("retry");
        review.send(&mut [0u8; 0][..]);
        assert!(review.editing());
        assert_eq!(review.active().unwrap().text, "retry");
        review.close();
        review.send(&mut output);
        assert_eq!(output, [] as [u8; 0]);
        assert_eq!(review.frames().count(), 0);
    }

    #[test]
    fn option_moves_selects_and_deletes_unicode_words_in_both_directions() {
        use NamedKey::*;
        let option = ModifiersState::ALT;
        let mut review = draft();
        review.commit("Keep café 👩‍💻");
        review.key(Key::Named(Backspace), None, option);
        assert_eq!(review.active().unwrap().text, "Keep café ");
        review.key(Key::Named(ArrowLeft), None, option | ModifiersState::SHIFT);
        assert_eq!(review.editor.selection(), 5..11);
        review.key(Key::Named(Backspace), None, option);
        assert_eq!(review.active().unwrap().text, "Keep ");
        review.commit("this part");
        review.key(Key::Named(ArrowLeft), None, option);
        review.key(Key::Named(Delete), None, option);
        assert_eq!(review.active().unwrap().text, "Keep this ");
        review.key(Key::Named(Backspace), None, option);
        assert_eq!(review.active().unwrap().text, "Keep ");
        review.key(Key::Character("ø"), Some("ø"), option);
        assert_eq!(review.active().unwrap().text, "Keep ø");
    }

    #[test]
    fn control_word_and_line_deletion_stay_inside_the_comment() {
        let mut review = draft();
        review.commit("top\nedit clip_part...  ");
        let ctrl = ModifiersState::CONTROL;
        for expected in ["top\nedit clip_part", "top\nedit "] {
            assert_eq!(review.key(Key::Character("w"), Some("w"), ctrl), None);
            assert_eq!(review.active().unwrap().text, expected);
        }
        review.key(Key::Character("u"), None, ctrl);
        assert_eq!(review.active().unwrap().text, "top\n");
        review.commit("λ👩‍💻");
        review.key(Key::Character("h"), None, ctrl);
        assert_eq!(review.active().unwrap().text, "top\nλ");
        review.preedit("に".into());
        review.key(Key::Character("w"), None, ctrl);
        review.key(Key::Named(NamedKey::Backspace), None, ModifiersState::ALT);
        assert_eq!(review.active().unwrap().text, "top\nλ");
    }

    #[test]
    fn command_arrows_and_delete_use_the_current_line_or_whole_draft() {
        use NamedKey::*;
        let mut review = draft();
        let cmd = ModifiersState::SUPER;
        review.commit("one\ntwo three");
        review.key(Key::Named(ArrowLeft), None, cmd);
        assert_eq!(review.editor.selection(), 4..4);
        review.key(Key::Named(ArrowRight), None, ModifiersState::ALT);
        assert_eq!(review.editor.selection(), 7..7);
        review.key(Key::Named(Delete), None, cmd);
        assert_eq!(review.active().unwrap().text, "one\ntwo");
        review.key(Key::Named(Backspace), None, cmd);
        assert_eq!(review.active().unwrap().text, "one\n");
        review.key(Key::Named(ArrowUp), None, cmd);
        review.key(Key::Named(ArrowDown), None, cmd | ModifiersState::SHIFT);
        assert_eq!(review.editor.selection(), 0..4);
        review.key(Key::Named(Enter), None, ModifiersState::ALT);
        assert_eq!(review.active().unwrap().text, "\n");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_control_bindings_move_kill_yank_and_transpose() {
        let mut review = draft();
        review.commit("Keep\nHi 👋");
        let ctrl = ModifiersState::CONTROL;
        for ch in ["a", "f", "k"] {
            review.key(Key::Character(ch), None, ctrl);
        }
        assert_eq!(review.active().unwrap().text, "Keep\nH");
        for ch in ["y", "b", "d", "e", "t"] {
            review.key(Key::Character(ch), None, ctrl);
        }
        assert_eq!(review.active().unwrap().text, "Keep\nH i");
    }

    #[test]
    fn undo_and_redo_follow_text_and_drawings_in_order() {
        let mut review = draft();
        let cmd = ModifiersState::SUPER;
        let redo = cmd | ModifiersState::SHIFT;
        let undo_key = Key::Character("z");
        let redo_key = Key::Character("Z");
        review.commit("Move this");
        review.right_press(Point::new(300., 400.), false);
        review.move_to(Some(Point::new(450., 500.)));
        review.release(MouseButton::Right);
        review.key(Key::Named(NamedKey::Backspace), None, ModifiersState::ALT);
        assert_eq!(review.active().unwrap().text, "Move ");
        assert_eq!(review.key(undo_key, None, cmd), Some(Action::Undo));
        review.act(Action::Undo);
        assert_eq!(review.active().unwrap().text, "Move this");
        assert_eq!(review.active().unwrap().annotations.len(), 1);
        review.act(Action::Undo);
        assert_eq!(review.active().unwrap().annotations, [] as [Mark; 0]);
        assert_eq!(review.key(redo_key, None, redo), Some(Action::Redo));
        review.act(Action::Redo);
        review.act(Action::Redo);
        assert_eq!(review.active().unwrap().text, "Move ");
        assert_eq!(review.active().unwrap().annotations.len(), 1);
        review.act(Action::Undo);
        review.key(Key::Character("a"), None, cmd);
        review.commit("New");
        review.act(Action::Redo);
        assert_eq!(review.active().unwrap().text, "New");
        review.act(Action::Undo);
        assert_eq!(review.editor.selection(), 0..9);
    }

    #[test]
    fn editing_handles_shortcuts_graphemes_and_composition() {
        let mut review = draft();
        let plain = ModifiersState::empty();
        review.key(Key::Character("q"), Some("q"), plain);
        review.key(Key::Named(NamedKey::Space), None, plain);
        review.commit("👩‍💻");
        review.key(Key::Named(NamedKey::Backspace), None, plain);
        review.key(Key::Named(NamedKey::Enter), None, ModifiersState::SHIFT);
        review.preedit("ka".into());
        assert_eq!(review.key(Key::Named(NamedKey::Enter), None, plain), None);
        review.commit("か");
        assert_eq!(review.active().unwrap().text, "q \nか");
        review.key(Key::Character("a"), None, ModifiersState::SUPER);
        review.commit("new");
        assert_eq!(review.active().unwrap().text, "new");
        assert_eq!(
            review.key(Key::Named(NamedKey::Enter), None, plain),
            Some(Action::Send)
        );
    }
}
