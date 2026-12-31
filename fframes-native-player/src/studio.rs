//! Scene navigation and the clip timeline for the native preview. All layout and pointer
//! coordinates here are logical pixels, regardless of the window's backing scale.

use std::ops::Range;
use std::time::{Duration, Instant};

use fframes::{
    AudioData, AudioTimelineSamples, AudioTimelineUnit, MediaProvider, ResolvedRenderingTimeline,
    TimeBase, TimelineIndex, TimelineScene, media::PreloadedAudioData,
};
use fframes_skia_renderer::skia_safe::{
    Canvas, Color, Contains, FilterMode, Font, IRect, Image, ImageInfo, Paint, PaintStyle, Path,
    PathBuilder, Point, RRect, Rect, RoundOut, SamplingOptions, surfaces,
};

use crate::controls::{
    Control, Controls, ControlsState, draw_tabular, fade, format_time, mix, tabular_width,
};
use crate::review::Review;

pub(crate) struct Studio {
    pub index: TimelineIndex,
    pub video_aspect: f32,
    audio: Vec<Vec<Clip>>,
    thumbnails: Vec<Option<Image>>,
    /// When each thumbnail arrived, so it can fade in instead of popping.
    thumbnail_arrivals: Vec<Option<Instant>>,
    thumbnail_revision: u64,
}

struct Clip {
    name: String,
    frames: Range<usize>,
    waveform: Option<Path>,
}

impl Studio {
    pub fn new<'m>(
        time: TimeBase,
        timeline: &ResolvedRenderingTimeline<'_, AudioTimelineSamples>,
        media: Option<&'m dyn MediaProvider<'m>>,
        thumbnail_count: usize,
        video_aspect: f32,
    ) -> Self {
        let index = TimelineIndex::new(
            time.fps,
            timeline.duration_in_frames,
            timeline.scenes.as_ref(),
        );
        let mut clips = Vec::new();
        if let Some(audio) = &timeline.audio_map {
            for track in audio.tracks() {
                clips.push(Clip {
                    name: track.file.clone(),
                    waveform: match media.and_then(|m| m.resolve_audio(&track.file)) {
                        Some(AudioData::Preloaded(data)) => {
                            let seconds = track.range.end.to_seconds(&time)
                                - track.range.start.to_seconds(&time);
                            Some(waveform(
                                data,
                                f64::from(track.mix.offset),
                                seconds * f64::from(track.mix.rate),
                            ))
                        }
                        _ => None,
                    },
                    frames: track.range.start.to_frames(&time)..track.range.end.to_frames(&time),
                });
            }
        }
        Self {
            index,
            video_aspect,
            audio: pack_clips(clips),
            thumbnails: vec![None; thumbnail_count],
            thumbnail_arrivals: vec![None; thumbnail_count],
            thumbnail_revision: 0,
        }
    }

    pub fn set_thumbnail(&mut self, slot: usize, image: Image, now: Instant) {
        self.thumbnails[slot] = Some(image);
        self.thumbnail_arrivals[slot] = Some(now);
        self.thumbnail_revision += 1;
    }

    /// Whether a thumbnail that arrived less than `fade` ago is still fading in.
    pub fn is_fading_in(&self, now: Instant, fade: Duration) -> bool {
        !fade.is_zero()
            && self
                .thumbnail_arrivals
                .iter()
                .flatten()
                .any(|arrival| now.saturating_duration_since(*arrival) < fade)
    }

    // Retain all scene metadata for frame comments and inspection. A scene
    // lane and scene navigation only make sense with more than one scene.
    fn visible_scenes(&self) -> &[TimelineScene] {
        if self.index.scenes.len() > 1 {
            &self.index.scenes
        } else {
            &[]
        }
    }

    pub fn tracks(&self) -> TimelineTracks {
        TimelineTracks {
            audio: self.audio_rows(),
            scenes: !self.visible_scenes().is_empty(),
        }
    }

    pub fn adjacent_scene(&self, frame: usize, next: bool) -> Option<usize> {
        let starts = self
            .visible_scenes()
            .iter()
            .map(|scene| scene.frames.start)
            .filter(|&start| start < self.index.duration_in_frames);
        if next {
            starts.filter(|&start| start > frame).min()
        } else {
            starts.filter(|&start| start < frame).max()
        }
    }

    pub fn audio_rows(&self) -> usize {
        self.audio.len()
    }
}

/// Rasterize only the small overview image on the frame worker that owns the decoder.
pub(crate) fn thumbnail(
    tree: &fframes::usvgr::Tree,
    bg: fframes::Color,
    renderer: Option<&mut dyn fframes::FrameRenderer>,
) -> Option<Image> {
    let video = tree.size();
    // A larger bottom strip reuses these same frames, even while resizing.
    let scale = if video.width() >= video.height() {
        (320. / video.width()).min(180. / video.height())
    } else {
        108. / video.height()
    };
    let size = (
        (video.width() * scale).ceil() as i32,
        (video.height() * scale).ceil() as i32,
    );
    // Scale images and effects on the window's GPU before reading any layers
    // back. For a thumbnail of plain vectors the GPU wait costs more than
    // drawing directly into the small raster surface.
    if let Some(renderer) = renderer
        && thumbnail_needs_gpu(tree)
        && let Ok(frame) = renderer.render_tree(tree, bg, size.0 as u32, size.1 as u32)
    {
        use fframes_skia_renderer::skia_safe::{AlphaType, ColorType, Data, images};
        let info = ImageInfo::new(size, ColorType::RGBA8888, AlphaType::Unpremul, None);
        return images::raster_from_data(
            &info,
            Data::new_copy(&frame.pixels),
            info.min_row_bytes(),
        );
    }
    let mut surface = surfaces::raster_n32_premul(size)?;
    let canvas = surface.canvas();
    canvas.clear(Color::from_argb(bg.a, bg.r, bg.g, bg.b));
    canvas.scale((scale, scale));
    fframes_skia_renderer::render::render_tree(
        tree,
        canvas,
        &mut fframes_skia_renderer::render::RenderCache::new(),
    );
    Some(surface.image_snapshot())
}

fn thumbnail_needs_gpu(tree: &fframes::usvgr::Tree) -> bool {
    use fframes::usvgr::{Group, Node};

    fn has_image(group: &Group) -> bool {
        group.children().iter().any(|child| match child {
            Node::Image(_) => true,
            Node::Group(group) => has_image(group),
            _ => false,
        })
    }

    // A mask, pattern or filter may itself reference a layer.
    !tree.filters().is_empty()
        || !tree.masks().is_empty()
        || !tree.patterns().is_empty()
        || has_image(tree.root())
}

// A source envelope in unit coordinates, computed once per clip. Include both channels
// and keep silence past EOF when a cue extends beyond the source.
fn waveform(data: &PreloadedAudioData<'_>, offset: f64, seconds: f64) -> Path {
    const BINS: usize = 512;
    let rate = f64::from(data.sample_rate);
    let (left, right) = data.channels();
    let mut path = PathBuilder::new();
    path.move_to((0., 1.));
    let sample = |i: usize| ((offset + seconds * i as f64 / BINS as f64) * rate) as usize;
    for i in 0..BINS {
        let start = sample(i).min(left.len());
        let end = sample(i + 1).min(left.len());
        // Bound startup work even for a multi-hour file.
        let step = end.saturating_sub(start).div_ceil(64).max(1);
        let peak = (start..end)
            .step_by(step)
            .map(|j| left[j].abs().max(right.get(j).copied().unwrap_or(0.).abs()))
            .fold(0., f32::max)
            .min(1.);
        path.line_to(((i as f32 + 0.5) / BINS as f32, 1. - peak));
    }
    path.line_to((1., 1.)).close();
    path.detach()
}

// Put simultaneous sounds on separate rows while letting disjoint clips share a row.
fn pack_clips(mut clips: Vec<Clip>) -> Vec<Vec<Clip>> {
    clips.sort_by_key(|clip| clip.frames.start);
    let mut lanes: Vec<Vec<Clip>> = Vec::new();
    for clip in clips {
        if let Some(lane) = lanes.iter_mut().find(|lane| {
            lane.last()
                .is_some_and(|last| last.frames.end <= clip.frames.start)
        }) {
            lane.push(clip);
        } else {
            lanes.push(vec![clip]);
        }
    }
    lanes
}

const SURFACE: Color = Color::from_rgb(23, 24, 28);
const CANVAS: Color = Color::from_rgb(13, 14, 17);
const TOOLBAR: Color = Color::from_rgb(31, 32, 37);
const LINE: Color = Color::from_rgb(55, 56, 63);
const TEXT: Color = Color::from_rgb(249, 249, 250);
const QUIET: Color = Color::from_rgb(168, 171, 183);
const ORANGE: Color = Color::from_rgb(255, 116, 48);
const SCENE_COLORS: [Color; 6] = [
    Color::from_rgb(148, 174, 255),
    Color::from_rgb(183, 156, 255),
    Color::from_rgb(243, 156, 201),
    Color::from_rgb(240, 198, 120),
    Color::from_rgb(125, 211, 241),
    Color::from_rgb(159, 212, 154),
];
const AUDIO: Color = Color::from_rgb(29, 55, 53);
const WAVE: Color = Color::from_rgb(96, 190, 165);
const TRANSPORT: f32 = 56.;
const RULER: f32 = 32.;
const SCENE_HEIGHT: f32 = 30.;
#[derive(Clone, Copy)]
pub(crate) struct TimelineTracks {
    audio: usize,
    scenes: bool,
}

impl TimelineTracks {
    fn scene_height(self) -> f32 {
        if self.scenes { SCENE_HEIGHT } else { 0. }
    }

    fn panel_chrome(self) -> f32 {
        TRANSPORT + RULER + self.scene_height() + 16.
    }
}

const FILM: f32 = 58.;
const LANE: f32 = 36.;
const MARGIN: f32 = 18.;
const GUTTER: f32 = 56.;
pub(crate) const PORTRAIT_SIDEBAR_WIDTH: f32 = 360.;

