//! Frame diagnostics: problems that do not fail a render but produce a wrong picture, such as
//! a missing image, an unknown font family or text pushed off the canvas. The collector reports
//! them without rasterizing anything, from three sources:
//!
//! - media lookups through `FFramesContext::get_*` that return `None`,
//! - warnings of the SVG converter (missing fonts, glyphs, font fallbacks),
//! - a walk over the converted tree (text outside the canvas, non-finite transforms, empty frames).
//!
//! `inspect` adds the long frames of the video files the frames play
//! ([`Diagnostic::SourceFrameHold`]), from the sources [`collect_sources`] records.
//!
//! Collection is scoped to the current thread, so it costs nothing unless a caller opted in:
//!
//! ```ignore
//! let (pixels, diagnostics) = fframes::diagnostics::collect(|| previewer.render(frame));
//! ```
use serde::Serialize;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    Subtitles,
    Lottie,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Diagnostic {
    /// A caption cannot be laid out or rendered with the requested settings.
    CaptionError {
        message: String,
        /// The cue that does not fit, when the problem belongs to one cue.
        #[serde(skip_serializing_if = "Option::is_none")]
        cue: Option<CaptionCueIssue>,
    },
    /// `ctx.get_image/get_audio/get_video/get_subtitles` did not find the file.
    MissingMedia { media: MediaKind, name: String },
    /// No font in the database matches the requested family, the text is drawn with a fallback.
    MissingFont { message: String },
    /// None of the loaded fonts has a glyph for a character, it is not drawn.
    MissingGlyph { message: String },
    /// Any other warning of the SVG converter.
    RendererWarning { message: String },
    /// Text is partially outside the canvas, it is cut off in the video.
    TextClipped { text: String, bbox: [f32; 4] },
    /// Text is entirely outside the canvas (fine while it animates in or out).
    TextOffCanvas { text: String, bbox: [f32; 4] },
    /// A node's transform contains NaN or infinity, the node is not drawn.
    InvalidTransform { id: String },
    /// The frame has no visible content besides the background color.
    EmptyFrame,
    /// `render_frame` panicked.
    Panic { message: String },
    /// A video file shows one frame much longer than its other frames (a stalled camera,
    /// a variable frame rate recording) in a part of it the video plays.
    SourceFrameHold {
        file: String,
        /// The timestamp of the long frame in seconds of the file.
        source_seconds: f64,
        /// The time to the next frame of the file.
        hold_seconds: f64,
        /// The time a normal frame of the file stays on screen.
        nominal_seconds: f64,
    },
}

/// The cue of a [`Diagnostic::CaptionError`] and the space it needs.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CaptionCueIssue {
    /// Index of the cue in the track.
    pub index: usize,
    /// Start and end of the cue in track seconds (scene-relative with `CaptionClock::Scene`).
    pub start: f64,
    pub end: f64,
    /// Pixels the cue needs: the height of its lines, or the width of its widest word.
    pub needed: f64,
    /// Pixels the caption area has in that direction.
    pub available: f64,
}

impl Diagnostic {
    /// Identity of a finding across frames: the same text moving around is one finding.
    pub fn group_key(&self) -> String {
        match self {
            Diagnostic::TextClipped { text, .. } => format!("text_clipped:{text}"),
            Diagnostic::TextOffCanvas { text, .. } => format!("text_off_canvas:{text}"),
            Diagnostic::SourceFrameHold {
                file,
                source_seconds,
                ..
            } => format!("source_frame_hold:{file}:{source_seconds:.3}"),
            other => other.to_string(),
        }
    }

    pub fn severity(&self) -> Severity {
        match self {
            Diagnostic::Panic { .. }
            | Diagnostic::CaptionError { .. }
            | Diagnostic::MissingMedia { .. }
            | Diagnostic::MissingGlyph { .. }
            | Diagnostic::InvalidTransform { .. } => Severity::Error,
            Diagnostic::MissingFont { .. }
            | Diagnostic::TextClipped { .. }
            | Diagnostic::EmptyFrame
            | Diagnostic::SourceFrameHold { .. }
            | Diagnostic::RendererWarning { .. } => Severity::Warning,
            Diagnostic::TextOffCanvas { .. } => Severity::Info,
        }
    }
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [x, y, w, h] = match self {
            Diagnostic::TextClipped { bbox, .. } | Diagnostic::TextOffCanvas { bbox, .. } => *bbox,
            _ => [0.; 4],
        };

