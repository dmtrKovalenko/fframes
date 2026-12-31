use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition};
use winit::event::{
    DeviceId, ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, TouchPhase, WindowEvent,
};
use winit::event_loop::{ActiveEventLoop, ControlFlow};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{CursorIcon, Fullscreen, Window, WindowId};

use crate::controls::{Control, ControlsState};
use crate::error::PlayerError;
use crate::motion::{Intent, Motion, Timing};
use crate::options::PlayerBackend;
use crate::presenter::{Presenter, WorkerBackend};
use crate::review::{Action, OutputFormat, Review};
use crate::scheduler::Scheduler;
use crate::studio::{Studio, StudioLayout, StudioScroll};
use fframes_skia_renderer::skia_safe::{Contains, Point};

/// The focus dock hides after this long without pointer movement while playing.
const CONTROLS_IDLE_TIMEOUT: Duration = Duration::from_millis(2500);
/// Redraw interval while something of the chrome is moving.
const MOTION_FRAME: Duration = Duration::from_micros(8333);

#[derive(Default)]
struct TimelineDivider {
    last_press: Option<(Instant, Point)>,
    /// Height + pointer Y keeps the picked point under the cursor throughout a drag.
    anchor: f32,
}

impl TimelineDivider {
    /// Two clicks in place restore automatic sizing. A drag cancels the first click.
    fn press(&mut self, point: Point, height: f32, now: Instant) -> bool {
        if let Some((at, start)) = self.last_press.take()
            && now.duration_since(at) <= Duration::from_millis(450)
            && (point - start).length() <= 5.
        {
            return true;
        }
        self.last_press = Some((now, point));
        self.anchor = height + point.y;
        false
    }

    fn drag(&mut self, point: Point) -> Option<f32> {
        if let Some((_, start)) = self.last_press
            && (point.y - start.y).abs() < 2.
        {
            return None;
        }
        self.last_press = None;
        Some(self.anchor - point.y)
    }
}

/// A frame worker finished a playback or filmstrip job.
pub(crate) enum FrameReady {
    Playback,
    Failed { position: u64, epoch: u64 },
    Thumbnail(usize, fframes_skia_renderer::skia_safe::Image),
}

/// Playback clock in player positions (see `scheduler`), driven by wall time.
struct Clock {
    fps: f64,
    anchor_position: f64,
    /// `Some` while playing.
    anchor_instant: Option<Instant>,
}

impl Clock {
    fn position(&self) -> u64 {
        self.exact_position() as u64
    }

    fn exact_position(&self) -> f64 {
        match self.anchor_instant {
            Some(instant) => self.anchor_position + instant.elapsed().as_secs_f64() * self.fps,
            None => self.anchor_position,
        }
    }

    fn is_playing(&self) -> bool {
        self.anchor_instant.is_some()
    }

    fn set(&mut self, position: u64, playing: bool) {
        self.anchor_position = position as f64;
        self.anchor_instant = playing.then(Instant::now);
    }

    /// When the next frame is due.
    fn next_frame_at(&self) -> Option<Instant> {
        let instant = self.anchor_instant?;
        let next = (self.exact_position().floor() + 1.) - self.anchor_position;
        Some(instant + Duration::from_secs_f64(next / self.fps))
    }
}

pub(crate) struct AppConfig<'a> {
    pub review_output: OutputFormat,
    pub studio: Studio,
    pub title: &'a str,
    pub video_size: (u32, u32),
    pub window_size: LogicalSize<u32>,
    pub fit_to_screen: bool,
    pub backend: PlayerBackend,
    pub vsync: bool,
    pub fps: usize,
    pub duration_in_frames: usize,
    pub background: fframes::Color,
    pub looping: bool,
    pub autoplay: bool,
    pub start_frame: usize,
}

pub(crate) struct App<'s> {
    config: AppConfig<'s>,
    scheduler: &'s Scheduler,
    worker_backend: &'s WorkerBackend,
    #[cfg(feature = "audio")]
    audio: Option<&'s crate::audio::AudioOutput>,

    window: Option<Rc<Window>>,
    /// The tree on screen. Skia copies its video frames to the GPU during the flush.
    current: Option<(u64, fframes::usvgr::Tree)>,
    presenter: Option<Presenter>,
    redraw_pending: bool,
    pub(crate) error: Option<PlayerError>,

    clock: Clock,
    looping: bool,
    /// Toggled with `b`.
    controls_enabled: bool,
    controls_visible: bool,
    motion: Motion,
    /// Something of the chrome moved at the last check: one more frame then draws the
    /// settled values, even when that frame was late.
    was_animating: bool,
    needs_redraw: bool,

    cursor: PhysicalPosition<f64>,
    cursor_inside: bool,
    /// The pointer is hidden with the dock while the video plays in the focus view.
    cursor_hidden: bool,
    last_pointer_activity: Instant,
    hovered: Option<Control>,
    /// The button under a held pointer.
    pressed: Option<Control>,
    drag: Option<Control>,
    scene_press_axis: f32,
    divider: TimelineDivider,
    /// The latest paused seek, including steps made while a frame is being prepared.
    scrub_target: Option<usize>,
    studio_open: bool,
    scroll: StudioScroll,
    /// Device, pixel vs line units, and fraction of a step over the time display.
    clock_scroll: Option<(DeviceId, bool, f64)>,
    review: Review,
    modifiers: ModifiersState,

    stats_since: Instant,
    /// New frames drawn into the window since `stats_since`. Frames taken from the
    /// scheduler can be replaced before a redraw, so they are not counted.
    frames_shown: usize,
    /// The position of the frame last drawn into the window.
    presented: Option<u64>,
    shown_fps: f64,
}