#[derive(Default)]
pub(crate) struct StudioScroll {
    pub audio: usize,
}

pub(crate) struct StudioLayout {
    pub stage: Rect,
    timeline: Rect,
    /// The pill of the focus view that brings the studio back.
    restore: Rect,
    transport: Rect,
    /// The time label, measured when drawing the transport.
    clock: Rect,
    pub portrait: bool,
    audio_slots: usize,
    scene_height: f32,
    film_height: f32,
    lane_height: f32,
    timeline_cache: Option<TimelineCache>,
}

struct TimelineCache {
    image: Image,
    bounds: IRect,
    /// Where the canvas was: the panel moves while the views change, and the cache is
    /// made again at each position (a few frames, the studio draws in about a millisecond).
    translation: (f32, f32),
    frames: Range<usize>,
    thumbnail_revision: u64,
    audio_scroll: usize,
    scale: (f32, f32),
}

impl StudioLayout {
    pub fn new(
        width: f32,
        height: f32,
        tracks: TimelineTracks,
        video_aspect: f32,
        preferred_height: Option<f32>,
    ) -> Option<Self> {
        if width < 320. || height < 240. {
            return None;
        }
        let restore = Rect::from_xywh(width - 126., 10., 110., 30.);
        if video_aspect < 1. {
            let panel = (width - height * video_aspect)
                .clamp((width * 0.38).min(320.), (width * 0.60).min(416.));
            let narrow = panel < 320.;
            let bottom = if narrow { height - TRANSPORT } else { height };
            let transport = if narrow {
                Rect::from_xywh(0., bottom, width, TRANSPORT)
            } else {
                Rect::from_xywh(0., 0., panel, TRANSPORT)
            };
            return Some(Self {
                stage: Rect::from_ltrb(panel, 0., width, bottom),
                timeline: Rect::from_ltrb(0., 0., panel, bottom),
                transport,
                clock: Rect::default(),
                restore,
                portrait: true,
                scene_height: tracks.scene_height(),
                audio_slots: tracks.audio.min(if panel >= 260. { 3 } else { 1 }),
                film_height: 0.,
                lane_height: 0.,
                timeline_cache: None,
            });
        }
        let (base, audio_slots) = Self::bottom_panel(height, tracks);
        let chrome = tracks.panel_chrome();
        let rows = audio_slots as f32;
        // Only grow automatically into letterboxing. Leave room for at least four
        // thumbnails in a narrow window and avoid giant waveforms on tall displays.
        let film_limit = ((width - GUTTER - MARGIN) / (4. * video_aspect)).clamp(FILM, 180.);
        let limit = chrome + film_limit * (1. + rows * LANE / FILM);
        let spare = height - width / video_aspect;
        let auto = spare.floor().min(limit).min(height * 0.4).max(base);
        let min = if height >= 340. {
            chrome + 30. + rows * 24.
        } else {
            chrome
        };
        // Reserve at least as much picture as the minimum 320 × 240 window.
        let max = (height * 0.6).min(height - (240. - chrome)).max(min);
        let panel_height = preferred_height.unwrap_or(auto).round().clamp(min, max);
        let content = panel_height - chrome;
        let lane_height = (content * LANE / (FILM + rows * LANE)).round().max(24.);
        let film_height = content - lane_height * rows;
        let timeline_y = height - panel_height;
        Some(Self {
            stage: Rect::from_ltrb(0., 0., width, timeline_y),
            timeline: Rect::from_ltrb(0., timeline_y, width, height),
            restore,
            transport: Rect::from_xywh(0., timeline_y, width, TRANSPORT),
            clock: Rect::default(),
            portrait: false,
            audio_slots,
            scene_height: tracks.scene_height(),
            film_height,
            lane_height,
            timeline_cache: None,
        })
    }

    /// Keep the requested video size when the display can fit it and the whole timeline.
    pub fn window_height(video_height: f32, available: f32, tracks: TimelineTracks) -> f32 {
        let (panel, _) = Self::bottom_panel(available, tracks);
        (video_height + panel).min(available)
    }

    fn bottom_panel(height: f32, tracks: TimelineTracks) -> (f32, usize) {
        let audio_slots = tracks.audio.min(if height >= 600. {
            3
        } else {
            usize::from(height >= 340.)
        });
        let film_height = if height >= 480. {
            FILM
        } else if height >= 340. {
            36.
        } else {
            0.
        };
        let panel = tracks.panel_chrome() + film_height + LANE * audio_slots as f32;
        (panel, audio_slots)
    }

    pub fn panel_height(&self) -> f32 {
        self.timeline.height()
    }

    pub fn on_divider(&self, point: Point) -> bool {
        !self.portrait
            && (point.y - self.timeline.top).abs() <= 6.
            && (0.0..=self.timeline.right).contains(&point.x)
    }

    fn tracks(&self) -> Rect {
        if self.portrait {
            let top = if self.transport.top == 0. {
                self.transport.bottom
            } else {
                0.
            };
            return Rect::from_ltrb(
                6.,
                top + 18.,
                self.timeline.right - 6.,
                self.timeline.bottom - 10.,
            );
        }
        Rect::from_ltrb(
            GUTTER,
            self.timeline.top + TRANSPORT + 2.,
            self.timeline.right - MARGIN,
            self.timeline.bottom - 5.,
        )
    }

    // Time runs down the panel. The same columns define the pixels and the hit targets.
    fn portrait_columns(&self) -> (Rect, Rect, Rect) {
        let track = self.tracks();
        let film_x = (track.width() * 0.14).clamp(30., 46.) + track.left;
        let mut film = Rect::from_xywh(
            film_x,
            track.top,
            (track.width() * 0.16).clamp(22., 52.),
            track.height(),
        );
        let audio_x = track.right - 18. * self.audio_slots as f32;
        let scenes = if self.scene_height == 0. {
            film.right = if self.audio_slots == 0 {
                track.right
            } else {
                audio_x - 6.
            };
            Rect::default()
        } else {
            Rect::from_ltrb(film.right + 6., track.top, audio_x - 3., track.bottom)
        };
        let audio = Rect::from_ltrb(audio_x, track.top, track.right, track.bottom);
        (film, scenes, audio)
    }

    fn draw_portrait_tracks(
        &self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let track = self.tracks();
        let (film, scenes, audio) = self.portrait_columns();
        let lane_width = audio.width() / self.audio_slots.max(1) as f32;
        let duration = state.duration_in_frames;
        let at = |f| self.frame_position(f, duration);
        let canvas = ui.canvas;
        ui.fill(
            Rect::from_xywh(self.timeline.right - 1., 0., 1., self.timeline.bottom),
            LINE,
        );
        for frame in (0..=duration).step_by(tick_step(duration, state.fps, track.height(), 64.)) {
            let y = at(frame);
            let label = if duration < state.fps {
                format!("{frame}f")
            } else {
                format_time(frame, state.fps)
            };
            ui.clipped_text(
                &label,
                Rect::from_ltrb(track.left, y - 8., film.left - 3., y + 10.),
                y + 4.,
                11.,
                QUIET,
                false,
            );
            ui.fill(Rect::from_xywh(film.left - 4., y, 4., 1.), LINE);
        }
        self.draw_thumbnails(ui, model, None);
        for scene in model.visible_scenes() {
            let top = at(scene.frames.start);
            let bottom = at(scene.frames.end);
            if bottom <= top {
                continue;
            }
            let active = scene.frames.contains(&state.frame);
            let color = SCENE_COLORS[scene.index % SCENE_COLORS.len()];
            let band = Rect::from_ltrb(scenes.left, top, scenes.right, (bottom - 1.).max(top));
            ui.fill(band, color.with_a(if active { 34 } else { 15 }));
            ui.fill(
                Rect::from_ltrb(band.left, top, band.left + 3., band.bottom),
                color,
            );
            if band.height() >= 13. {
                let label = Rect::from_ltrb(band.left + 8., top, band.right - 2., band.bottom);
                ui.clipped_text(
                    &scene.name,
                    label,
                    top + 12.,
                    11.,
                    if active { TEXT } else { QUIET },
                    active,
                );
            }
        }
        let first = self.first_audio_lane(model, scroll);
        for (i, lane) in model
            .audio
            .iter()
            .skip(first)
            .take(self.audio_slots)
            .enumerate()
        {
            let x = audio.left + lane_width * i as f32;
            ui.text(
                &format!("A{}", first + i + 1),
                x,
                track.top - 4.,
                10.,
                QUIET,
                false,
            );
            for clip in lane {
                let r = Rect::from_ltrb(
                    x,
                    at(clip.frames.start),
                    x + lane_width - 3.,
                    at(clip.frames.end),
                );
                ui.round(r, AUDIO, 3.);
                if let Some(path) = &clip.waveform {
                    canvas.save();
                    canvas.translate((r.right - 1., r.top));
                    canvas.rotate(90., None);
                    canvas.scale((r.height(), r.width() - 2.));
                    canvas.draw_path(path, &Ink::paint(WAVE));
                    canvas.restore();
                }
                if r.width() >= 55. && r.height() >= 17. {
                    let label = Rect::from_ltrb(r.left + 5., r.top, r.right - 3., r.bottom);
                    ui.clipped_text(&clip.name, label, r.top + 13., 11., TEXT, false);
                }
            }
        }
    }

    fn buttons(&self) -> impl Iterator<Item = (Control, Rect)> {
        let width = self.transport.width();
        let narrow = width < 480.;
        let size = if narrow { 26. } else { 34. };
        let play_size = if narrow { 30. } else { 40. };
        let gap = if narrow { 2. } else { 6. };
        let margin = if narrow { 5. } else { MARGIN };
        let mid = width / 2.;
        let y = self.transport.center_y();
        let button = |x, w| Rect::from_xywh(x, y - w / 2., w, w);
        let play = button(mid - play_size / 2., play_size);
        let stride = size + gap;
        let full = button(width - margin - size, size);
        [
            (Control::Back, button(play.left - stride, size)),
            (Control::PlayPause, play),
            (Control::Forward, button(play.right + gap, size)),
            (Control::Loop, button(full.left - stride, size)),
            (Control::Fullscreen, full),
        ]
        .into_iter()
    }