        match self {
            Diagnostic::MissingMedia { media, name } => {
                write!(f, "{media:?} \"{name}\" is not in the media provider")
            }
            Diagnostic::MissingFont { message }
            | Diagnostic::CaptionError { message, .. }
            | Diagnostic::MissingGlyph { message }
            | Diagnostic::RendererWarning { message } => write!(f, "{message}"),
            Diagnostic::TextClipped { text, .. } => write!(
                f,
                "text \"{text}\" is cut off by the canvas edge (x={x:.0} y={y:.0} w={w:.0} h={h:.0})"
            ),
            Diagnostic::TextOffCanvas { text, .. } => write!(
                f,
                "text \"{text}\" is outside the canvas (x={x:.0} y={y:.0} w={w:.0} h={h:.0})"
            ),
            Diagnostic::InvalidTransform { id } => {
                write!(f, "node \"{id}\" has a NaN or infinite transform")
            }
            Diagnostic::EmptyFrame => write!(f, "frame is empty"),
            Diagnostic::Panic { message } => write!(f, "render_frame panicked: {message}"),
            Diagnostic::SourceFrameHold {
                file,
                source_seconds,
                hold_seconds,
                nominal_seconds,
            } => write!(
                f,
                "\"{file}\" holds one frame for {hold_seconds:.2} s at source \
                 {source_seconds:.2} s (a normal frame is {nominal_seconds:.3} s); the pause \
                 is in the file, not a dropped frame"
            ),
        }
    }
}

thread_local! {
    static COLLECTOR: RefCell<Option<Vec<Diagnostic>>> = const { RefCell::new(None) };
}

thread_local! {
    static SOURCES: RefCell<Option<Vec<SourceUse>>> = const { RefCell::new(None) };
}

/// How a frame asked for a frame of a video file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoApi {
    /// [`Clip`](crate::Clip)
    Clip,
    /// `Frame::get_synced_video_frame`
    Synced,
    /// `Frame::video_frame_at`: a fixed second of the file.
    At,
}

/// The clock a cue was looked up on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CueClock {
    /// Seconds from the start of the scene that drew the frame.
    Scene,
    /// Seconds from the start of the video.
    Global,
    /// A time the video computed itself (`Captions::render_at`).
    Explicit,
}

impl CueClock {
    /// The clock of `frame` that reads `seconds`. Outside a scene, or in a scene that
    /// starts at frame 0, both clocks read the same and the answer is `Global`.
    pub(crate) fn of(frame: &crate::Frame, seconds: f64) -> Self {
        let reads = |index: usize| {
            frame.fps > 0 && (index as f64 / frame.fps as f64 - seconds).abs() < 1e-4
        };
        if reads(frame.global_index) {
            CueClock::Global
        } else if reads(frame.index) {
            CueClock::Scene
        } else {
            CueClock::Explicit
        }
    }
}

/// A timed source a frame read: which second of a video file it shows, which cue of a
/// subtitle track. Recorded by [`collect_sources`] only, for the `where` command.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SourceUse {
    Video {
        file: String,
        /// The second of the file the frame asked for.
        source_seconds: f64,
        /// Seconds of the file per second of the timeline, `0.0` for a fixed second.
        speed: f64,
        api: VideoApi,
        /// The seconds of the file a clip plays. No end: to the end of the file.
        clip_start: Option<f64>,
        clip_end: Option<f64>,
        /// The second of the scene (or of the video) the source starts to play at.
        at: Option<f64>,
        looping: bool,
        reverse: bool,
    },
    Cue {
        /// The subtitle file, when the lookup knows it.
        file: Option<String>,
        text: String,
        /// Start and end of the cue on its clock, when the track has them.
        start: Option<f64>,
        end: Option<f64>,
        /// The time the cue was looked up at.
        lookup_seconds: f64,
        clock: CueClock,
    },
}

/// Runs `f` and returns the sources it read on this thread, in the order of the reads.
/// Nothing is recorded outside of it.
pub fn collect_sources<R>(f: impl FnOnce() -> R) -> (R, Vec<SourceUse>) {
    let previous = SOURCES.with(|s| s.borrow_mut().replace(Vec::new()));
    let result = f();
    let collected = SOURCES.with(|s| std::mem::replace(&mut *s.borrow_mut(), previous));
    (result, collected.unwrap_or_default())
}