impl<'s> App<'s> {
    pub(crate) fn new(
        config: AppConfig<'s>,
        scheduler: &'s Scheduler,
        worker_backend: &'s WorkerBackend,
        #[cfg(feature = "audio")] audio: Option<&'s crate::audio::AudioOutput>,
    ) -> Self {
        let now = Instant::now();
        let clock = Clock {
            fps: config.fps as f64,
            anchor_position: 0.,
            anchor_instant: None,
        };

        let mut app = Self {
            looping: config.looping,
            scheduler,
            worker_backend,
            #[cfg(feature = "audio")]
            audio,
            window: None,
            presenter: None,
            redraw_pending: false,
            error: None,
            clock,
            current: None,
            controls_enabled: true,
            controls_visible: true,
            motion: Motion::new(
                Intent {
                    studio: true,
                    dock: false,
                    playing: config.autoplay,
                    looping: config.looping,
                    hovered: None,
                    pressed: None,
                },
                Timing::DEFAULT,
                now,
            ),
            was_animating: false,
            needs_redraw: true,
            cursor: PhysicalPosition::default(),
            cursor_inside: false,
            cursor_hidden: false,
            last_pointer_activity: now,
            hovered: None,
            pressed: None,
            drag: None,
            scene_press_axis: 0.,
            divider: TimelineDivider::default(),
            scrub_target: None,
            studio_open: true,
            scroll: StudioScroll::default(),
            clock_scroll: None,
            review: Review::new(now).with_output(config.review_output),
            modifiers: ModifiersState::default(),
            stats_since: now,
            frames_shown: 0,
            presented: None,
            shown_fps: 0.,
            config,
        };

        let start = app.config.start_frame.min(app.last_frame()) as u64;
        app.seek_to(start, app.config.autoplay);
        app
    }

    fn last_frame(&self) -> usize {
        self.config.duration_in_frames.saturating_sub(1)
    }

    fn current_frame(&self) -> usize {
        let position = self
            .current
            .as_ref()
            .map_or_else(|| self.clock.position(), |(position, _)| *position);

        self.scheduler.frame_of(position, self.looping)
    }

    /// Seeks to `position`, reusing prepared scenes when possible.
    fn seek_to(&mut self, position: u64, playing: bool) {
        // A review jump replaces any pending seek. Keep its destination available
        // to Space and frame stepping even before the picture arrives.
        self.scrub_target = (!playing).then(|| self.scheduler.frame_of(position, self.looping));
        if !self.scheduler.seek_buffered(position, self.looping) {
            self.scheduler.seek(position, self.looping);
        }
        self.set_playback(position, playing);
    }

    fn set_playback(&mut self, position: u64, playing: bool) {
        self.clock.set(position, playing);
        #[cfg(feature = "audio")]
        if let Some(audio) = self.audio {
            audio.reset(position, self.config.fps, playing, self.looping);
        }
    }

    fn playhead(&self) -> usize {
        self.scrub_target.unwrap_or_else(|| self.current_frame())
    }

    fn seek_to_frame(&mut self, frame: i64) {
        let frame = frame.clamp(0, self.last_frame() as i64) as usize;
        if self.clock.is_playing() {
            self.seek_to(frame as u64, true);
        } else {
            self.seek_paused(frame);
        }
    }

    /// Finish one frame before requesting the latest destination. Restarting the
    /// workers for every key repeat or pointer move can starve the preview.
    fn seek_paused(&mut self, frame: usize) {
        if let Some(target) = &mut self.scrub_target {
            *target = frame;
        } else {
            if !self.clock.is_playing()
                && self.current.is_some()
                && frame == self.current_frame()
                && self.clock.position() == frame as u64
            {
                return;
            }
            self.seek_to(frame as u64, false);
        }
        self.needs_redraw = true;
    }

    fn toggle_looping(&mut self) {
        let position = self.playhead() as u64;
        // A position past the first lap would clamp to the final frame once
        // looping is off. Preserve the loaded and presented pictures separately.
        let frame = |p| self.scheduler.frame_of(p, self.looping) as u64;
        if let Some((loaded, _)) = &mut self.current {
            *loaded = frame(*loaded);
        }
        self.presented = self.presented.map(frame);
        self.looping = !self.looping;
        self.seek_to(position, self.clock.is_playing());
    }

    fn toggle_play(&mut self) {
        let frame = self.playhead();
        let playing = !self.clock.is_playing();
        let position = self.clock.position();
        if playing && !self.looping && frame >= self.last_frame() {
            self.seek_to(0, true);
        } else if self.scheduler.frame_of(position, self.looping) == frame {
            // Keep the in-flight frame and any prepared frames ahead of it.
            self.scrub_target = None;
            self.set_playback(position, playing);
        } else {
            self.seek_to(frame as u64, playing);
        }
    }

    /// Advances the clock and picks up the frame that should be on screen now.
    fn tick(&mut self) {
        self.needs_redraw |= self.review.expire_feedback(Instant::now());
        let mut position = self.clock.position();

        if !self.looping && position >= self.last_frame() as u64 {
            position = self.last_frame() as u64;
            if self.clock.is_playing() {
                self.clock.set(position, false);
            }
        }

        if let Some(frame) = self.scheduler.take(position) {
            let next_frame = self.scheduler.frame_of(frame.0, self.looping);
            self.current = Some(frame);
            self.needs_redraw = true;
            self.finish_scrub(next_frame);
        }

        let controls_visible = self.controls_should_be_visible();
        if controls_visible != self.controls_visible {
            self.controls_visible = controls_visible;
            self.needs_redraw = true;
        }
        self.follow_motion();

        if self.needs_redraw {
            self.needs_redraw = false;
            if let Some(window) = &self.window {
                self.redraw_pending = true;
                window.request_redraw();
            }
        }

        self.update_stats();
    }

    fn finish_scrub(&mut self, frame: usize) {
        if let Some(target) = self.scrub_target.take() {
            if target != frame {
                self.seek_to(target as u64, false);
            }
            self.needs_redraw = true;
        }
    }

    fn frame_ready(&mut self, event: FrameReady) {
        match event {
            FrameReady::Thumbnail(slot, image) => {
                self.config
                    .studio
                    .set_thumbnail(slot, image, Instant::now());
                self.needs_redraw = true;
            }
            FrameReady::Failed { position, epoch }
                if self.scheduler.is_current_seek(position, epoch) =>
            {
                self.finish_scrub(self.scheduler.frame_of(position, self.looping));
            }
            FrameReady::Playback | FrameReady::Failed { .. } => {}
        }
    }

    fn update_stats(&mut self) {
        let now = Instant::now();
        let stats_elapsed = now.duration_since(self.stats_since).as_secs_f64();
        if stats_elapsed >= 1. {
            self.shown_fps = self.frames_shown as f64 / stats_elapsed;
            self.frames_shown = 0;
            self.stats_since = now;
        }
    }