    /// The translation that moves the whole panel off its edge of the window, so the
    /// studio can slide away as the focus view takes over.
    pub fn closed_offset(&self) -> (f32, f32) {
        if self.portrait {
            (-self.timeline.right, 0.)
        } else {
            (0., self.timeline.bottom - self.timeline.top)
        }
    }

    pub fn time_axis(&self, point: Point) -> f32 {
        if self.portrait { point.y } else { point.x }
    }

    fn time_bounds(&self) -> (f32, f32) {
        let track = self.tracks();
        if self.portrait {
            (track.top, track.height())
        } else {
            (track.left, track.width())
        }
    }

    fn frame_position(&self, frame: usize, duration: usize) -> f32 {
        let (start, length) = self.time_bounds();
        start + length * (frame.min(duration) as f32 / duration.max(1) as f32)
    }

    pub fn review_at(&self, review: &Review, point: Point, duration: usize) -> Option<usize> {
        review.frames().rev().find_map(|(i, frame)| {
            let marker = self.review_marker(frame, duration);
            ((point.x - marker.x).hypot(point.y - marker.y) <= 8.).then_some(i)
        })
    }

    fn review_marker(&self, frame: usize, duration: usize) -> Point {
        let pos = self.frame_position(frame, duration);
        if self.portrait {
            Point::new(self.portrait_columns().0.left + 7., pos)
        } else {
            Point::new(pos, self.tracks().top + 23.)
        }
    }

    fn draw_review_marker(&self, canvas: &Canvas, frame: usize, duration: usize) {
        let center = self.review_marker(frame, duration);
        canvas.draw_circle(center, 7., &Ink::paint(TOOLBAR));
        canvas.draw_circle(center, 5., &Ink::paint(ORANGE));
        canvas.draw_circle(center, 2., &Ink::paint(Color::WHITE));
    }

    pub fn frame_at(&self, position: f32, duration: usize) -> usize {
        let (start, length) = self.time_bounds();
        let fraction = ((position - start) / length).clamp(0., 1.);
        ((fraction * duration as f32).floor() as usize).min(duration.saturating_sub(1))
    }

    fn in_scene_lane(&self, point: Point) -> bool {
        if self.scene_height == 0. {
            return false;
        }
        if self.portrait {
            self.portrait_columns().1.contains(point)
        } else {
            let top = self.tracks().top + RULER;
            (top..top + self.scene_height).contains(&point.y)
        }
    }

    pub fn hit(&self, point: Point, model: &Studio) -> Option<Control> {
        if self.on_divider(point) {
            return Some(Control::ResizeTimeline);
        }
        if self.clock.contains(point) {
            return Some(Control::Clock);
        }
        if let Some((control, _)) = self.buttons().find(|(_, r)| r.contains(point)) {
            return Some(control);
        }
        let tracks = self.tracks();
        if tracks.contains(point) {
            if self.in_scene_lane(point) {
                let frame = self.frame_at(self.time_axis(point), model.index.duration_in_frames);
                if let Some(scene) = model.index.scenes_at(frame).last() {
                    return Some(Control::Scene(scene.frames.start));
                }
            }
            return Some(Control::Timeline);
        }
        (!self.stage.contains(point)).then_some(Control::Bar)
    }

    pub fn scroll(&self, model: &Studio, scroll: &mut StudioScroll, point: Point, steps: isize) {
        if self.tracks().contains(point) {
            scroll.audio = scroll
                .audio
                .saturating_add_signed(steps)
                .min(model.audio_rows().saturating_sub(self.audio_slots));
        }
    }

    pub fn focus_hit(&self, point: Point) -> bool {
        self.restore.contains(point)
    }

    /// The pill that brings the studio back, shown with the focus dock: `reveal` fades it
    /// with the dock, `hover` lights it.
    pub fn draw_restore(&self, canvas: &Canvas, controls: &Controls, hover: f32, reveal: f32) {
        if reveal <= 0. {
            return;
        }
        let ui = Ink::new(canvas, controls);
        ui.round(
            self.restore,
            fade(crate::controls::mix(SURFACE, LINE, hover), reveal),
            7.,
        );
        ui.text(
            "Timeline   T",
            self.restore.left + 13.,
            30.,
            13.,
            fade(TEXT, reveal),
            true,
        );
    }

    pub fn draw(
        &mut self,
        canvas: &Canvas,
        controls: &Controls,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
        review: &Review,
    ) {
        let ui = Ink::new(canvas, controls);
        self.draw_cached_timeline(&ui, state, model, scroll);
        if model.is_fading_in(state.motion.now, state.motion.thumbnail_fade) {
            self.draw_thumbnails(&ui, model, Some(state));
        }
        self.draw_scene_hover(&ui, state, model);
        if self.clock.is_empty() {
            self.clock = self.clock_bounds(&ui, state);
        }
        self.draw_transport(&ui, controls, state, review);
        self.draw_playhead(&ui, state);
        for (_, frame) in review.frames() {
            self.draw_review_marker(canvas, frame, state.duration_in_frames);
        }
        if let Some(pointer) = state.pointer {
            if let Some(i) = self.review_at(review, pointer, state.duration_in_frames) {
                let track = self.tracks();
                let label = fit_label(
                    &review.summary(i),
                    &ui.medium,
                    (track.width() - 20.).min(320.),
                )
                .into_owned();
                ui.hint(
                    &label,
                    pointer.x,
                    (pointer.y - 37.).max(self.timeline.top),
                    track,
                );
            } else {
                self.draw_hint(&ui, state, model, scroll, pointer);
            }
        }
    }

    // Each visible tile samples the middle of its time interval. Use the same
    // mapping for the cached strip and the live fade above it.
    fn thumbnail_slots(
        &self,
        model: &Studio,
    ) -> Option<(Rect, impl Iterator<Item = (usize, Rect)>)> {
        let available = model.thumbnails.len();
        if available == 0 || (!self.portrait && self.film_height <= 0.) {
            return None;
        }
        let vertical = self.portrait;
        let (film, count) = if vertical {
            let film = self.portrait_columns().0;
            let fit = (film.height() * model.video_aspect / film.width()).round() as usize;
            (film, fit.clamp(1, available))
        } else {
            let track = self.tracks();
            let film = Rect::from_xywh(
                track.left,
                track.top + RULER + self.scene_height,
                track.width(),
                self.film_height,
            );
            let fit = (film.width() / (film.height() * model.video_aspect)).round() as usize;
            (film, fit.clamp(1, available))
        };
        let slots = (0..count).map(move |i| {
            let slot = (2 * i + 1) * available / (2 * count);
            let rect = if vertical {
                let h = film.height() / count as f32;
                Rect::from_xywh(film.left, film.top + h * i as f32, film.width(), h)
            } else {
                let w = film.width() / count as f32;
                Rect::from_xywh(film.left + w * i as f32, film.top, w, film.height())
            };
            (slot, rect)
        });
        Some((film, slots))
    }

    fn draw_thumbnails(&self, ui: &Ink<'_>, model: &Studio, fading: Option<&ControlsState>) {
        let Some((film, slots)) = self.thumbnail_slots(model) else {
            return;
        };
        let canvas = ui.canvas;
        let radius = if self.portrait { 4. } else { 5. };
        canvas.save();
        canvas.clip_rrect(RRect::new_rect_xy(film, radius, radius), None, true);
        if fading.is_none() {
            ui.fill(film, CANVAS);
        }
        for (slot, rect) in slots {
            if let Some(state) = fading {
                let Some(arrival) = model.thumbnail_arrivals[slot] else {
                    continue;
                };
                let elapsed = state.motion.now.saturating_duration_since(arrival);
                let duration = state.motion.thumbnail_fade;
                if elapsed < duration {
                    ui.fill(
                        rect,
                        fade(CANVAS, 1. - elapsed.as_secs_f32() / duration.as_secs_f32()),
                    );
                }
            } else if let Some(image) = &model.thumbnails[slot] {
                ui.thumbnail(image, rect);
            }
        }
        canvas.restore();
    }

    /// The scene under the pointer is lit a step above its band, around the film strip.
    fn draw_scene_hover(&self, ui: &Ink<'_>, state: &ControlsState, model: &Studio) {
        let Some((start, lit)) = state.motion.scene else {
            return;
        };
        let Some(scene) = model
            .visible_scenes()
            .iter()
            .find(|scene| scene.frames.start == start)
        else {
            return;
        };
        let duration = state.duration_in_frames;
        let color = fade(
            SCENE_COLORS[scene.index % SCENE_COLORS.len()].with_a(26),
            lit,
        );
        let track = self.tracks();
        if self.portrait {
            let scenes = self.portrait_columns().1;
            let top = self.frame_position(scene.frames.start, duration);
            let bottom = self.frame_position(scene.frames.end, duration);
            ui.fill(
                Rect::from_ltrb(scenes.left, top, scenes.right, (bottom - 1.).max(top)),
                color,
            );
            return;
        }
        let left = self.frame_position(scene.frames.start, duration);
        let right = self.frame_position(scene.frames.end, duration);
        let scene_top = track.top + RULER;
        let strip_top = scene_top + self.scene_height;
        ui.fill(Rect::from_ltrb(left, scene_top, right, strip_top), color);
        ui.fill(
            Rect::from_ltrb(left, strip_top + self.film_height, right, track.bottom),
            color,
        );
    }

    // Reuse the tip's space so exporting a review never shifts playback controls.
    pub fn copy_button(&self, review: &Review) -> Option<Rect> {
        if review.sent_count() == 0 {
            return None;
        }
        let center = self.transport.center_y();
        if self.compact_clock() {
            Some(Rect::from_xywh(6., center + 1., 101., 23.))
        } else {
            let left = self.buttons().find(|(c, _)| *c == Control::Loop)?.1.left;
            Some(Rect::from_xywh(left - 134., center - 15., 120., 30.))
        }
    }