/// Records a source for [`collect_sources`]. `describe` runs only while it collects, so a
/// render pays one thread-local check.
pub(crate) fn record_source(describe: impl FnOnce() -> SourceUse) {
    SOURCES.with(|s| {
        if let Some(sources) = s.borrow_mut().as_mut() {
            sources.push(describe());
        }
    });
}

/// Records the cue a legacy subtitle lookup of `frame` returned.
pub(crate) fn record_cue<'a>(
    frame: &crate::Frame,
    cue: &'a impl fframes_media::FFramesSubtitlesCue<'a>,
) {
    record_source(|| {
        let lookup_seconds = f64::from(frame.seconds());
        let range = cue.range_seconds();
        SourceUse::Cue {
            file: None,
            text: cue.text().to_owned(),
            start: range.map(|(start, _)| start),
            end: range.map(|(_, end)| end),
            lookup_seconds,
            clock: CueClock::of(frame, lookup_seconds),
        }
    });
}

/// Media that was requested but missing during any render in this process. Unlike the scoped
/// collector this is always on (it only records on a miss) so full renders can report it.
static MISSING_MEDIA: Mutex<BTreeSet<(MediaKind, String)>> = Mutex::new(BTreeSet::new());

/// Runs `f` and returns everything reported on this thread while it ran. Nested calls report
/// to the innermost collector.
pub fn collect<R>(f: impl FnOnce() -> R) -> (R, Vec<Diagnostic>) {
    install_log_capture();
    let previous = COLLECTOR.with(|c| c.borrow_mut().replace(Vec::new()));
    let result = f();
    let collected = COLLECTOR.with(|c| std::mem::replace(&mut *c.borrow_mut(), previous));

    (result, dedup(collected.unwrap_or_default()))
}

/// Reports a diagnostic to the collector of the current thread, if there is one.
pub fn report(diagnostic: Diagnostic) {
    COLLECTOR.with(|c| {
        if let Some(collected) = c.borrow_mut().as_mut() {
            collected.push(diagnostic);
        }
    });
}

pub(crate) fn report_missing_media(media: MediaKind, name: &str) {
    if let Ok(mut missing) = MISSING_MEDIA.lock()
        && !missing.iter().any(|(k, n)| *k == media && n == name)
    {
        missing.insert((media, name.to_owned()));
    }

    report(Diagnostic::MissingMedia {
        media,
        name: name.to_owned(),
    });
}

/// Drains the media files that were requested but missing since the last call.
pub fn take_missing_media() -> Vec<(MediaKind, String)> {
    MISSING_MEDIA
        .lock()
        .map_or_default(|mut missing| std::mem::take(&mut *missing).into_iter().collect())
}

fn dedup(diagnostics: Vec<Diagnostic>) -> Vec<Diagnostic> {
    let mut unique: Vec<Diagnostic> = Vec::with_capacity(diagnostics.len());
    for diagnostic in diagnostics {
        if !unique.contains(&diagnostic) {
            unique.push(diagnostic);
        }
    }
    unique
}

/// Classifies a warning of the SVG converter.
fn from_renderer_warning(message: String) -> Diagnostic {
    if message.starts_with("No match for") {
        Diagnostic::MissingFont { message }
    } else if message.starts_with("No fonts with a") {
        Diagnostic::MissingGlyph { message }
    } else {
        Diagnostic::RendererWarning { message }
    }
}

struct CaptureLogger;

impl log::Log for CaptureLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            report(from_renderer_warning(record.args().to_string()));
        }
    }

    fn flush(&self) {}
}

static CAPTURE_LOGGER: CaptureLogger = CaptureLogger;

/// Routes `log` warnings (the SVG converter reports missing fonts through it) into the
/// diagnostics collector. Does nothing if the application installed its own logger.
pub fn install_log_capture() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        if log::set_logger(&CAPTURE_LOGGER).is_ok() {
            log::set_max_level(log::LevelFilter::Warn);
        }
    });
}

/// Walks a converted frame and reports layout problems. `width`/`height` is the canvas size.
pub fn inspect_tree(tree: &usvgr::Tree, width: f32, height: f32) -> Vec<Diagnostic> {
    let mut diagnostics = Vec::new();
    let root = tree.root();

    if !root.has_children() {
        diagnostics.push(Diagnostic::EmptyFrame);
    }

    inspect_group(root, width, height, &mut diagnostics);
    diagnostics
}