    fn review_action(&mut self, action: Action) {
        let editing = self.review.editing();
        match action {
            Action::New => {
                // Pin the frame that was actually presented, even if playback is behind.
                let frame = self.presented.map_or_else(
                    || self.current_frame(),
                    |p| self.scheduler.frame_of(p, self.looping),
                );
                self.seek_to(frame as u64, false);
                self.review.begin(
                    self.config.title,
                    self.config.video_size,
                    frame,
                    &self.config.studio.index,
                    self.pointer(),
                );
            }
            Action::View(index) => {
                if let Some(frame) = self.review.view(index) {
                    self.seek_to(frame as u64, false);
                }
            }
            Action::Send => {
                let frame = self.current_frame();
                self.review.submit(
                    frame,
                    self.current.as_ref().map(|(_, tree)| tree),
                    self.presenter.as_mut(),
                );
            }
            Action::Close => self.review.close(),
            _ => self.review.act(action),
        }
        self.set_drag(None);
        self.hovered = None;
        self.pressed = None;
        if let Some(window) = &self.window {
            if self.review.editing() != editing {
                window.set_ime_allowed(self.review.editing());
            }
            window.set_cursor(self.review.cursor(self.pointer()));
        }
        self.needs_redraw = true;
    }

    fn handle_key(&mut self, event_loop: &ActiveEventLoop, event: KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }

        let copy_shortcut = (self.modifiers.control_key() || self.modifiers.super_key())
            && matches!(event.logical_key.as_ref(), Key::Character("c" | "C"));
        if self.review.is_open() || copy_shortcut {
            if !self.review.editing() && event.logical_key == Key::Named(NamedKey::Space) {
                self.review_action(Action::Close);
                self.toggle_play();
                return;
            }
            if let Some(action) = self.review.key(
                event.logical_key.as_ref(),
                event.text.as_deref(),
                self.modifiers,
            ) {
                self.review_action(action);
            }
            self.needs_redraw = true;
            return;
        }
        let frame = self.playhead() as i64;
        let second = self.config.fps as i64;
        match event.logical_key.as_ref() {
            Key::Named(NamedKey::Space) => self.toggle_play_with_flash(),
            Key::Named(NamedKey::Escape) | Key::Character("q") => event_loop.exit(),
            Key::Named(NamedKey::ArrowLeft) | Key::Character("h") => {
                self.seek_to_frame(frame - second);
            }
            Key::Named(NamedKey::ArrowRight) | Key::Character("l") => {
                self.seek_to_frame(frame + second);
            }
            Key::Named(NamedKey::ArrowDown) | Key::Character("j" | ",") => self.step(frame - 1),
            Key::Named(NamedKey::ArrowUp) | Key::Character("k" | ".") => self.step(frame + 1),
            Key::Named(NamedKey::Home) | Key::Character("g") => self.seek_to_frame(0),
            Key::Named(NamedKey::End) | Key::Character("G") => {
                self.seek_to_frame(self.last_frame() as i64);
            }
            Key::Character("r") => self.toggle_looping(),
            Key::Character("b") => {
                self.controls_enabled = !self.controls_enabled;
                self.needs_redraw = true;
            }
            Key::Character("t" | "T") if !event.repeat => {
                self.set_studio(!self.modifiers.shift_key() || self.is_fullscreen());
            }
            Key::Character("[" | "]") => {
                let next = event.logical_key == Key::Character("]".into());
                if let Some(target) = self.config.studio.adjacent_scene(frame as usize, next) {
                    self.seek_to_frame(target as i64);
                }
            }
            Key::Character("f") => self.toggle_fullscreen(),
            Key::Character(digit) if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                let tenth = i64::from(digit.as_bytes()[0] - b'0');
                self.seek_to_frame(self.config.duration_in_frames as i64 * tenth / 10);
            }
            _ => {}
        }
    }

    /// Frame stepping always pauses.
    fn step(&mut self, frame: i64) {
        self.seek_paused(frame.clamp(0, self.last_frame() as i64) as usize);
    }

    fn scroll_clock(
        &mut self,
        device: DeviceId,
        delta: MouseScrollDelta,
        phase: TouchPhase,
        scale: f64,
    ) {
        if matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled)
            || self.drag.is_some()
            || self.pressed.is_some()
            || !self.modifiers.is_empty()
        {
            self.clock_scroll = None;
            return;
        }
        // A trackpad can send many small movements for one step. Measure
        // distance in logical pixels so the gesture works the same at any DPI.
        let (x, mut y, pixels) = match delta {
            MouseScrollDelta::LineDelta(x, y) => (f64::from(x), f64::from(y), false),
            MouseScrollDelta::PixelDelta(p) => {
                let pixels_per_step = 32. * scale;
                (p.x / pixels_per_step, p.y / pixels_per_step, true)
            }
        };
        if phase == TouchPhase::Started {
            self.clock_scroll = None;
        }
        if !x.is_finite() || !y.is_finite() || y.abs() <= x.abs() {
            return;
        }
        if let Some((source, was_pixels, fraction)) = self.clock_scroll
            && source == device
            && was_pixels == pixels
            && y.signum() == fraction.signum()
        {
            y += fraction;
            // LineDelta supplies f32 values: 0.9 and 0.1 added in f64 fall
            // just short of a full line. Snap only at a whole-step boundary.
            let nearest = y.round();
            if !pixels && nearest != 0. && (y - nearest).abs() < f64::from(f32::EPSILON) {
                y = nearest;
            }
        }
        let fraction = y.fract();
        self.clock_scroll = (fraction != 0.).then_some((device, pixels, fraction));
        let steps = y as i64;
        if steps != 0 {
            self.step((self.playhead() as i64).saturating_sub(steps));
        }
    }

    fn studio_layout(&self) -> Option<&StudioLayout> {
        self.presenter.as_ref()?.studio_layout.as_ref()
    }

    fn pointer(&self) -> Point {
        let scale = self.window.as_ref().map_or(1., |w| w.scale_factor());
        let pos = self.cursor.to_logical::<f32>(scale);
        Point::new(pos.x, pos.y)
    }

    fn invalidate_view(&mut self) {
        self.needs_redraw = true;
    }

    /// A drag along the timeline or the seek slider turns lookahead off: the workers
    /// prepare only the frame under the pointer until the button is released.
    fn set_drag(&mut self, drag: Option<Control>) {
        self.clock_scroll = None;
        self.drag = drag;
        self.scheduler
            .set_scrubbing(matches!(drag, Some(Control::Seek | Control::Timeline)));
    }

    fn set_studio(&mut self, visible: bool) {
        if self.studio_open == visible {
            return;
        }
        self.studio_open = visible;
        self.set_drag(None);
        self.hovered = None;
        self.last_pointer_activity = Instant::now();
        self.needs_redraw = true;
    }

    fn toggle_fullscreen(&mut self) {
        self.set_studio(true);
        let Some(window) = &self.window else { return };
        let fullscreen = match window.fullscreen() {
            Some(_) => None,
            None => Some(Fullscreen::Borderless(None)),
        };
        window.set_fullscreen(fullscreen);
    }

    fn is_fullscreen(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.fullscreen().is_some())
    }

    /// What the chrome should show; the motion follows it.
    fn intent(&self) -> Intent {
        Intent {
            studio: self.studio_open,
            dock: self.controls_visible && !self.studio_open,
            playing: self.clock.is_playing(),
            looping: self.looping,
            // A slider drag keeps its thumb lit when the pointer leaves the track
            hovered: if matches!(self.drag, Some(Control::Seek | Control::ResizeTimeline)) {
                self.drag
            } else {
                self.hovered
            },
            pressed: self.pressed,
        }
    }

    /// Points every motion of the chrome at the current state, hides the pointer with
    /// the dock, and keeps redrawing while something moves.
    fn follow_motion(&mut self) {
        let now = Instant::now();
        self.motion.follow(self.intent(), now);
        let animating = self.is_animating(now);
        if animating || self.was_animating {
            self.needs_redraw = true;
        }
        self.was_animating = animating;

        let hide_cursor = !self.review.is_open()
            && !self.studio_open
            && !self.controls_visible
            && self.cursor_inside;
        if hide_cursor != self.cursor_hidden {
            self.cursor_hidden = hide_cursor;
            if let Some(window) = &self.window {
                window.set_cursor_visible(!hide_cursor);
            }
        }
    }

    /// Whether another frame is needed: a motion of the chrome, or a thumbnail that is
    /// still fading in (its fade is kept by the studio, not by the motion).
    fn is_animating(&self, now: Instant) -> bool {
        self.review.animating(now)
            || self.motion.is_moving(now)
            || self
                .config
                .studio
                .is_fading_in(now, self.motion.thumbnail_fade())
    }

    /// Playback toggled on the video itself (a click, the space key): flash the new state
    /// in the middle of the picture, where the eye is.
    fn toggle_play_with_flash(&mut self) {
        self.toggle_play();
        self.motion.flash(self.clock.is_playing(), Instant::now());
        self.needs_redraw = true;
    }

    /// Always shown while paused, while playing only after recent pointer activity.
    fn controls_should_be_visible(&self) -> bool {
        self.controls_enabled
            && (!self.clock.is_playing()
                || self.drag.is_some()
                || (self.cursor_inside && self.hovered.is_some())
                || self.last_pointer_activity.elapsed() < CONTROLS_IDLE_TIMEOUT)
    }

    fn over_copy_button(&self, point: Point) -> bool {
        self.studio_open
            && !self.review.panel_contains(point)
            && self
                .studio_layout()
                .and_then(|layout| layout.copy_button(&self.review))
                .is_some_and(|rect| rect.contains(point))
    }

    fn control_under_cursor(&self) -> Option<Control> {
        let point = self.pointer();
        if self.review.is_open() && self.review.panel_contains(point) {
            return None;
        }
        if self.over_copy_button(point) {
            return Some(Control::CopyAll);
        }
        if let Some(i) = self.review.card_at(point) {
            return Some(Control::Review(i));
        }
        if self.studio_open
            && let Some(layout) = self.studio_layout()
        {
            if let Some(i) = layout.review_at(&self.review, point, self.config.duration_in_frames) {
                return Some(Control::Review(i));
            }
            return layout.hit(point, &self.config.studio);
        }
        if self.controls_visible
            && let Some(control) = self
                .presenter
                .as_ref()?
                .controls_layout()
                .hit(self.cursor.x as f32, self.cursor.y as f32)
        {
            return Some(control);
        }
        let layout = self.studio_layout()?;
        (self.controls_visible && layout.focus_hit(point)).then_some(Control::Focus)
    }

    fn seek_to_cursor(&mut self) {
        let Some(presenter) = &self.presenter else {
            return;
        };
        if self.drag == Some(Control::Timeline) {
            if let Some(ui) = self.studio_layout() {
                let frame =
                    ui.frame_at(ui.time_axis(self.pointer()), self.config.duration_in_frames);
                self.seek_paused(frame);
            }
            return;
        }
        let progress = f64::from(
            presenter
                .controls_layout()
                .progress_at(self.cursor.x as f32),
        );
        let frame = (progress * self.last_frame() as f64).round() as i64;
        self.seek_to_frame(frame);
    }

    fn on_pointer_moved(&mut self, position: PhysicalPosition<f64>) {
        self.cursor = position;
        self.cursor_inside = true;
        self.last_pointer_activity = Instant::now();

        if self.drag == Some(Control::ResizeTimeline) {
            if let Some(height) = self.divider.drag(self.pointer())
                && let Some(presenter) = &mut self.presenter
            {
                presenter.set_timeline_height(Some(height));
                self.needs_redraw = true;
            }
            return;
        }

        if self.review.is_open() {
            let point = self.pointer();
            self.review.move_to(Some(point));
            let copy = self.over_copy_button(point);
            let divider = self.studio_open
                && !self.review.panel_contains(point)
                && self.studio_layout().is_some_and(|ui| ui.on_divider(point));
            self.hovered = if divider {
                Some(Control::ResizeTimeline)
            } else {
                copy.then_some(Control::CopyAll)
            };
            if let Some(window) = &self.window {
                window.set_cursor(if divider {
                    CursorIcon::NsResize
                } else if copy {
                    CursorIcon::Pointer
                } else {
                    self.review.cursor(point)
                });
            }
            self.needs_redraw = true;
            return;
        }
        if matches!(self.drag, Some(Control::Scene(_)))
            && self.studio_layout().is_some_and(|ui| {
                (ui.time_axis(self.pointer()) - self.scene_press_axis).abs() >= 3.
            })
        {
            self.set_drag(Some(Control::Timeline));
        }
        if matches!(self.drag, Some(Control::Seek | Control::Timeline)) {
            self.seek_to_cursor();
        }

        let hovered = self.control_under_cursor();
        if matches!(hovered, Some(Control::Timeline | Control::Scene(_))) {
            self.needs_redraw = true;
        }
        if hovered != self.hovered {
            self.clock_scroll = None;
            self.hovered = hovered;
            self.needs_redraw = true;

            if let Some(window) = &self.window {
                window.set_cursor(match hovered {
                    None | Some(Control::Bar | Control::Clock) => CursorIcon::Default,
                    Some(Control::ResizeTimeline) => CursorIcon::NsResize,
                    Some(Control::Timeline)
                        if self.studio_layout().is_some_and(|ui| ui.portrait) =>
                    {
                        CursorIcon::NsResize
                    }
                    Some(Control::Timeline) => CursorIcon::EwResize,
                    Some(_) => CursorIcon::Pointer,
                });
            }
        }

        // Bring the controls back without waiting for the next frame.
        if !self.controls_visible && self.controls_should_be_visible() {
            self.controls_visible = true;
            self.needs_redraw = true;
        }
        self.follow_motion();
        if self.needs_redraw
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    fn on_right_pressed(&mut self) {
        let point = self.pointer();
        if self.drag == Some(Control::ResizeTimeline)
            || !self.cursor_inside
            || !self.review.picture.contains(point)
        {
            return;
        }
        if !self.review.is_open() && self.control_under_cursor().is_none() {
            self.review_action(Action::New);
        }
        self.review.right_press(point, self.modifiers.shift_key());
        self.needs_redraw = true;
    }

    fn on_pointer_pressed(&mut self) {
        let control = self.control_under_cursor();
        if control != Some(Control::ResizeTimeline) {
            self.divider.last_press = None;
        }
        if self.review.is_open()
            && !matches!(control, Some(Control::CopyAll | Control::ResizeTimeline))
        {
            if let Some(action) = self
                .review
                .press(self.pointer(), self.modifiers.shift_key())
            {
                self.review_action(action);
            }
            self.needs_redraw = true;
            return;
        }
        let frame = self.playhead() as i64;
        let second = self.config.fps as i64;

        self.pressed = control.filter(|control| {
            matches!(
                control,
                Control::Back
                    | Control::Clock
                    | Control::PlayPause
                    | Control::Forward
                    | Control::Loop
                    | Control::Fullscreen
                    | Control::Focus
            )
        });
        match control {
            Some(Control::ResizeTimeline) => {
                let point = self.pointer();
                let Some(presenter) = &mut self.presenter else {
                    return;
                };
                let Some(ui) = &presenter.studio_layout else {
                    return;
                };
                if self.divider.press(point, ui.panel_height(), Instant::now()) {
                    presenter.set_timeline_height(None);
                    self.on_pointer_moved(self.cursor);
                } else {
                    self.set_drag(Some(Control::ResizeTimeline));
                }
            }
            Some(Control::Review(i)) => self.review_action(Action::View(i)),
            Some(Control::Back) => self.seek_to_frame(frame - second),
            Some(Control::Forward) => self.seek_to_frame(frame + second),
            Some(control @ (Control::Seek | Control::Timeline)) => {
                self.set_drag(Some(control));
                self.seek_to_cursor();
            }
            Some(control @ Control::Scene(_)) => {
                if let Some(ui) = self.studio_layout() {
                    self.scene_press_axis = ui.time_axis(self.pointer());
                }
                self.set_drag(Some(control));
            }
            Some(Control::Focus) => self.set_studio(true),
            Some(Control::Loop) => self.toggle_looping(),
            Some(Control::Fullscreen) => self.toggle_fullscreen(),
            Some(Control::CopyAll) => self.review.act(Action::CopyAll),
            Some(Control::Bar | Control::Clock) => {}
            Some(Control::PlayPause) => self.toggle_play(),
            // Clicking the video itself toggles playback too
            None => self.toggle_play_with_flash(),
        }
        self.follow_motion();
        self.needs_redraw = true;
    }

    fn on_pointer_released(&mut self, button: MouseButton) {
        if button == MouseButton::Left && self.drag == Some(Control::ResizeTimeline) {
            self.set_drag(None);
            self.on_pointer_moved(self.cursor);
            self.needs_redraw = true;
            return;
        }
        if self.review.is_open() {
            if let Some(action) = self.review.release(button) {
                self.review_action(action);
            }
            self.needs_redraw = true;
            return;
        }
        if button != MouseButton::Left {
            return;
        }
        self.pressed = None;
        let drag = self.drag;
        self.set_drag(None);
        if let Some(control @ Control::Scene(start)) = drag
            && self.control_under_cursor() == Some(control)
        {
            self.step(start as i64);
        }
        self.follow_motion();
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn redraw(&mut self) -> Result<(), PlayerError> {
        self.redraw_pending = false;
        let controls = ControlsState {
            frame: self.playhead(),
            duration_in_frames: self.config.duration_in_frames,
            fps: self.config.fps,
            fullscreen: self.is_fullscreen(),
            pointer: (!self.review.is_open()
                && self.cursor_inside
                && self.studio_open
                && self.drag.is_none())
            .then(|| self.pointer()),
            shown_fps: self.clock.is_playing().then_some(self.shown_fps),
            cpu: self.presenter.as_ref().is_some_and(|p| !p.is_gpu()),
            motion: self.motion.sample(Instant::now()),
        };

        // The scrub target can cross a cut before its frame is ready.
        let displayed_frame = self.current_frame();
        if let Some(presenter) = self.presenter.as_mut() {
            presenter.present(
                self.current.as_ref().map(|(_, tree)| tree),
                displayed_frame,
                &controls,
                &self.config.studio,
                &self.scroll,
                &mut self.review,
            )?;
            if self.review.editing()
                && let Some(window) = &self.window
            {
                let caret = self.review.caret();
                window.set_ime_cursor_area(
                    winit::dpi::LogicalPosition::new(caret.x, caret.y),
                    LogicalSize::new(1., 18.),
                );
            }

            let position = self.current.as_ref().map(|(position, _)| *position);
            if position.is_some() && position != self.presented {
                self.frames_shown += 1;
            }
            self.presented = position;
        }

        Ok(())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: PlayerError) {
        self.error = Some(error);
        event_loop.exit();
    }
}

impl ApplicationHandler<FrameReady> for App<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        if self.config.fit_to_screen
            && let Some(monitor) = event_loop
                .primary_monitor()
                .or_else(|| event_loop.available_monitors().next())
        {
            let screen = monitor.size().to_logical::<f64>(monitor.scale_factor());
            // Leave room for the window decorations and desktop controls.
            let available = (screen.height - 72.).max(1.);
            let video_height = f64::from(self.config.window_size.height);
            let aspect = f64::from(self.config.studio.video_aspect);
            let (width, height) = if aspect < 1. {
                let height = video_height.min(available);
                (
                    height * aspect + f64::from(crate::studio::PORTRAIT_SIDEBAR_WIDTH),
                    height,
                )
            } else {
                let height = StudioLayout::window_height(
                    video_height as f32,
                    available as f32,
                    self.config.studio.tracks(),
                );
                (f64::from(self.config.window_size.width), f64::from(height))
            };
            self.config.window_size = LogicalSize::new(
                width.min(screen.width - 24.).max(1.).round() as u32,
                height.round() as u32,
            );
        }

        let attributes = Window::default_attributes()
            .with_title(self.config.title)
            .with_theme(Some(winit::window::Theme::Dark))
            .with_min_inner_size(LogicalSize::new(320, 240))
            .with_inner_size(self.config.window_size);

        let window = match event_loop.create_window(attributes) {
            Ok(window) => Rc::new(window),
            Err(err) => return self.fail(event_loop, err.into()),
        };

        match Presenter::new(window.clone(), &self.config) {
            Ok(presenter) => {
                let _ = self.worker_backend.set(presenter.backend());
                self.presenter = Some(presenter);
            }
            Err(err) => return self.fail(event_loop, err),
        }

        self.window = Some(window);
        self.needs_redraw = true;
    }

    fn user_event(&mut self, _event_loop: &ActiveEventLoop, event: FrameReady) {
        self.frame_ready(event);
        self.tick();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                // Native fullscreen also enters via the window manager.
                if self.is_fullscreen() {
                    self.set_studio(true);
                }
                if let Some(Err(err)) = self.presenter.as_mut().map(Presenter::resize) {
                    return self.fail(event_loop, err);
                }
                self.invalidate_view();
            }
            WindowEvent::RedrawRequested => {
                if let Err(err) = self.redraw() {
                    self.fail(event_loop, err);
                }
            }
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::Ime(event) if self.review.editing() => {
                match event {
                    Ime::Preedit(text, _) => self.review.preedit(text),
                    Ime::Commit(text) => self.review.commit(&text),
                    Ime::Disabled => self.review.preedit(String::new()),
                    Ime::Enabled => {}
                }
                self.needs_redraw = true;
            }
            WindowEvent::KeyboardInput { event, .. } => self.handle_key(event_loop, event),
            WindowEvent::CursorMoved { position, .. } => self.on_pointer_moved(position),
            WindowEvent::MouseWheel {
                device_id,
                delta,
                phase,
            } if self.cursor_inside && (self.studio_open || self.review.is_open()) => {
                let point = self.pointer();
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, dy) => f64::from(dy),
                    MouseScrollDelta::PixelDelta(delta) => delta.y,
                };
                if self.review.is_open() {
                    self.review.scroll(dy);
                    self.needs_redraw = true;
                } else if let Some(ui) = self
                    .presenter
                    .as_ref()
                    .and_then(|p| p.studio_layout.as_ref())
                {
                    ui.scroll(
                        &self.config.studio,
                        &mut self.scroll,
                        point,
                        isize::from(dy < 0.) - isize::from(dy > 0.),
                    );
                    self.hovered = self.control_under_cursor();
                    if self.hovered == Some(Control::Clock) {
                        let scale = self.window.as_ref().map_or(1., |w| w.scale_factor());
                        self.scroll_clock(device_id, delta, phase, scale);
                    }
                    self.needs_redraw = true;
                }
            }
            WindowEvent::Focused(false) => {
                self.divider.last_press = None;
                self.set_drag(None);
                self.pressed = None;
                if let Some(action) = self.review.focus_lost() {
                    self.review_action(action);
                }
                self.needs_redraw = true;
                self.modifiers = ModifiersState::default();
            }
            WindowEvent::CursorLeft { .. } => {
                self.clock_scroll = None;
                self.review.move_to(None);
                self.cursor_inside = false;
                if self.hovered.take().is_some() {
                    self.needs_redraw = true;
                }
                self.follow_motion();
            }
            WindowEvent::MouseInput {
                state,
                button: button @ (MouseButton::Left | MouseButton::Right),
                ..
            } => match state {
                ElementState::Pressed if button == MouseButton::Right => self.on_right_pressed(),
                ElementState::Pressed => self.on_pointer_pressed(),
                ElementState::Released => self.on_pointer_released(button),
            },
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.tick();

        let now = Instant::now();
        let next_motion_frame = self.is_animating(now).then(|| now + MOTION_FRAME);
        let next = [
            self.clock.next_frame_at(),
            next_motion_frame,
            self.review.feedback_until(),
        ]
        .into_iter()
        .flatten()
        .min();
        event_loop.set_control_flow(next.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paused_app(scheduler: &Scheduler) -> App<'_> {
        static BACKEND: WorkerBackend = WorkerBackend::new();
        let timeline = fframes::ResolvedRenderingTimeline {
            audio_map: None,
            scenes: None,
            duration_in_frames: 100,
        };
        let time = fframes::TimeBase {
            fps: 30,
            sample_rate: 44100,
        };
        App::new(
            AppConfig {
                review_output: OutputFormat::Json,
                studio: Studio::new(time, &timeline, None, 0, 1.),
                title: "test",
                video_size: (1920, 1080),
                window_size: LogicalSize::new(640, 480),
                fit_to_screen: false,
                backend: PlayerBackend::Cpu,
                vsync: false,
                fps: time.fps,
                duration_in_frames: timeline.duration_in_frames,
                background: fframes::Color::BLACK,
                looping: false,
                autoplay: false,
                start_frame: 0,
            },
            scheduler,
            &BACKEND,
            #[cfg(feature = "audio")]
            None,
        )
    }

    fn load_frame(app: &mut App<'_>, expected: usize) {
        assert_eq!(app.scheduler.prepare_next_frame(), expected);
        app.tick();
        assert!(app.current.is_some());
        assert_eq!(app.current_frame(), expected);
    }

    #[test]
    fn divider_drag_keeps_the_grab_offset_and_double_click_resets_only_in_place() {
        let mut divider = TimelineDivider::default();
        let now = Instant::now();
        let start = Point::new(220., 606.);
        let end = Point::new(220., 506.);
        assert!(!divider.press(start, 228., now));
        assert_eq!(divider.drag(Point::new(220., 605.)), None);
        assert_eq!(divider.drag(end), Some(328.));
        assert_eq!(divider.drag(start), Some(228.));
        assert!(!divider.press(start, 228., now));
        assert!(!divider.press(end, 328., now));
        assert!(!divider.press(end, 328., now + Duration::from_secs(1)));
        assert!(divider.press(end, 328., now + Duration::from_millis(1200)));
        assert!(!divider.press(end, 328., now + Duration::from_millis(1300)));
    }

    #[test]
    fn resizing_does_not_seek_or_suspend_lookahead() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.set_drag(Some(Control::ResizeTimeline));
        app.on_pointer_moved(PhysicalPosition::new(80., 290.));
        assert_eq!(app.intent().hovered, Some(Control::ResizeTimeline));
        assert!(!scheduler.is_scrubbing());
        app.on_pointer_released(MouseButton::Left);
        assert_eq!(app.drag, None);
        assert_eq!(app.playhead(), 0);
        assert!(!app.clock.is_playing());
    }

    #[test]
    fn fullscreen_restores_the_timeline_and_plain_restore_is_idempotent() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        assert!(app.intent().studio);
        assert!(!app.intent().dock);
        app.set_studio(false);
        assert!(app.intent().dock);
        app.toggle_fullscreen();
        assert!(app.intent().studio);
        assert!(!app.intent().dock);
        app.set_studio(true);
        assert!(app.intent().studio);
        assert!(!app.intent().dock);
    }

    #[test]
    fn right_drag_then_click_away_leaves_no_note_and_keeps_playback_paused() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.review.picture = fframes_skia_renderer::skia_safe::Rect::from_wh(640., 360.);
        app.toggle_play();
        app.on_pointer_moved(PhysicalPosition::new(90., 110.));
        app.on_right_pressed();
        assert!(!app.clock.is_playing());
        app.on_pointer_moved(PhysicalPosition::new(300., 180.));
        app.on_pointer_released(MouseButton::Right);
        assert!(app.review.editing());
        app.on_pointer_moved(PhysicalPosition::new(500., 140.));
        app.on_pointer_pressed();
        app.on_pointer_released(MouseButton::Left);
        assert!(!app.review.is_open());
        assert!(app.review.frames().next().is_none());
        assert!(!app.clock.is_playing());
    }

    #[test]
    fn resuming_keeps_prefetched_frames_unless_playback_restarts() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.seek_to(10, false);
        app.toggle_play();
        assert!(app.clock.is_playing());
        assert!(scheduler.is_current_seek(10, 2));

        app.seek_to(99, false);
        app.toggle_play();
        assert!(scheduler.is_current_seek(0, 4));
    }

    #[test]
    fn paused_steps_count_from_the_latest_request_while_a_frame_is_pending() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        load_frame(&mut app, 0);
        app.step(-1);
        assert!(scheduler.is_current_seek(0, 1));
        for _ in 0..3 {
            app.step(app.playhead() as i64 + 1);
        }
        app.seek_to_frame(app.playhead() as i64 + app.config.fps as i64);
        app.step(app.playhead() as i64 - 1);
        assert!(!scheduler.is_scrubbing());
        assert!(scheduler.is_current_seek(1, 2));
        assert_eq!(app.current_frame(), 0);
        assert_eq!(app.playhead(), 32);
        load_frame(&mut app, 1);
        assert_eq!(app.playhead(), 32);
        load_frame(&mut app, 32);
        assert_eq!(app.scrub_target, None);
        assert!(!app.clock.is_playing());
    }

    #[test]
    fn clock_scroll_pauses_and_accumulates_steps_while_the_picture_is_pending() {
        let id = DeviceId::dummy();
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        load_frame(&mut app, 0);
        app.toggle_play();
        let lines = |y| MouseScrollDelta::LineDelta(0., y);
        app.scroll_clock(id, lines(-0.75), TouchPhase::Started, 1.);
        assert!(app.clock.is_playing());
        app.scroll_clock(id, lines(-0.25), TouchPhase::Moved, 1.);
        assert!(!app.clock.is_playing());
        assert_eq!(app.playhead(), 1);
        for _ in 0..3 {
            app.scroll_clock(id, lines(-1.), TouchPhase::Moved, 1.);
        }
        app.scroll_clock(id, lines(2.), TouchPhase::Moved, 1.);
        assert_eq!(app.current_frame(), 0);
        assert_eq!(app.playhead(), 2);
        load_frame(&mut app, 1);
        load_frame(&mut app, 2);
        for (direction, expected) in [(-1., 3), (1., 2)] {
            let before = app.playhead();
            app.scroll_clock(id, lines(direction * 0.9), TouchPhase::Moved, 1.);
            assert_eq!(app.playhead(), before);
            app.scroll_clock(id, lines(direction * 0.1), TouchPhase::Moved, 1.);
            assert_eq!(app.playhead(), expected);
        }
        app.scroll_clock(id, lines(f32::MAX), TouchPhase::Moved, 1.);
        assert_eq!(app.playhead(), 0);
        app.scroll_clock(id, lines(-f32::MAX), TouchPhase::Moved, 1.);
        assert_eq!(app.playhead(), 99);
    }

    #[test]
    fn clock_scroll_counts_logical_pixels_and_discards_partial_gestures() {
        let id = DeviceId::dummy();
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        let pixels = |y| MouseScrollDelta::PixelDelta(PhysicalPosition::new(0., y));
        for _ in 0..7 {
            app.scroll_clock(id, pixels(-8.), TouchPhase::Moved, 2.);
        }
        assert_eq!(app.playhead(), 0);
        app.scroll_clock(id, pixels(-8.), TouchPhase::Moved, 2.);
        assert_eq!(app.playhead(), 1);
        let half_line = MouseScrollDelta::LineDelta(0., -0.5);
        app.scroll_clock(id, half_line, TouchPhase::Moved, 1.);
        app.scroll_clock(id, pixels(-16.), TouchPhase::Moved, 1.);
        assert_eq!(app.playhead(), 1);
        app.scroll_clock(id, pixels(24.), TouchPhase::Moved, 1.);
        app.scroll_clock(id, pixels(-32.), TouchPhase::Moved, 1.);
        assert_eq!(app.playhead(), 2);
        for phase in [
            TouchPhase::Started,
            TouchPhase::Ended,
            TouchPhase::Cancelled,
        ] {
            app.scroll_clock(id, pixels(-16.), TouchPhase::Moved, 1.);
            app.scroll_clock(id, pixels(0.), phase, 1.);
            app.scroll_clock(id, pixels(-16.), TouchPhase::Moved, 1.);
            app.hovered = Some(Control::Clock);
            app.on_pointer_moved(PhysicalPosition::new(20., 40.));
            assert_eq!(app.playhead(), 2);
        }
    }

    #[test]
    fn clock_scroll_ignores_horizontal_invalid_modified_and_held_input() {
        let id = DeviceId::dummy();
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        let lines = |x, y| MouseScrollDelta::LineDelta(x, y);
        app.scroll_clock(id, lines(3., -1.), TouchPhase::Moved, 1.);
        app.scroll_clock(id, lines(f32::NAN, -1.), TouchPhase::Moved, 1.);
        app.scroll_clock(id, lines(0., f32::NEG_INFINITY), TouchPhase::Moved, 1.);
        app.modifiers = ModifiersState::CONTROL;
        app.scroll_clock(id, lines(0., -1.), TouchPhase::Moved, 1.);
        app.modifiers = ModifiersState::empty();
        app.pressed = Some(Control::Clock);
        app.scroll_clock(id, lines(0., -1.), TouchPhase::Moved, 1.);
        app.pressed = None;
        app.set_drag(Some(Control::Timeline));
        app.scroll_clock(id, lines(0., -1.), TouchPhase::Moved, 1.);
        assert_eq!(app.playhead(), 0);
    }

    #[test]
    fn dock_seeks_coalesce_only_while_paused_and_finish_after_release() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        load_frame(&mut app, 0);
        app.set_studio(false);
        app.set_drag(Some(Control::Seek));
        for frame in [45, 45, 70, 17] {
            app.seek_to_frame(frame);
        }
        assert!(scheduler.is_scrubbing());
        assert!(scheduler.is_current_seek(45, 2));
        app.on_pointer_released(MouseButton::Left);
        assert!(!scheduler.is_scrubbing());
        assert_eq!(app.playhead(), 17);
        load_frame(&mut app, 45);
        load_frame(&mut app, 17);

        app.toggle_play();
        app.set_drag(Some(Control::Seek));
        app.seek_to_frame(30);
        app.seek_to_frame(60);
        assert!(app.clock.is_playing());
        assert!(scheduler.is_current_seek(60, 5));
        assert_eq!(app.scrub_target, None);
    }

    #[test]
    fn changing_loop_mode_and_resuming_keep_the_pending_destination() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        load_frame(&mut app, 0);
        app.step(40);
        app.step(42);
        app.toggle_looping();
        assert_eq!(app.playhead(), 42);
        app.toggle_play();
        assert!(app.clock.is_playing());
        assert_eq!(app.scrub_target, None);
        assert!(scheduler.is_current_seek(42, 3));

        app.step(98);
        assert!(!app.clock.is_playing());
        app.step(100);
        assert_eq!(app.playhead(), 99);
        app.toggle_play();
        assert!(app.clock.is_playing());
        assert!(scheduler.is_current_seek(99, 5));
        assert_eq!(app.scrub_target, None);
    }

    #[test]
    fn a_review_during_a_seek_pins_the_presented_frame_and_cancels_the_seek() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        load_frame(&mut app, 0);
        app.presented = Some(0);
        app.review.picture = fframes_skia_renderer::skia_safe::Rect::from_wh(640., 360.);
        app.step(1);
        app.step(2);
        load_frame(&mut app, 1);
        assert_eq!(app.playhead(), 2);
        app.review_action(Action::New);
        assert_eq!(app.current_frame(), 1);
        assert_eq!(app.playhead(), 0);
        assert_eq!(app.clock.position(), 0);
        app.review.commit("Look here");
        app.review.send(std::io::sink());
        assert_eq!(app.review.frames().next(), Some((0, 0)));
        load_frame(&mut app, 0);
        assert_eq!(app.scrub_target, None);
    }

    #[test]
    fn resuming_or_stepping_before_a_review_frame_arrives_uses_the_selected_note() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.review.picture = fframes_skia_renderer::skia_safe::Rect::from_wh(640., 360.);
        for frame in [12, 80] {
            app.seek_to(frame, false);
            load_frame(&mut app, frame as usize);
            app.review_action(Action::New);
            app.review.commit("Check timing");
            app.review.send(std::io::sink());
        }
        app.seek_to(0, false);
        load_frame(&mut app, 0);
        app.step(4);
        app.review_action(Action::View(0));
        assert_eq!(app.clock.position(), 12);
        app.review_action(Action::View(1));
        app.review_action(Action::Close);
        app.toggle_play();
        assert_eq!(app.clock.anchor_position, 80.);
        assert!(app.clock.is_playing());

        app.review_action(Action::View(0));
        app.review_action(Action::Close);
        app.step(app.playhead() as i64 + 1);
        assert_eq!(app.playhead(), 13);
        load_frame(&mut app, 12);
        load_frame(&mut app, 13);
    }

    #[test]
    fn turning_off_looping_preserves_the_pictures_used_for_review() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.toggle_looping();
        app.seek_to(110, false);
        load_frame(&mut app, 10);
        app.presented = Some(110);
        app.seek_to(111, false);
        load_frame(&mut app, 11);
        assert_eq!(app.current.as_ref().unwrap().0, 111);
        app.toggle_looping();
        app.review.picture = fframes_skia_renderer::skia_safe::Rect::from_wh(640., 360.);
        app.review_action(Action::New);
        assert_eq!(app.current_frame(), 11);
        assert_eq!(app.playhead(), 10);
        app.review.commit("Second lap");
        app.review.send(std::io::sink());
        assert_eq!(app.review.frames().next(), Some((0, 10)));
    }

    #[test]
    fn failed_scrub_continues_at_the_latest_requested_frame() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        load_frame(&mut app, 0);
        app.seek_to_frame(10);
        app.step(20);
        // A stale completion (even at the same position) and a failed lookahead
        // frame must not advance the pending scrub.
        for (position, epoch) in [(10, 1), (11, 2)] {
            app.frame_ready(FrameReady::Failed { position, epoch });
            assert_eq!(app.clock.position(), 10);
            assert_eq!(app.scrub_target, Some(20));
        }
        app.frame_ready(FrameReady::Failed {
            position: 10,
            epoch: 2,
        });
        assert_eq!(app.clock.position(), 20);
        assert_eq!(app.scrub_target, Some(20));
        app.frame_ready(FrameReady::Failed {
            position: 20,
            epoch: 3,
        });
        assert_eq!(app.scrub_target, None);
        assert!(scheduler.is_current_seek(20, 3));
        assert_eq!(app.playhead(), 0);
        app.step(1);
        load_frame(&mut app, 1);
    }

    #[test]
    fn a_timeline_drag_turns_lookahead_off_until_the_button_is_released() {
        let scheduler = Scheduler::new(100, 3, false, 0, false);
        let mut app = paused_app(&scheduler);
        app.set_drag(Some(Control::Scene(0)));
        assert!(!scheduler.is_scrubbing());
        app.set_drag(Some(Control::Timeline));
        assert!(scheduler.is_scrubbing());
        app.on_pointer_released(MouseButton::Left);
        assert!(!scheduler.is_scrubbing());
        assert_eq!(app.drag, None);
    }
}