    fn draw_copy_button(ui: &Ink<'_>, state: &ControlsState, rect: Rect, label: &str) {
        let hover = state.motion.hover(Control::CopyAll);
        ui.round(rect, Color::WHITE.with_a((17. + 19. * hover) as u8), 7.);
        let compact = rect.height() < 30.;
        let font = ui
            .medium
            .with_size(if compact { 11. } else { 12. })
            .unwrap();
        let width = font.measure_str(label, None).0;
        let center = rect.center_y();
        let x = rect.center_x() - width * 0.5 - 10.;
        let mut outline = Ink::paint(TEXT);
        outline.set_style(PaintStyle::Stroke).set_stroke_width(1.3);
        let back = Rect::from_xywh(x, center - 6., 8., 9.);
        let front = back.with_offset((3., 3.));
        ui.canvas.draw_round_rect(back, 1.7, 1.7, &outline);
        ui.round(front, TOOLBAR, 1.7);
        ui.canvas.draw_round_rect(front, 1.7, 1.7, &outline);
        ui.canvas.draw_str(
            label,
            (x + 20., center + font.metrics().1.cap_height / 2.),
            &font,
            &Ink::paint(TEXT),
        );
    }

    // Keep the time display in place when pausing adds the comment tip.
    fn compact_clock(&self) -> bool {
        self.transport.width() < 820.
    }

    fn clock_slot(&self) -> (f32, f32, f32) {
        let (left, size) = if self.compact_clock() {
            (10., 14.)
        } else {
            (MARGIN, 17.)
        };
        let room = self.buttons().next().unwrap().1.left - left - 6.;
        (left, size, room)
    }

    // Size the target for the longest time label, clear of the lower row.
    fn clock_bounds(&self, ui: &Ink<'_>, state: &ControlsState) -> Rect {
        let (left, size, room) = self.clock_slot();
        let font = ui.medium.with_size(size).unwrap();
        let total = format_time(state.duration_in_frames, state.fps);
        let right = left + (tabular_width(&font, &format!("{total} / {total}")) + 4.).min(room);
        let center = self.transport.center_y();
        if self.compact_clock() {
            Rect::from_ltrb(6., center - 21., right, center + 1.)
        } else {
            Rect::from_ltrb(left - 4., center - 14., right, center + 14.)
        }
    }

    fn draw_transport(
        &self,
        ui: &Ink<'_>,
        controls: &Controls,
        state: &ControlsState,
        review: &Review,
    ) {
        const TIP: &str = "Right-click to comment";
        let canvas = ui.canvas;
        ui.fill(self.transport, TOOLBAR);
        let hover = state.motion.hover(Control::ResizeTimeline);
        ui.fill(
            Rect::from_xywh(0., self.transport.top, self.transport.width(), 1.),
            mix(LINE, ORANGE, hover * 0.7),
        );
        if !self.portrait && hover > 0. {
            let width = 44. + hover * 24.;
            ui.round(
                Rect::from_xywh(
                    self.transport.center_x() - width / 2.,
                    self.transport.top + 2.,
                    width,
                    3.,
                ),
                fade(ORANGE, hover),
                1.5,
            );
        }
        let center = self.transport.center_y();
        let width = self.transport.width();
        let copy = self.copy_button(review);
        let show_tip = copy.is_none() && !review.is_open() && state.shown_fps.is_none();
        let compact = self.compact_clock();
        let tip_under_clock = show_tip && compact;
        let copy_under_clock = copy.is_some() && compact;
        let (left, size, room) = self.clock_slot();
        let total = format_time(state.duration_in_frames, state.fps);
        let time = format_time(state.frame, state.fps);
        let mut font = ui.medium.with_size(size).unwrap();
        let clock_width = tabular_width(&font, &format!("{total} / {total}"));
        if clock_width > room {
            font = font.with_size(size * room / clock_width).unwrap();
        }
        let baseline = center + font.metrics().1.cap_height / 2. - if compact { 9. } else { 0. };
        let after_time = draw_tabular(
            canvas,
            &time,
            Point::new(left, baseline),
            &font,
            &Ink::paint(TEXT),
        );
        let after_clock = draw_tabular(
            canvas,
            &format!(" / {total}"),
            Point::new(after_time, baseline),
            &font,
            &Ink::paint(QUIET),
        );

        let frame_font = ui.medium.with_size(12.).unwrap();
        let last = state.duration_in_frames.saturating_sub(1);
        let frame_width = tabular_width(&frame_font, &last.to_string());
        let frame_x = if compact { left } else { after_clock + 16. };
        let frame_y = if compact { center + 10. } else { center };
        let show_total = frame_x + 42. + 2. * frame_width < left + room;
        if tip_under_clock {
            let size = 12. * (room / frame_font.measure_str(TIP, None).0).min(1.);
            canvas.draw_str(
                TIP,
                (left, center + 14.),
                &frame_font.with_size(size).unwrap(),
                &Ink::paint(QUIET),
            );
        } else if !copy_under_clock && (compact || frame_x + 18. + frame_width < left + room) {
            let mark = controls.frame_mark.root().intrinsic_size();
            let scale = 14. / mark.height;
            canvas.save();
            canvas.translate((frame_x, frame_y - 7.));
            canvas.scale((scale, scale));
            controls.frame_mark.render(canvas);
            canvas.restore();
            let frame_baseline = frame_y + frame_font.metrics().1.cap_height / 2.;
            let x = draw_tabular(
                canvas,
                &state.frame.to_string(),
                Point::new(frame_x + 16., frame_baseline),
                &frame_font,
                &Ink::paint(TEXT),
            );
            if show_total {
                draw_tabular(
                    canvas,
                    &format!(" / {last}"),
                    Point::new(x, frame_baseline),
                    &frame_font,
                    &Ink::paint(QUIET),
                );
            }
        }

        if let Some(rect) = copy {
            Self::draw_copy_button(ui, state, rect, &review.copy_label());
        } else if width >= 720. && !tip_under_clock {
            let fps = match state.shown_fps {
                Some(rate) if rate > 0. => format!("{rate:.1} / {} fps", state.fps),
                _ => format!("{} fps", state.fps),
            };
            let backend = if state.cpu { "CPU" } else { "GPU" };
            let status = if show_tip {
                TIP.to_owned()
            } else {
                format!("{backend}   {fps}")
            };
            let end = self
                .buttons()
                .find(|(c, _)| *c == Control::Loop)
                .unwrap()
                .1
                .left
                - 22.;
            let start = end - tabular_width(&frame_font, &status);
            if start > self.transport.center_x() + 105. {
                draw_tabular(
                    canvas,
                    &status,
                    Point::new(start, center + 4.),
                    &frame_font,
                    &Ink::paint(QUIET),
                );
                ui.fill(Rect::from_xywh(end + 11., center - 9., 1., 18.), LINE);
            }
        }
        for (control, rect) in self.buttons() {
            controls.draw_button(canvas, control, rect, state, 1., 1.);
        }
        ui.fill(
            Rect::from_xywh(0., self.transport.bottom - 1., self.transport.width(), 1.),
            LINE,
        );
    }

    fn draw_cached_timeline(
        &mut self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let canvas = ui.canvas;
        let matrix = canvas.local_to_device_as_3x3();
        let scale = (matrix.scale_x(), matrix.scale_y());
        let translation = (matrix.translate_x(), matrix.translate_y());
        let valid = self.timeline_cache.as_ref().is_some_and(|cache| {
            cache.frames.contains(&state.frame)
                && cache.translation == translation
                && cache.thumbnail_revision == model.thumbnail_revision
                && cache.audio_scroll == scroll.audio
                && cache.scale == scale
        });
        if !valid {
            // Align the panel to device pixels so its labels stay sharp at fractional DPI.
            let bounds: IRect = matrix.map_rect(self.timeline).0.round_out();
            let info = ImageInfo::new_n32_premul(bounds.size(), None);
            self.timeline_cache = canvas.new_surface(&info, None).map(|mut surface| {
                let target = surface.canvas();
                target.clear(Color::TRANSPARENT);
                target.translate((-bounds.left as f32, -bounds.top as f32));
                target.concat(&matrix);
                self.draw_tracks(
                    &Ink {
                        canvas: target,
                        ..ui.clone()
                    },
                    state,
                    model,
                    scroll,
                );

                // Scene labels change color at either end of an overlapping scene.
                let mut frames = 0..usize::MAX;
                for scene in model.visible_scenes() {
                    for boundary in [scene.frames.start, scene.frames.end] {
                        if boundary <= state.frame {
                            frames.start = frames.start.max(boundary);
                        } else {
                            frames.end = frames.end.min(boundary);
                        }
                    }
                }
                TimelineCache {
                    image: surface.image_snapshot(),
                    bounds,
                    translation,
                    frames,
                    thumbnail_revision: model.thumbnail_revision,
                    audio_scroll: scroll.audio,
                    scale,
                }
            });
        }
        if let Some(cache) = &self.timeline_cache {
            canvas.save();
            canvas.reset_matrix();
            canvas.draw_image(
                &cache.image,
                (cache.bounds.left as f32, cache.bounds.top as f32),
                None,
            );
            canvas.restore();
        } else {
            self.draw_tracks(ui, state, model, scroll);
        }
    }