fn inspect_group(group: &usvgr::Group, width: f32, height: f32, out: &mut Vec<Diagnostic>) {
    if !group.abs_transform().is_finite() {
        out.push(Diagnostic::InvalidTransform {
            id: group.id().to_owned(),
        });
        return;
    }

    for node in group.children() {
        match node {
            usvgr::Node::Group(group) => {
                // Content under a clip path or mask is cut on purpose (scrolling lists,
                // reveals) and invisible groups do not matter.
                if group.clip_path().is_some()
                    || group.mask().is_some()
                    || group.opacity().get() == 0.
                {
                    check_transforms(group, out);
                } else {
                    inspect_group(group, width, height, out);
                }
            }
            usvgr::Node::Text(text) => {
                if !text.abs_transform().is_finite() {
                    out.push(Diagnostic::InvalidTransform {
                        id: text.id().to_owned(),
                    });
                    continue;
                }

                let bbox = text.abs_bounding_box();
                let rect = [bbox.x(), bbox.y(), bbox.width(), bbox.height()];
                let content = text
                    .chunks()
                    .iter()
                    .map(usvgr::TextChunk::text)
                    .collect::<Vec<_>>()
                    .join(" ");
                // A pixel of tolerance for anti-aliasing and rounding at the edges.
                let inside = bbox.left() >= -1.
                    && bbox.top() >= -1.
                    && bbox.right() <= width + 1.
                    && bbox.bottom() <= height + 1.;
                let disjoint = bbox.right() <= 0.
                    || bbox.bottom() <= 0.
                    || bbox.left() >= width
                    || bbox.top() >= height;

                if disjoint {
                    out.push(Diagnostic::TextOffCanvas {
                        text: content,
                        bbox: rect,
                    });
                } else if !inside {
                    out.push(Diagnostic::TextClipped {
                        text: content,
                        bbox: rect,
                    });
                }
            }
            usvgr::Node::Path(_) | usvgr::Node::FastShape(_) => {
                if !node.abs_transform().is_finite() {
                    out.push(Diagnostic::InvalidTransform {
                        id: node.id().to_owned(),
                    });
                }
            }
            usvgr::Node::Image(image) => {
                if !image.abs_transform().is_finite() {
                    out.push(Diagnostic::InvalidTransform {
                        id: image.id().to_owned(),
                    });
                }
            }
        }
    }
}