    fn draw_tracks(
        &self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
    ) {
        let canvas = ui.canvas;
        ui.fill(self.timeline, SURFACE);
        let track = self.tracks();
        if self.portrait {
            return self.draw_portrait_tracks(ui, state, model, scroll);
        }
        let scene_top = track.top + RULER;
        let duration = state.duration_in_frames;
        let fps = state.fps.max(1);
        let step = tick_step(duration, fps, track.width(), 88.);
        for frame in (0..=duration).step_by(step) {
            let x = self.frame_position(frame, duration);
            let time = if duration < fps {
                format!("{frame}f")
            } else {
                format_time(frame, state.fps)
            };
            let label_width = ui.medium.with_size(11.).unwrap().measure_str(&time, None).0;
            let label_x = (x - label_width / 2.).clamp(track.left, track.right - label_width);
            ui.text(&time, label_x, track.top + 13., 11., QUIET, true);
            ui.fill(Rect::from_xywh(x, scene_top - 13., 1., 9.), QUIET);
            let divisions = step.min(10);
            for i in 1..divisions {
                let minor = frame as f32 + step as f32 * i as f32 / divisions as f32;
                if minor >= duration as f32 {
                    break;
                }
                let x = track.left + track.width() * minor / duration as f32;
                let h = if i * 2 == divisions { 7. } else { 4. };
                ui.fill(
                    Rect::from_xywh(x, scene_top - 4. - h, 1., h),
                    Color::from_rgb(83, 85, 95),
                );
            }
        }

        let strip_top = scene_top + self.scene_height;
        if self.scene_height > 0. {
            ui.track_label("Scenes", scene_top + 12., QUIET);
        }
        if self.film_height > 0. {
            ui.track_label("V1", strip_top + self.film_height / 2., QUIET);
        }
        for scene in model.visible_scenes() {
            let left = self.frame_position(scene.frames.start, duration);
            let right = self.frame_position(scene.frames.end, duration);
            if right <= left {
                continue;
            }
            let color = SCENE_COLORS[scene.index % SCENE_COLORS.len()];
            let band = Rect::from_ltrb(
                left,
                scene_top,
                right - (right - left).min(4.) / 2.,
                strip_top - 5.,
            );
            ui.scene_band(
                band,
                &scene.name,
                color,
                scene.frames.contains(&state.frame),
            );
        }
        self.draw_thumbnails(ui, model, None);
        let first_lane = self.first_audio_lane(model, scroll);
        for (row, lane) in model
            .audio
            .iter()
            .skip(first_lane)
            .take(self.audio_slots)
            .enumerate()
        {
            let top = self.audio_top() + self.lane_height * row as f32;
            let label = if model.audio_rows() > self.audio_slots {
                format!("A{}/{}", row + first_lane + 1, model.audio_rows())
            } else {
                format!("A{}", row + first_lane + 1)
            };
            ui.track_label(&label, top + (self.lane_height - 4.) / 2., WAVE);
            for clip in lane {
                let r = Rect::from_ltrb(
                    self.frame_position(clip.frames.start, duration),
                    top,
                    self.frame_position(clip.frames.end, duration),
                    top + self.lane_height - 4.,
                );
                if r.is_empty() {
                    continue;
                }
                ui.round(r, AUDIO, 4.);
                canvas.save();
                canvas.clip_rrect(RRect::new_rect_xy(r, 4., 4.), None, true);
                if let Some(path) = &clip.waveform {
                    // Mirror the unit envelope about the center of the lane.
                    for sign in [-1., 1.] {
                        canvas.save();
                        let h = sign * (r.height() / 2. - 1.);
                        canvas.translate((r.left, r.center_y() - h));
                        canvas.scale((r.width(), h));
                        canvas.draw_path(path, &Ink::paint(WAVE));
                        canvas.restore();
                    }
                    ui.fill(
                        Rect::from_xywh(r.left, r.center_y() - 0.5, r.width(), 1.),
                        WAVE,
                    );
                }
                let name_width = ui
                    .medium
                    .with_size(11.)
                    .unwrap()
                    .measure_str(&clip.name, None)
                    .0;
                if r.width() > name_width + 24. {
                    ui.round(
                        Rect::from_xywh(r.left + 4., r.center_y() - 10., name_width + 12., 20.),
                        CANVAS.with_a(206),
                        4.,
                    );
                    ui.text(&clip.name, r.left + 10., r.center_y() + 4., 11., TEXT, true);
                }
                canvas.restore();
            }
        }
    }

    fn first_audio_lane(&self, model: &Studio, scroll: &StudioScroll) -> usize {
        scroll
            .audio
            .min(model.audio_rows().saturating_sub(self.audio_slots))
    }

    fn audio_top(&self) -> f32 {
        self.tracks().top + RULER + self.scene_height + self.film_height + 6.
    }

    fn audio_at<'a>(
        &self,
        model: &'a Studio,
        scroll: &StudioScroll,
        pointer: Point,
        frame: usize,
    ) -> Option<&'a Clip> {
        if self.portrait || self.audio_slots == 0 {
            return None;
        }
        let y = pointer.y - self.audio_top();
        if y < 0. || y % self.lane_height >= self.lane_height - 4. {
            return None;
        }
        let row = (y / self.lane_height) as usize;
        if row >= self.audio_slots {
            return None;
        }
        let first = self.first_audio_lane(model, scroll);
        model
            .audio
            .get(first + row)?
            .iter()
            .find(|clip| clip.frames.contains(&frame))
    }

    fn draw_hint(
        &self,
        ui: &Ink<'_>,
        state: &ControlsState,
        model: &Studio,
        scroll: &StudioScroll,
        pointer: Point,
    ) {
        let track = self.tracks();
        if track.contains(pointer) {
            let frame = self.frame_at(self.time_axis(pointer), state.duration_in_frames);
            let label = if self.in_scene_lane(pointer)
                && let Some(scene) = model.index.scenes_at(frame).last()
            {
                format!(
                    "{}   {}",
                    scene.name,
                    format_time(scene.frames.start, state.fps)
                )
            } else if let Some(clip) = self.audio_at(model, scroll, pointer, frame) {
                format!("{}   Frame {frame}", clip.name)
            } else {
                format!("{}   Frame {frame}", format_time(frame, state.fps))
            };
            let guide = TEXT.with_a(150);
            if self.portrait {
                ui.fill(
                    Rect::from_xywh(track.left, pointer.y, track.width(), 1.),
                    guide,
                );
                ui.hint(
                    &label,
                    track.center_x(),
                    (pointer.y - 32.).max(track.top),
                    track,
                );
            } else {
                ui.fill(
                    Rect::from_xywh(pointer.x, track.top, 1., track.height()),
                    guide,
                );
                ui.hint(&label, pointer.x, track.top + 1., track);
            }
            return;
        }
        let y = if self.transport.top > 32. {
            self.transport.top - 30.
        } else {
            self.transport.bottom + 2.
        };
        if self.clock.contains(pointer) {
            ui.hint(
                &format!("Frame {}   Scroll up -1 / down +1", state.frame),
                self.clock.center_x(),
                y,
                self.transport,
            );
            return;
        }
        let Some((control, rect)) = self.buttons().find(|(_, r)| r.contains(pointer)) else {
            return;
        };
        let label = match control {
            Control::Back => "Back 1 second   ←",
            Control::Forward => "Forward 1 second   →",
            Control::PlayPause => "Play / Pause   Space",
            Control::Loop => "Loop   R",
            Control::Fullscreen => "Full screen   F",
            _ => return,
        };
        ui.hint(label, rect.center_x(), y, self.transport);
    }

    fn draw_playhead(&self, ui: &Ink<'_>, state: &ControlsState) {
        let track = self.tracks();
        if self.portrait {
            let film = self.portrait_columns().0;
            let y = self.frame_position(state.frame, state.duration_in_frames);
            ui.fill(
                Rect::from_ltrb(film.left - 2., y - 1., track.right, y + 1.),
                ORANGE,
            );
            ui.round(Rect::from_xywh(film.left - 4., y - 4., 7., 8.), ORANGE, 2.);
            return;
        }
        let x = self.frame_position(state.frame, state.duration_in_frames);
        ui.fill(
            Rect::from_ltrb(x - 2., track.top + 9., x + 2., track.bottom),
            Color::BLACK.with_a(95),
        );
        ui.fill(
            Rect::from_ltrb(x - 1., track.top + 7., x + 1., track.bottom),
            ORANGE,
        );
        let mut marker = PathBuilder::new();
        let y = track.top + 2.;
        marker
            .move_to((x - 6., y))
            .line_to((x + 6., y))
            .line_to((x + 6., y + 8.))
            .line_to((x, y + 14.))
            .line_to((x - 6., y + 8.))
            .close();
        ui.canvas.draw_path(&marker.detach(), &Ink::paint(ORANGE));
    }
}

/// Scene names may be user-defined. Never cut a glyph in half at a scene boundary.
fn fit_label<'a>(name: &'a str, font: &Font, width: f32) -> std::borrow::Cow<'a, str> {
    if font.measure_str(name, None).0 <= width {
        return name.into();
    }
    let room = width - font.measure_str("…", None).0;
    let prefix = name
        .char_indices()
        .map(|(i, _)| &name[..i])
        .take_while(|s| font.measure_str(s, None).0 <= room)
        .last()
        .unwrap_or_default();
    if prefix.is_empty() {
        "".into()
    } else {
        format!("{prefix}…").into()
    }
}

fn tick_step(duration: usize, fps: usize, span: f32, spacing: f32) -> usize {
    let fps = fps.max(1);
    let unit = if duration < fps { 1 } else { fps };
    let ticks = (span / spacing).floor().max(1.) as usize;
    let target = duration.div_ceil(unit).div_ceil(ticks).max(1);
    let power = 10_usize.pow(target.ilog10());
    [1_usize, 2, 5, 10]
        .into_iter()
        .map(|m| power.saturating_mul(m))
        .find(|&step| step >= target)
        .unwrap()
        .saturating_mul(unit)
}

#[derive(Clone)]
struct Ink<'a> {
    canvas: &'a Canvas,
    font: Font,
    medium: Font,
}

impl<'a> Ink<'a> {
    fn new(canvas: &'a Canvas, controls: &Controls) -> Self {
        Self {
            canvas,
            font: controls.font(false, 1.),
            medium: controls.font(true, 1.),
        }
    }

    fn paint(color: Color) -> Paint {
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(color);
        paint
    }

    fn hint(&self, label: &str, x: f32, y: f32, bounds: Rect) {
        let font = self.medium.with_size(12.).unwrap();
        let width = (font.measure_str(label, None).0 + 20.).min(bounds.width());
        let left = (x - width / 2.).max(bounds.left).min(bounds.right - width);
        let rect = Rect::from_xywh(left, y, width, 25.);
        self.round(rect, Color::from_rgb(64, 66, 74), 6.);
        self.round(rect.with_inset((1., 1.)), TOOLBAR, 5.);
        self.clipped_text(
            label,
            Rect::from_ltrb(left + 10., y, rect.right - 5., rect.bottom),
            y + 17.,
            12.,
            TEXT,
            true,
        );
    }

    fn track_label(&self, text: &str, y: f32, color: Color) {
        let font = self.medium.with_size(11.).unwrap();
        let width = font.measure_str(text, None).0;
        let x = (GUTTER - width.min(48.)) / 2.;
        self.clipped_text(
            text,
            Rect::from_xywh(x, y - 10., 48., 20.),
            y + 4.,
            11.,
            color,
            true,
        );
    }

    fn scene_band(&self, band: Rect, name: &str, color: Color, active: bool) {
        let accent = if active { ORANGE } else { color };
        self.round(band, TOOLBAR, 5.);
        self.round(band, accent.with_a(if active { 60 } else { 24 }), 5.);
        let w = band.width();
        let bar = Rect::from_xywh(
            band.left + (w - 3.).clamp(0., 6.),
            band.top + 5.,
            w.min(3.),
            band.height() - 10.,
        );
        self.round(bar, accent, 1.5);
        if w > 25. {
            let text = Rect::from_ltrb(band.left + 15., band.top, band.right - 4., band.bottom);
            let short = name
                .strip_suffix("Scene")
                .filter(|s| !s.is_empty())
                .unwrap_or(name);
            let font = self.medium.with_size(12.).unwrap();
            let label = fit_label(short, &font, text.width());
            self.text(
                &label,
                text.left,
                band.center_y() + 4.,
                12.,
                if active { TEXT } else { color },
                true,
            );
        }
    }

    fn thumbnail(&self, image: &Image, rect: Rect) {
        let canvas = self.canvas;
        let scale =
            (rect.width() / image.width() as f32).max(rect.height() / image.height() as f32);
        let mut dst = Rect::from_wh(image.width() as f32 * scale, image.height() as f32 * scale);
        dst.offset((
            rect.center_x() - dst.center_x(),
            rect.center_y() - dst.center_y(),
        ));
        canvas.save();
        canvas.clip_rect(rect, None, false);
        canvas.draw_image_rect_with_sampling_options(
            image,
            None,
            dst,
            SamplingOptions::from(FilterMode::Linear),
            &Paint::default(),
        );
        canvas.restore();
    }

    fn fill(&self, rect: Rect, color: Color) {
        self.canvas.draw_rect(rect, &Self::paint(color));
    }

    fn round(&self, rect: Rect, color: Color, radius: f32) {
        self.canvas
            .draw_round_rect(rect, radius, radius, &Self::paint(color));
    }

    fn text(&self, text: &str, x: f32, y: f32, size: f32, color: Color, medium: bool) {
        let font = if medium { &self.medium } else { &self.font };
        self.canvas.draw_str(
            text,
            (x, y),
            &font.with_size(size).unwrap(),
            &Self::paint(color),
        );
    }

    fn clipped_text(
        &self,
        text: &str,
        rect: Rect,
        baseline: f32,
        size: f32,
        color: Color,
        medium: bool,
    ) {
        self.canvas.save();
        self.canvas.clip_rect(rect, None, false);
        self.text(text, rect.left, baseline, size, color, medium);
        self.canvas.restore();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tracks(audio: usize) -> TimelineTracks {
        TimelineTracks {
            audio,
            scenes: true,
        }
    }

    #[cfg(feature = "metal")]
    #[test]
    fn filmstrip_images_keep_their_pixels_after_the_gpu_worker_exits() {
        use fframes::usvgr;
        use fframes_skia_renderer::{SkiaFrameRenderer, metal::SkiaMetalCtx};

        let Ok(gpu) = SkiaMetalCtx::new(16, 16) else {
            eprintln!("no Metal device, skipped");
            return;
        };
        let mut renderer = SkiaFrameRenderer::new(&gpu);
        let fonts = usvgr::fontdb::Database::new();
        let options = usvgr::Options::default();
        let plain = usvgr::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080">
              <rect width="960" height="1080" fill="red" opacity=".5" />
            </svg>"#,
            &options,
            &fonts,
        )
        .unwrap();
        assert!(!thumbnail_needs_gpu(&plain));
        let red = fframes::rendered_image(8, 9, [255, 0, 0, 255].repeat(8 * 9));
        let tree = fframes::svgr!(<svg width="1920" height="1080">
            <g opacity=".5"><image width="960" height="1080" href={red.href()} /></g>
        </svg>)
        .into_svg_tree(&options, &mut usvgr::Cache::default(), &fonts)
        .unwrap();
        assert!(thumbnail_needs_gpu(&tree));
        let gpu_image = thumbnail(&tree, fframes::Color::TRANSPARENT, Some(&mut renderer)).unwrap();
        assert_eq!(
            gpu_image.alpha_type(),
            fframes_skia_renderer::skia_safe::AlphaType::Unpremul
        );
        drop(renderer);
        drop(gpu);
        let raster = thumbnail(&tree, fframes::Color::TRANSPARENT, None).unwrap();
        assert_eq!(gpu_image.dimensions(), raster.dimensions());
        let pixels = gpu_image.peek_pixels().unwrap();
        let reference = raster.peek_pixels().unwrap();
        for x in [0, 159, 160, 319] {
            assert_eq!(pixels.get_color((x, 90)), reference.get_color((x, 90)));
        }
    }

    fn studio() -> Studio {
        Studio {
            video_aspect: 16. / 9.,
            index: TimelineIndex {
                fps: 30,
                duration_in_frames: 100,
                scenes: [0..60, 50..100, 110..115]
                    .into_iter()
                    .enumerate()
                    .map(|(index, frames)| TimelineScene {
                        index,
                        frames,
                        name: format!("Scene {index}"),
                        full_name: String::new(),
                    })
                    .collect(),
            },
            audio: vec![],
            thumbnails: vec![],
            thumbnail_arrivals: vec![],
            thumbnail_revision: 0,
        }
    }

    #[test]
    fn zero_or_one_scene_gives_the_lane_to_the_picture_and_filmstrip() {
        for count in [0, 1] {
            let mut model = studio();
            model.index.scenes.truncate(count);
            model.thumbnails = vec![None; 16];
            let tracks = model.tracks();
            assert!(!tracks.scenes);
            assert_eq!(model.adjacent_scene(25, false), None);
            assert_eq!(model.index.scenes.len(), count);
            let height = StudioLayout::window_height(720., 1100., tracks);
            assert_eq!(height, 720. + TRANSPORT + RULER + 16. + FILM);
            let layout =
                StudioLayout::new(1280., height, tracks, model.video_aspect, None).unwrap();
            let (film, _) = layout.thumbnail_slots(&model).unwrap();
            assert_eq!(film.top, layout.tracks().top + RULER);
            assert_eq!(layout.stage.height(), 720.);
            assert_eq!(layout.audio_top(), film.bottom + 6.);
            let old_lane = Point::new(film.left + 90., film.top + 10.);
            assert_eq!(layout.hit(old_lane, &model), Some(Control::Timeline));

            model.video_aspect = 9. / 16.;
            for audio in [0, 2] {
                let portrait = StudioLayout::new(
                    800.,
                    720.,
                    TimelineTracks { audio, ..tracks },
                    model.video_aspect,
                    None,
                )
                .unwrap();
                let (film, scenes, sound) = portrait.portrait_columns();
                assert!(scenes.is_empty());
                assert!(film.width() > portrait.tracks().width() * 0.6);
                assert!(film.right <= sound.left);
                assert_eq!(portrait.hit(film.center(), &model), Some(Control::Timeline));
            }
        }
    }

    #[test]
    fn single_scene_paints_the_same_timeline_as_no_scenes() {
        let controls = Controls::new();
        let state = controls_state(None);
        let review = Review::new(Instant::now());
        let size = (800, 480);
        let info = ImageInfo::new_n32_premul(size, None);
        for aspect in [16. / 9., 9. / 16.] {
            let draw = |count| {
                let mut model = studio();
                model.index.scenes.truncate(count);
                model.video_aspect = aspect;
                let mut layout =
                    StudioLayout::new(800., 480., model.tracks(), aspect, None).unwrap();
                let mut surface = surfaces::raster_n32_premul(size).unwrap();
                surface.canvas().clear(Color::BLACK);
                layout.draw(
                    surface.canvas(),
                    &controls,
                    &state,
                    &model,
                    &StudioScroll::default(),
                    &review,
                );
                let mut pixels = vec![0; info.compute_min_byte_size()];
                assert!(surface.read_pixels(&info, &mut pixels, info.min_row_bytes(), (0, 0)));
                pixels
            };
            let empty = draw(0);
            let first_difference = |count| empty.iter().zip(draw(count)).position(|(a, b)| *a != b);
            assert_eq!(first_difference(1), None, "single scene at {aspect}");
            assert!(
                first_difference(2).is_some(),
                "missing scene lane at {aspect}"
            );
        }
    }

    #[test]
    fn navigation_uses_resolved_starts_and_skips_unreachable_scenes() {
        let studio = studio();
        assert_eq!(studio.adjacent_scene(49, true), Some(50));
        assert_eq!(studio.adjacent_scene(50, false), Some(0));
        assert_eq!(studio.adjacent_scene(51, false), Some(50));
        assert_eq!(studio.adjacent_scene(50, true), None);
        assert_eq!(studio.adjacent_scene(0, false), None);
    }