/// Only the transform check, for subtrees whose layout is intentionally cut.
fn check_transforms(group: &usvgr::Group, out: &mut Vec<Diagnostic>) {
    if !group.abs_transform().is_finite() {
        out.push(Diagnostic::InvalidTransform {
            id: group.id().to_owned(),
        });
        return;
    }
    for node in group.children() {
        if let usvgr::Node::Group(group) = node {
            check_transforms(group, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_only_inside_the_scope() {
        report(Diagnostic::EmptyFrame);
        let ((), collected) = collect(|| {
            report(Diagnostic::EmptyFrame);
            report(Diagnostic::EmptyFrame);
        });
        assert_eq!(collected, vec![Diagnostic::EmptyFrame]);

        let ((), nothing) = collect(|| ());
        assert_eq!(nothing, Vec::<Diagnostic>::new());
    }

    #[test]
    fn classifies_converter_warnings() {
        assert!(matches!(
            from_renderer_warning("No match for '\"Foo\"' font-family.".into()),
            Diagnostic::MissingFont { .. }
        ));
        assert!(matches!(
            from_renderer_warning("No fonts with a x/U+78 character were found.".into()),
            Diagnostic::MissingGlyph { .. }
        ));
    }

    #[test]
    fn finds_clipped_and_off_canvas_text() {
        // A font from the repository instead of the system fonts: usvgr lays the text out with
        // its default family, "Times New Roman", which the CI runner does not have, and text
        // without a font has no box to be clipped.
        let mut fontdb = usvgr::fontdb::Database::new();
        fontdb
            .load_font_file(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../cargo-fframes/templates/DMSans-Medium.ttf"
            ))
            .expect("the scaffolder's font is part of the repository");
        let options = usvgr::Options {
            font_family: "DM Sans".to_owned(),
            ..Default::default()
        };
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
            <text x="150" y="50" font-size="40">clipped</text>
            <text x="500" y="50" font-size="40">gone</text>
            <text x="10" y="50" font-size="10">ok</text>
            <clipPath id="c"><rect width="200" height="100"/></clipPath>
            <g clip-path="url(#c)"><text x="150" y="50" font-size="40">scrolling</text></g>
        </svg>"#;
        let tree = usvgr::Tree::from_str(svg, &options, &fontdb).unwrap();
        let diagnostics = inspect_tree(&tree, 200., 100.);

        assert!(
            diagnostics
                .iter()
                .any(|d| matches!(d, Diagnostic::TextClipped { text, .. } if text == "clipped"))
        );
        assert!(
            diagnostics
                .iter()
                .any(|d| matches!(d, Diagnostic::TextOffCanvas { text, .. } if text == "gone"))
        );
        assert!(
            !diagnostics
                .iter()
                .any(|d| matches!(d, Diagnostic::TextClipped { text, .. } | Diagnostic::TextOffCanvas { text, .. } if text == "ok" || text == "scrolling"))
        );
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod source_tests {
    use super::*;
    use crate::{
        Clip, DynamicMediaProvider, FFramesContext, FFramesMode, Frame, MediaProvider,
        SyncVideoFrameInput, TimeBase, VideoSize,
        media::{CaptionCue, CaptionTrack, CaptionWord, VideoMedia},
    };

    /// The files do not exist: a request is recorded before the decoder opens the file.
    fn media() -> DynamicMediaProvider<'static> {
        let video = |seconds| VideoMedia {
            path: "missing-source.mp4".into(),
            metadata: Some(crate::media::GeneralVideoFileMetadata {
                width: 16,
                height: 16,
                duration: seconds,
                fps: 30.0,
            }),
        };
        DynamicMediaProvider::default()
            .with_video("take.mov", video(60.0))
            .with_video("loop.mp4", video(2.0))
            .with_subtitles(
                "speech.json",
                CaptionTrack::new([CaptionCue::words(
                    1.2,
                    2.1,
                    [
                        CaptionWord::new("ship", 1.2, 1.5),
                        CaptionWord::new("it", 1.5, 2.1),
                    ],
                )])
                .unwrap(),
            )
    }

    fn context<'a>(media: &'a dyn MediaProvider<'a>) -> FFramesContext<'a, 'a> {
        FFramesContext {
            time_base: TimeBase {
                fps: 30,
                sample_rate: 48_000,
            },
            current_video_size: VideoSize {
                width: 320,
                height: 180,
            },
            duration_in_frames: 900,
            mode: FFramesMode::Renderer,
            scenes: None,
            media_source: Some(media),
            font_source: None,
            abort_signal: None,
        }
    }

    fn video_seconds(sources: &[SourceUse]) -> Vec<f64> {
        sources
            .iter()
            .filter_map(|source| match source {
                SourceUse::Video { source_seconds, .. } => Some(*source_seconds),
                SourceUse::Cue { .. } => None,
            })
            .collect()
    }

    fn close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }

    #[test]
    fn a_clip_records_one_use_with_its_source_second() {
        let media = media();
        let ctx = context(&media);
        // frame 45 of the scene is 1.5 s; the scene starts at frame 90 of the video
        let frame = Frame::new(45, 135, 30);

        let fast = Clip::new("take.mov", 19.2..24.7).speed(1.5).at(0.5);
        let ((), sources) = collect_sources(|| drop(fast.frame(&frame, &ctx)));
        assert_eq!(sources.len(), 1, "the keyed request is not recorded twice");
        // 1.0 s after `at`, at 1.5x: 19.2 + 1.5
        close(video_seconds(&sources)[0], 20.7);
        assert_eq!(
            sources[0],
            SourceUse::Video {
                file: "take.mov".to_owned(),
                source_seconds: video_seconds(&sources)[0],
                speed: 1.5,
                api: VideoApi::Clip,
                clip_start: Some(19.2),
                clip_end: Some(24.7),
                at: Some(0.5),
                looping: false,
                reverse: false,
            }
        );

        let reversed = Clip::new("take.mov", 19.2..24.7).reverse();
        let ((), sources) = collect_sources(|| drop(reversed.frame(&frame, &ctx)));
        // the first frame shows one frame before the end, 45 frames later: 24.7 - 46 / 30
        close(video_seconds(&sources)[0], 24.7 - 46.0 / 30.0);
        assert!(matches!(sources[0], SourceUse::Video { reverse: true, .. }));

        let open = Clip::new("take.mov", 3.0..);
        let ((), sources) = collect_sources(|| drop(open.frame(&frame, &ctx)));
        close(video_seconds(&sources)[0], 4.5);
        assert!(matches!(
            sources[0],
            SourceUse::Video {
                clip_start: Some(_),
                clip_end: None,
                ..
            }
        ));

        // before `at` and after the end nothing is requested
        let late = Clip::new("take.mov", 0.0..1.0).at(2.0);
        let ((), sources) = collect_sources(|| drop(late.frame(&frame, &ctx)));
        assert_eq!(sources, []);
    }

    #[test]
    fn synced_and_fixed_frames_record_their_source_second() {
        let media = media();
        let ctx = context(&media);
        let frame = Frame::new(45, 135, 30);

        let input = |speed, looping| SyncVideoFrameInput {
            start_from: 0.5,
            looping,
            speed,
            editor_fallback_image: None,
        };
        let ((), sources) = collect_sources(|| {
            drop(frame.get_synced_video_frame(&ctx, "take.mov", &input(2.0, false)));
            // 1.0 s after the start at 3x is 3.0 s: one second into the second pass of 2 s
            drop(frame.get_synced_video_frame(&ctx, "loop.mp4", &input(3.0, true)));
            drop(frame.video_frame_at(&ctx, "take.mov", 21.0, None));
            // not in the media provider: nothing is shown, nothing is recorded
            drop(frame.video_frame_at(&ctx, "nothing.mov", 1.0, None));
        });
        let seconds = video_seconds(&sources);
        assert_eq!(seconds.len(), 3);
        close(seconds[0], 2.0);
        close(seconds[1], 1.0);
        close(seconds[2], 21.0);
        assert!(matches!(
            sources[0],
            SourceUse::Video {
                api: VideoApi::Synced,
                at: Some(at),
                ..
            } if at == 0.5
        ));
        assert!(matches!(
            sources[2],
            SourceUse::Video {
                api: VideoApi::At,
                at: None,
                ..
            }
        ));
    }

    #[test]
    fn cue_lookups_record_the_cue_and_the_clock() {
        let media = media();
        let ctx = context(&media);
        let subtitles = ctx.get_subtitles("speech.json").unwrap();
        // 1.5 s of the scene, 4.5 s of the video
        let frame = Frame::new(45, 135, 30);

        let (phrase, sources) = collect_sources(|| frame.get_subtitle_phrase(subtitles));
        assert_eq!(phrase, Some("ship it"));
        assert_eq!(
            sources,
            [SourceUse::Cue {
                file: None,
                text: "ship it".to_owned(),
                start: Some(1.2),
                end: Some(2.1),
                lookup_seconds: 1.5,
                clock: CueClock::Scene,
            }]
        );

        let global = frame.clone().into_global();
        let (cue, sources) = collect_sources(|| global.get_subtitle_cue(subtitles).is_some());
        assert!(!cue, "no cue at 4.5 s of the video");
        assert_eq!(sources, []);

        let at_cue = Frame::new(45, 45, 30);
        let (_, sources) = collect_sources(|| at_cue.get_cue_stack(subtitles, 0).len());
        assert!(matches!(
            sources[..],
            [SourceUse::Cue {
                clock: CueClock::Global,
                ..
            }]
        ));
    }

    #[test]
    fn nothing_is_recorded_outside_collect_sources() {
        let media = media();
        let ctx = context(&media);
        let frame = Frame::new(45, 135, 30);
        let clip = Clip::new("take.mov", 19.2..24.7);

        let mut described = false;
        record_source(|| {
            described = true;
            SourceUse::Cue {
                file: None,
                text: String::new(),
                start: None,
                end: None,
                lookup_seconds: 0.0,
                clock: CueClock::Explicit,
            }
        });
        assert!(
            !described,
            "the description is not built without a collector"
        );

        drop(clip.frame(&frame, &ctx));
        let ((), sources) = collect_sources(|| ());
        assert_eq!(sources, []);

        // the diagnostics of `inspect` do not contain sources and do not start a collection
        let ((), sources) = collect_sources(|| {
            let ((), found) = collect(|| drop(clip.frame(&frame, &ctx)));
            assert!(found.is_empty(), "{found:?}");
        });
        assert_eq!(sources.len(), 1);
    }
}