    fn controls_state(hovered: Option<Control>) -> ControlsState {
        let now = Instant::now();
        let timing = crate::motion::Timing::DEFAULT;
        ControlsState {
            frame: 0,
            duration_in_frames: 100,
            fps: 30,
            fullscreen: false,
            pointer: None,
            shown_fps: None,
            cpu: false,
            motion: crate::motion::Motion::new(
                crate::motion::Intent {
                    studio: true,
                    dock: false,
                    playing: true,
                    looping: true,
                    hovered,
                    pressed: None,
                },
                timing,
                now,
            )
            .sample(now + timing.hover),
        }
    }

    #[test]
    fn resize_handle_is_only_visible_on_the_divider() {
        let layout = StudioLayout::new(800., 800., tracks(1), 16. / 9., None).unwrap();
        let controls = Controls::new();
        let review = Review::new(Instant::now());
        let mut surface = surfaces::raster_n32_premul((800, 800)).unwrap();
        let center = (400, layout.transport.top as i32 + 3);
        for (hovered, expected) in [
            (None, TOOLBAR),
            (Some(Control::ResizeTimeline), ORANGE),
            (Some(Control::PlayPause), TOOLBAR),
        ] {
            let ui = Ink::new(surface.canvas(), &controls);
            layout.draw_transport(&ui, &controls, &controls_state(hovered), &review);
            assert_eq!(surface.peek_pixels().unwrap().get_color(center), expected);
        }
    }

    #[test]
    fn cached_timeline_matches_fresh_draws_after_scene_scroll_thumbnail_and_scale_changes() {
        let controls = Controls::new();
        let mut model = studio();
        model.thumbnails = vec![None];
        model.thumbnail_arrivals = vec![None];
        model.audio = (0..4)
            .map(|i| {
                vec![Clip {
                    name: format!("Audio {i}"),
                    frames: i * 10..100,
                    waveform: None,
                }]
            })
            .collect();
        let mut scroll = StudioScroll::default();
        let mut state = controls_state(None);
        let draw = |layout: &mut StudioLayout,
                    state: &ControlsState,
                    model: &Studio,
                    scroll: &StudioScroll,
                    scale: f32,
                    cached: bool| {
            let size = (800. * scale) as i32;
            let info = ImageInfo::new_n32_premul((size, size), None);
            let mut surface = surfaces::raster(&info, None, None).unwrap();
            let canvas = surface.canvas();
            canvas.clear(Color::BLACK);
            canvas.scale((scale, scale));
            if cached {
                layout.draw(
                    canvas,
                    &controls,
                    state,
                    model,
                    scroll,
                    &Review::new(Instant::now()),
                );
            } else {
                let ui = Ink::new(canvas, &controls);
                layout.draw_tracks(&ui, state, model, scroll);
                layout.draw_transport(&ui, &controls, state, &Review::new(Instant::now()));
                layout.draw_playhead(&ui, state);
            }
            let mut pixels = vec![0; (size * size * 4) as usize];
            assert!(surface.read_pixels(&info, &mut pixels, size as usize * 4, (0, 0)));
            pixels
        };
        for aspect in [16. / 9., 9. / 16.] {
            let mut layout = StudioLayout::new(800., 800., tracks(4), aspect, None).unwrap();
            for scale in [1., 1.25, 2.] {
                let mut first_id = None;
                for frame in [0, 1, 49, 50, 59, 60, 99, 0] {
                    state.frame = frame;
                    assert!(
                        draw(&mut layout, &state, &model, &scroll, scale, true)
                            == draw(&mut layout, &state, &model, &scroll, scale, false),
                        "aspect={aspect}, frame={frame}, scale={scale}"
                    );
                    let id = layout.timeline_cache.as_ref().unwrap().image.unique_id();
                    if frame == 0 {
                        first_id = Some(id);
                    } else if frame == 1 {
                        assert_eq!(first_id, Some(id));
                    }
                }
            }
            scroll.audio = 1;
            let mut thumbnail = surfaces::raster_n32_premul((20, 10)).unwrap();
            thumbnail.canvas().clear(Color::RED);
            for updated_thumbnail in [false, true] {
                if updated_thumbnail {
                    // arrived long ago: its fade-in is over, so the cached and the fresh
                    // draw show it the same way
                    let arrival = Instant::now().checked_sub(Duration::from_secs(60)).unwrap();
                    model.set_thumbnail(0, thumbnail.image_snapshot(), arrival);
                }
                assert!(
                    draw(&mut layout, &state, &model, &scroll, 2., true)
                        == draw(&mut layout, &state, &model, &scroll, 2., false),
                    "aspect={aspect}, updated_thumbnail={updated_thumbnail}"
                );
            }
            // The panel slides while the views change: a moved canvas gets a fresh cache
            scroll.audio = 0;
            model.thumbnails[0] = None;
        }
    }

    #[test]
    fn audio_hints_follow_scrolling_and_skip_gaps() {
        let mut model = studio();
        model.audio = (0..4)
            .map(|i| {
                vec![Clip {
                    name: format!("Sound {i}"),
                    frames: 10..35,
                    waveform: None,
                }]
            })
            .collect();
        let layout = StudioLayout::new(800., 720., tracks(4), model.video_aspect, None).unwrap();
        let mut scroll = StudioScroll::default();
        let mut pointer = Point::new(layout.tracks().center_x(), layout.audio_top() + 4.);
        assert_eq!(
            layout.audio_at(&model, &scroll, pointer, 10).unwrap().name,
            "Sound 0"
        );
        layout.scroll(&model, &mut scroll, pointer, 1);
        assert_eq!(
            layout.audio_at(&model, &scroll, pointer, 34).unwrap().name,
            "Sound 1"
        );
        assert!(layout.audio_at(&model, &scroll, pointer, 35).is_none());
        pointer.y -= 5.;
        assert!(layout.audio_at(&model, &scroll, pointer, 10).is_none());
    }

    #[test]
    fn short_scene_labels_fit_without_splitting_unicode() {
        let font = Controls::new().font(true, 1.);
        let name = "Café à Paris";
        let width = font.measure_str("Café…", None).0;
        assert_eq!(fit_label(name, &font, width), "Café…");
        assert_eq!(fit_label(name, &font, 1.), "");
        assert_eq!(fit_label(name, &font, 200.), name);
    }

    #[test]
    fn default_window_reserves_space_for_the_timeline() {
        for rows in 0..=5 {
            let height = StudioLayout::window_height(720., 1100., tracks(rows));
            let layout = StudioLayout::new(1280., height, tracks(rows), 16. / 9., None).unwrap();
            assert_eq!(layout.stage.height(), 720.);
            assert_eq!(layout.timeline.top, layout.stage.bottom);
            assert_eq!(layout.timeline.bottom, height);
            assert_eq!(StudioLayout::window_height(720., 700., tracks(rows)), 700.);
        }
    }

    #[test]
    fn tall_windows_grow_the_tracks_without_shrinking_the_video() {
        let aspect = 16. / 9.;
        let normal = StudioLayout::new(1500., 1000., tracks(1), aspect, None).unwrap();
        let tall = StudioLayout::new(1500., 1628., tracks(1), aspect, None).unwrap();
        assert_eq!(normal.film_height, FILM);
        assert_eq!(normal.lane_height, LANE);
        assert!(tall.film_height > normal.film_height);
        assert!(tall.lane_height > normal.lane_height);
        assert!(tall.stage.height() >= tall.stage.width() / aspect);
        let snug = StudioLayout::new(1280., 1040., tracks(1), aspect, None).unwrap();
        assert_eq!(snug.stage.height(), 720.);
        let manual = StudioLayout::new(1500., 1628., tracks(1), aspect, Some(360.)).unwrap();
        assert_eq!(manual.panel_height(), 360.);
        assert_eq!(manual.stage.bottom, 1268.);
        assert_eq!(
            manual.timeline.bottom - manual.audio_top() - manual.lane_height,
            normal.timeline.bottom - normal.audio_top() - normal.lane_height,
        );
        let model = studio();
        for x in [3., 750., 1498.] {
            assert_eq!(
                manual.hit(Point::new(x, 1272.), &model),
                Some(Control::ResizeTimeline)
            );
            assert_eq!(manual.hit(Point::new(x, 1258.), &model), None);
        }
        let side = StudioLayout::new(800., 720., tracks(2), 9. / 16., Some(540.)).unwrap();
        assert!(!side.on_divider(Point::new(350., 2.)));
        assert_eq!(side.stage.height(), 720.);
    }

    #[test]
    fn divider_limits_keep_the_picture_and_tracks_inside_the_window() {
        for height in [240., 320., 340., 480., 600., 900., 1628.] {
            for rows in [0, 1, 2, 6] {
                for manual in [None, Some(-500.), Some(5000.)] {
                    let layout =
                        StudioLayout::new(1280., height, tracks(rows), 16. / 9., manual).unwrap();
                    assert!(layout.stage.height() >= 106.);
                    assert_eq!(layout.stage.bottom, layout.timeline.top);
                    assert!(layout.timeline.contains(layout.transport));
                    assert!(layout.film_height >= 0.);
                    let bottom =
                        layout.audio_top() + layout.lane_height * layout.audio_slots as f32;
                    assert!(bottom <= layout.tracks().bottom);
                    assert!(
                        layout
                            .buttons()
                            .all(|(_, r)| !layout.on_divider(r.center()))
                    );
                }
            }
        }
    }

    #[test]
    fn taller_tiles_sample_the_full_duration_and_audio_hits_follow_the_waveform() {
        let mut model = studio();
        model.thumbnails = vec![None; 12];
        model.audio = ["First", "Second"]
            .into_iter()
            .map(|name| {
                vec![Clip {
                    name: name.into(),
                    frames: 0..100,
                    waveform: None,
                }]
            })
            .collect();
        let layout =
            StudioLayout::new(1280., 1200., tracks(2), model.video_aspect, Some(520.)).unwrap();
        let (film, slots) = layout.thumbnail_slots(&model).unwrap();
        let tiles: Vec<_> = slots.collect();
        assert_eq!(
            tiles.iter().map(|(i, _)| *i).collect::<Vec<_>>(),
            [1, 4, 7, 10]
        );
        assert_eq!(tiles[0].1.left, film.left);
        assert_eq!(tiles[3].1.right, film.right);
        let scroll = StudioScroll::default();
        let at = |dy| {
            layout.audio_at(
                &model,
                &scroll,
                Point::new(400., layout.audio_top() + dy),
                33,
            )
        };
        assert_eq!(at(layout.lane_height - 6.).unwrap().name, "First");
        assert!(at(layout.lane_height - 2.).is_none());
        assert_eq!(at(layout.lane_height + 3.).unwrap().name, "Second");
    }

    #[test]
    fn clock_target_stays_clear_of_the_divider_tip_and_playback_buttons() {
        let controls = Controls::new();
        let model = studio();
        let mut surface = surfaces::raster_n32_premul((1800, 1440)).unwrap();
        let canvas = surface.canvas();
        canvas.scale((2., 2.));
        for aspect in [16. / 9., 9. / 16.] {
            for width in [320., 580., 819., 900.] {
                let mut layout =
                    StudioLayout::new(width, 720., model.tracks(), aspect, None).unwrap();
                let mut state = controls_state(None);
                let center = layout.transport.center_y();
                let mut playing = None;
                for fps in [Some(30.), None] {
                    state.shown_fps = fps;
                    layout.draw(
                        canvas,
                        &controls,
                        &state,
                        &model,
                        &StudioScroll::default(),
                        &Review::new(Instant::now()),
                    );
                    let hit = |dy| layout.hit(Point::new(40., center + dy), &model);
                    assert_eq!(hit(0.), Some(Control::Clock));
                    assert_eq!(hit(-9.), Some(Control::Clock));
                    if layout.transport.width() < 820. {
                        assert_eq!(hit(10.), Some(Control::Bar));
                        // At 2x, compare the top row before and after pausing.
                        let info = ImageInfo::new_n32_premul((200, 40), None);
                        let mut pixels = vec![0; info.compute_min_byte_size()];
                        let y = (2. * (center - 20.)) as i32;
                        assert!(canvas.read_pixels(
                            &info,
                            &mut pixels,
                            info.min_row_bytes(),
                            (0, y)
                        ));
                        if let Some(before) = &playing {
                            assert!(before == &pixels);
                        }
                        playing = Some(pixels);
                    }
                    if !layout.portrait {
                        assert_eq!(hit(-22.), Some(Control::ResizeTimeline));
                    }
                    assert!(layout.buttons().all(|(_, r)| !layout.clock.intersects(r)));
                }
            }
        }
    }

    #[test]
    fn clock_hint_changes_with_the_frame_even_within_one_second() {
        let model = studio();
        let controls = Controls::new();
        let mut layout =
            StudioLayout::new(320., 480., model.tracks(), model.video_aspect, None).unwrap();
        let mut surface = surfaces::raster_n32_premul((320, 480)).unwrap();
        let mut state = controls_state(None);
        let mut hint = |frame, x| {
            surface.canvas().clear(Color::BLACK);
            state.frame = frame;
            state.pointer = Some(Point::new(x, layout.transport.center_y() - 9.));
            layout.draw(
                surface.canvas(),
                &controls,
                &state,
                &model,
                &StudioScroll::default(),
                &Review::new(Instant::now()),
            );
            let info = ImageInfo::new_n32_premul((320, 25), None);
            let mut pixels = vec![0; info.compute_min_byte_size()];
            let y = layout.transport.top as i32 - 30;
            assert!(surface.read_pixels(&info, &mut pixels, info.min_row_bytes(), (0, y)));
            pixels
        };
        assert!(hint(90, 40.) != hint(91, 40.));
        assert!(hint(90, 40.) != hint(90, 2.));
    }

    #[test]
    fn copy_all_appears_after_submission_and_fits_beside_playback_controls() {
        let model = studio();
        let controls = Controls::new();
        let mut surface = surfaces::raster_n32_premul((1, 1)).unwrap();
        let ink = Ink::new(surface.canvas(), &controls);
        for aspect in [16. / 9., 9. / 16.] {
            for width in [320., 479., 480., 819., 820., 1280.] {
                let layout = StudioLayout::new(width, 700., tracks(2), aspect, None).unwrap();
                let mut review = Review::new(Instant::now());
                review.picture = layout.stage;
                review.begin(
                    "test",
                    (1920, 1080),
                    10,
                    &model.index,
                    layout.stage.center(),
                );
                review.commit("Note");
                assert!(layout.copy_button(&review).is_none());
                review.send(std::io::sink());
                let button = layout.copy_button(&review).unwrap();
                assert!(layout.transport.contains(button));
                assert!(
                    !layout
                        .clock_bounds(&ink, &controls_state(None))
                        .intersects(button)
                );
                assert!(layout.buttons().all(|(_, rect)| !rect.intersects(button)));
                review.view(0);
                assert_eq!(layout.copy_button(&review), Some(button));
            }
        }
    }

    #[test]
    fn timeline_seek_and_hit_regions_agree_across_sizes() {
        let model = studio();
        for width in [320., 440., 479., 480., 560., 720., 1280.] {
            let layout =
                StudioLayout::new(width, 700., tracks(2), model.video_aspect, None).unwrap();
            let track = layout.tracks();
            assert_eq!(layout.hit(track.center(), &model), Some(Control::Timeline));
            assert_eq!(layout.hit(layout.stage.center(), &model), None);
            assert_eq!(layout.stage.top, 0.);
            let buttons: Vec<_> = layout.buttons().collect();
            assert!(buttons.iter().map(|(c, _)| *c).eq([
                Control::Back,
                Control::PlayPause,
                Control::Forward,
                Control::Loop,
                Control::Fullscreen,
            ]));
            assert_eq!(buttons[1].1.center_x(), width / 2.);
            assert!(
                buttons
                    .windows(2)
                    .all(|pair| pair[0].1.right <= pair[1].1.left)
            );
            assert!(layout.focus_hit(layout.restore.center()));
            assert_eq!(layout.hit(layout.restore.center(), &model), None);
            assert_eq!(layout.frame_at(track.left - 1., 100), 0);
            assert_eq!(layout.frame_at(track.right, 100), 99);
            assert_eq!(layout.frame_at(track.center_x(), 100), 50);
            assert_eq!(layout.frame_at(track.right, 1), 0);
            assert_eq!(layout.frame_at(track.right, 0), 0);
            let scene = Point::new(track.center_x() + 1., track.top + RULER + SCENE_HEIGHT / 2.);
            assert_eq!(layout.hit(scene, &model), Some(Control::Scene(50)));
            assert_eq!(layout.stage.left, 0.);
            assert!(track.bottom < 700.);
            for (control, rect) in layout.buttons() {
                assert_eq!(layout.hit(rect.center(), &model), Some(control));
            }
        }
        let compact = StudioLayout::new(320., 240., tracks(2), model.video_aspect, None).unwrap();
        assert_eq!(compact.timeline.bottom, 240.);
        assert_eq!(compact.audio_slots, 0);
        assert!(StudioLayout::new(300., 200., tracks(0), model.video_aspect, None).is_none());
    }

    #[test]
    fn portrait_uses_the_left_timeline_for_scenes_and_vertical_seeking() {
        let model = studio();
        for (width, height) in [(765., 720.), (1280., 720.), (405., 720.), (320., 240.)] {
            let ui = StudioLayout::new(width, height, tracks(2), 9. / 16., None).unwrap();
            let track = ui.tracks();
            let (film, scenes, audio) = ui.portrait_columns();
            assert!(ui.portrait);
            assert_eq!(ui.stage.top, 0.);
            assert_eq!(ui.stage.left, ui.timeline.right);
            assert!(
                track.right < ui.stage.left
                    && film.right < scenes.left
                    && scenes.right < audio.left
            );
            assert_eq!(ui.hit(ui.stage.center(), &model), None);
            assert_eq!(ui.frame_at(ui.time_axis(film.center()), 100), 50);
            assert_eq!(ui.frame_at(track.top - 10., 100), 0);
            assert_eq!(ui.frame_at(track.bottom + 10., 100), 99);
            assert_eq!(ui.hit(film.center(), &model), Some(Control::Timeline));
            assert_eq!(ui.hit(scenes.center(), &model), Some(Control::Scene(50)));
            assert_eq!(
                ui.buttons()
                    .find(|(c, _)| *c == Control::PlayPause)
                    .unwrap()
                    .1
                    .center_x(),
                ui.transport.center_x()
            );
            for (control, button) in ui.buttons() {
                assert_eq!(ui.hit(button.center(), &model), Some(control));
            }
            if width == 765. {
                assert_eq!(ui.stage, Rect::from_ltrb(360., 0., 765., 720.));
            }
        }
        assert!(
            !StudioLayout::new(405., 720., tracks(2), 16. / 9., None)
                .unwrap()
                .portrait
        );
        assert!(
            !StudioLayout::new(405., 720., tracks(2), 1., None)
                .unwrap()
                .portrait
        );
    }

    #[test]
    fn waveform_uses_both_channels_and_the_selected_source_interval() {
        let data = PreloadedAudioData {
            sample_rate: 512,
            samples: vec![0.; 1024].into(),
            right: Some([vec![0.; 512], vec![0.75; 512]].concat().into()),
        };
        assert_eq!(waveform(&data, 0., 1.).bounds().top, 1.);
        assert_eq!(waveform(&data, 1., 1.).bounds().top, 0.25);
        assert_eq!(waveform(&data, 2., 1.).bounds().top, 1.);
    }

    #[test]
    fn overlapping_audio_stacks_and_reuses_the_first_free_lane() {
        let clips = [15..18, 0..32, 3..5, 5..7].map(|frames| Clip {
            name: String::new(),
            waveform: None,
            frames,
        });
        let lanes = pack_clips(Vec::from(clips));
        assert_eq!(lanes.len(), 2);
        assert_eq!(lanes[0][0].frames, 0..32);
        assert_eq!(
            lanes[1]
                .iter()
                .map(|clip| clip.frames.clone())
                .collect::<Vec<_>>(),
            [3..5, 5..7, 15..18]
        );
    }
}
