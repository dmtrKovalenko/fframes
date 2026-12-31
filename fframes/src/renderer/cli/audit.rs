//! The layout and motion checks of `inspect`: what a viewer would see as a mistake, not
//! every contact of two boxes.
//!
//! - Workers ([`scan`]) measure single frames. Two letters or shapes collide when they share
//!   painted pixels, see [`shared_ink`].
//! - [`Audit`] sees the frames in order. It reports a problem that stays in place for
//!   [`HOLD_SECONDS`], so slides, scrolling text and transitions are no findings.
//! - Motion needs the previous two frames and resets at scene boundaries.
use parking_lot::RwLock;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use serde::Serialize;
use svgr::tiny_skia::{FillRule, Mask};
use usvgr::{
    Color, Group, Node, Paint, Rect, Transform, Tree,
    fontdb::Database,
    tiny_skia_path::{Path, PathBuilder, PathVerb},
};

use super::{Finding, FrameReport, Severity};
use crate::diagnostics::Diagnostic;

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Detail {
    TextOverlap {
        text: String,
        other_text: String,
        bbox: [f32; 4],
        other_bbox: [f32; 4],
    },
    ShapeOverlap {
        text: String,
        bbox: [f32; 4],
        shape_bbox: [f32; 4],
    },
    LowContrast {
        text: String,
        bbox: [f32; 4],
        ratio: f32,
        minimum: f32,
    },
    Motion {
        id: String,
        change: &'static str,
        previous_bbox: [f32; 4],
        bbox: [f32; 4],
    },
}

/// How long a problem must stay in place. Shorter ones are part of a movement.
const HOLD_SECONDS: f32 = 0.2;
/// How far it may move in that time, as a part of the canvas diagonal. A spring that
/// settles stays below it, text that scrolls does not.
const HOLD_DISTANCE: f32 = 0.01;
/// The same for text at the canvas edge. Large text that drifts slowly is cut on purpose.
const EDGE_HOLD_DISTANCE: f32 = 0.001;
/// Text and shapes below this opacity are a backdrop.
const READABLE_OPACITY: f32 = 0.75;
/// WCAG asks for 3:1 for large text. Text in a video is large or a side note.
const MIN_CONTRAST: f32 = 3.;
/// The part of the smaller letter's ink that two letters share when they collide.
const COLLISION: f32 = 0.03;
/// The same for letters of one size. Tight or italic lettering and dense lines touch.
const LETTERING_COLLISION: f32 = 0.15;
/// The same for a shape in the color of a letter. An underline or an ornament shares less.
const MERGE: f32 = 0.25;

fn bounds(r: Rect) -> [f32; 4] {
    [r.x(), r.y(), r.width(), r.height()]
}

fn center(r: Rect) -> (f32, f32) {
    (r.x() + r.width() * 0.5, r.y() + r.height() * 0.5)
}

#[derive(Clone, Copy)]
struct Pose {
    rect: Rect,
    opacity: f32,
}

/// A problem in one frame.
struct Hit {
    /// The same problem in different frames.
    key: String,
    /// Hits of one group are one finding.
    group: String,
    message: String,
    detail: Option<Detail>,
    /// What has to stay in place, and how far it may move as a part of the diagonal.
    position: (f32, f32),
    tolerance: f32,
}

#[derive(Default)]
pub(super) struct Snapshot {
    poses: BTreeMap<String, Pose>,
    /// IDs of several nodes, like the scene of a cross-fade that is on screen twice.
    shared_ids: BTreeSet<String>,
    hits: Vec<Hit>,
    diagonal: f32,
}

/// A hit that was in the previous checked frame too.
struct Held {
    position: (f32, f32),
    since_seconds: f32,
    since_frame: usize,
    /// The number of the checked frame it is in place since.
    since_check: usize,
    last_check: usize,
}

#[derive(Default)]
pub(super) struct Audit {
    older: BTreeMap<String, Pose>,
    previous: BTreeMap<String, Pose>,
    last_frame: Option<usize>,
    /// Checked frames so far.
    checks: usize,
    held: HashMap<String, Held>,
    /// The index of the finding of every group, and the last checked frame counted in it.
    found: HashMap<String, (usize, usize)>,
}

impl Audit {
    pub(super) fn check(
        &mut self,
        mut snapshot: Snapshot,
        report: &FrameReport,
        cut: bool,
        findings: &mut Vec<Finding>,
    ) {
        self.checks += 1;
        for reported in &report.diagnostics {
            if let Diagnostic::TextClipped { bbox, .. } = &reported.diagnostic {
                snapshot.hits.push(Hit {
                    key: reported.key.clone(),
                    group: reported.key.clone(),
                    message: reported.message.clone(),
                    detail: None,
                    position: (bbox[0], bbox[1]),
                    tolerance: EDGE_HOLD_DISTANCE,
                });
            }
        }
        self.hold(&snapshot, report, findings);
        self.motion(snapshot, report, cut, findings);
    }

    /// A frame without a snapshot ends every hold.
    pub(super) fn skip(&mut self) {
        self.checks += 1;
    }

    fn hold(&mut self, snapshot: &Snapshot, report: &FrameReport, findings: &mut Vec<Finding>) {
        let check = self.checks;
        let mut seen: HashMap<&str, usize> = HashMap::new();
        for hit in &snapshot.hits {
            let nth = seen.entry(&hit.key).or_default();
            *nth += 1;
            let start = Held {
                position: hit.position,
                since_seconds: report.seconds,
                since_frame: report.frame,
                since_check: check,
                last_check: check,
            };
            let held = self
                .held
                .entry(format!("{}#{nth}", hit.key))
                .and_modify(|held| {
                    let moved =
                        (held.position.0 - hit.position.0).hypot(held.position.1 - hit.position.1);
                    if held.last_check + 1 != check || moved > snapshot.diagonal * hit.tolerance {
                        *held = Held { ..start };
                    }
                    held.last_check = check;
                })
                .or_insert(start);
            // a frame of tolerance for the rounding of the seconds
            if report.seconds - held.since_seconds < HOLD_SECONDS - 0.001 {
                continue;
            }
            let (index, counted) = *self.found.entry(hit.group.clone()).or_insert_with(|| {
                findings.push(Finding {
                    detail: hit.detail.clone(),
                    key: format!("audit:{}", hit.group),
                    severity: Severity::Warning,
                    message: hit.message.clone(),
                    first_frame: held.since_frame,
                    last_frame: report.frame,
                    first_seconds: held.since_seconds,
                    last_seconds: report.seconds,
                    frames: 0,
                    scenes: Vec::new(),
                });
                (findings.len() - 1, 0)
            });
            let finding = &mut findings[index];
            finding.last_frame = report.frame;
            finding.last_seconds = report.seconds;
            finding.frames += check - counted.max(held.since_check - 1);
            self.found.insert(hit.group.clone(), (index, check));
            for scene in &report.scenes {
                if !finding.scenes.contains(scene) {
                    finding.scenes.push(scene.clone());
                }
            }
        }
        self.held.retain(|_, held| held.last_check == check);
    }

    fn motion(
        &mut self,
        mut snapshot: Snapshot,
        report: &FrameReport,
        cut: bool,
        findings: &mut Vec<Finding>,
    ) {
        if cut || self.last_frame.and_then(|f| f.checked_add(1)) != Some(report.frame) {
            self.older.clear();
            self.previous.clear();
        }
        for id in &snapshot.shared_ids {
            snapshot.poses.remove(id);
        }
        for (id, &now) in &snapshot.poses {
            let Some(&prev) = self.previous.get(id) else {
                continue;
            };
            let older = self.older.get(id).copied();
            let Some(change) = motion(older, prev, now, snapshot.diagonal) else {
                continue;
            };
            let group = format!("{change}:{id}");
            if let Some(&(index, _)) = self.found.get(&group) {
                let finding = &mut findings[index];
                finding.last_frame = report.frame;
                finding.last_seconds = report.seconds;
                finding.frames += 1;
                for scene in &report.scenes {
                    if !finding.scenes.contains(scene) {
                        finding.scenes.push(scene.clone());
                    }
                }
                continue;
            }
            let frames = if change == "one-frame jitter" { 2 } else { 1 };
            findings.push(Finding {
                detail: Some(Detail::Motion {
                    id: id.clone(),
                    change,
                    previous_bbox: bounds(prev.rect),
                    bbox: bounds(now.rect),
                }),
                key: format!("audit:{group}"),
                severity: Severity::Warning,
                message: format!(
                    "{change} on #{id} across frames {} to {}",
                    report.frame.saturating_sub(frames),
                    report.frame
                ),
                first_frame: report.frame,
                last_frame: report.frame,
                first_seconds: report.seconds,
                last_seconds: report.seconds,
                frames: 1,
                scenes: report.scenes.clone(),
            });
            self.found.insert(group, (findings.len() - 1, self.checks));
        }
        self.older = std::mem::replace(&mut self.previous, snapshot.poses);
        self.last_frame = Some(report.frame);
    }
}

fn motion(older: Option<Pose>, prev: Pose, now: Pose, diagonal: f32) -> Option<&'static str> {
    if (prev.opacity - now.opacity).abs() >= 0.75 {
        return Some("opacity jump");
    }
    if prev.opacity.min(now.opacity) < 0.1 {
        return None;
    }
    let (x, y) = center(now.rect);
    let (px, py) = center(prev.rect);
    let step = (x - px).hypot(y - py);
    if step > diagonal * 0.15 {
        return Some("position jump");
    }
    let old = older?;
    let (ox, oy) = center(old.rect);
    if old.opacity >= 0.1 && step > 3.0 && (x - ox).hypot(y - oy) <= 1.0 {
        return Some("one-frame jitter");
    }
    None
}

/// The outline of a glyph in font units.
type Outline = Option<Arc<Path>>;

/// Each font ID belongs to this scan's database.
#[derive(Default)]
pub(super) struct GlyphOutlines(RwLock<HashMap<(usvgr::fontdb::ID, u16), Outline>>);

impl GlyphOutlines {
    fn get(&self, fonts: &Database, glyph: &usvgr::layout::PositionedGlyph) -> Outline {
        let key = (glyph.font, glyph.id.0);
        if let Some(outline) = self.0.read().get(&key) {
            return outline.clone();
        }
        let outline = fonts
            .with_face_data(glyph.font, |data, index| {
                let mut pen = Pen(PathBuilder::new());
                ttf_parser::Face::parse(data, index)
                    .ok()?
                    .outline_glyph(glyph.id, &mut pen)?;
                pen.0.finish().map(Arc::new)
            })
            .flatten();
        self.0.write().insert(key, outline.clone());
        outline
    }
}

struct Pen(PathBuilder);

impl ttf_parser::OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

/// A filled outline on the canvas.
#[derive(Clone)]
struct Ink {
    rect: Rect,
    path: Arc<Path>,
    rule: FillRule,
    transform: Transform,
}

impl Ink {
    fn new(path: Arc<Path>, rule: FillRule, transform: Transform) -> Option<Self> {
        let rect = path.bounds().transform(transform)?;
        Some(Self {
            rect,
            path,
            rule,
            transform,
        })
    }

    /// The coverage of `area`, `size` pixels wide and high.
    fn mask(&self, area: Rect, (width, height): (u32, u32)) -> Option<Mask> {
        let mut mask = Mask::new(width, height)?;
        let transform = self
            .transform
            .post_translate(-area.x(), -area.y())
            .post_scale(width as f32 / area.width(), height as f32 / area.height());
        mask.fill_path(&self.path, self.rule, true, transform);
        Some(mask)
    }
}

/// The parts of the ink of `small` and of the ink of `large` inside the box of `small`
/// that both of them paint.
fn shared_ink(small: &Ink, large: &Ink) -> f32 {
    const LONG_SIDE: f32 = 64.;
    let (w, h) = (small.rect.width(), small.rect.height());
    if w <= 0. || h <= 0. {
        return 0.;
    }
    let scale = LONG_SIDE / w.max(h);
    let size = (
        (w * scale).ceil().max(1.) as u32,
        (h * scale).ceil().max(1.) as u32,
    );
    let (Some(a), Some(b)) = (small.mask(small.rect, size), large.mask(small.rect, size)) else {
        return 0.;
    };
    let ink: u32 = a.data().iter().map(|&v| u32::from(v)).sum();
    let shared: u32 = a
        .data()
        .iter()
        .zip(b.data())
        .map(|(&a, &b)| u32::from(a.min(b)))
        .sum();
    if ink == 0 {
        0.
    } else {
        shared as f32 / ink as f32
    }
}

/// The smaller one of two outlines first.
fn by_size<'a>(a: &'a Ink, b: &'a Ink) -> (&'a Ink, &'a Ink) {
    if a.rect.width() * a.rect.height() <= b.rect.width() * b.rect.height() {
        (a, b)
    } else {
        (b, a)
    }
}

struct Word {
    /// The place in the paint order.
    order: usize,
    /// The number of layers painted before it.
    layer: usize,
    /// `None` when it is not one opaque color.
    color: Option<Color>,
    opacity: f32,
    key: String,
    text: String,
    rect: Rect,
    glyphs: Range<usize>,
    /// The font size on the canvas.
    size: f32,
}

struct Layout<'a> {
    outlines: &'a GlyphOutlines,
    fonts: &'a Database,
    canvas: Rect,
    words: Vec<Word>,
    glyphs: Vec<Ink>,
    // An unknown paint obscures earlier colors wherever its box intersects a word.
    layers: Vec<(Rect, Option<Color>)>,
    /// Filled paths in one opaque color, with the index of their layer.
    shapes: Vec<(&'a usvgr::Path, Color, usize)>,
    /// Words with a low contrast and the number of layers painted before them.
    faint: Vec<(usize, Rect, Hit)>,
    ids: BTreeSet<&'a str>,
    snapshot: Snapshot,
}

pub(super) fn scan(
    tree: &Tree,
    fonts: &Database,
    background: crate::Color,
    outlines: &GlyphOutlines,
) -> Snapshot {
    let size = tree.size();
    let canvas = size.to_rect(0., 0.).unwrap();
    let color =
        (background.a == 255).then_some(Color::new_rgb(background.r, background.g, background.b));
    let mut layout = Layout {
        fonts,
        outlines,
        canvas,
        words: Vec::new(),
        glyphs: Vec::new(),
        layers: vec![(canvas, color)],
        shapes: Vec::new(),
        faint: Vec::new(),
        ids: BTreeSet::new(),
        snapshot: Snapshot {
            diagonal: size.width().hypot(size.height()),
            ..Snapshot::default()
        },
    };
    layout.visit(tree.root(), 1.);
    layout.low_contrast();
    layout.collisions();
    layout.merged_shapes();
    layout.snapshot
}

impl<'a> Layout<'a> {
    fn visit(&mut self, group: &'a Group, opacity: f32) {
        for node in group.children() {
            let id = node.id();
            if !id.is_empty() && !self.ids.insert(id) {
                self.snapshot.shared_ids.insert(id.to_owned());
            }
            let rect = node.abs_bounding_box();
            if self.canvas.intersect(&rect).is_none() {
                continue;
            }
            match node {
                Node::Path(p) if p.visibility() != usvgr::Visibility::Visible => continue,
                Node::Text(t)
                    if t.layouted()
                        .iter()
                        .all(|s| s.visibility != usvgr::Visibility::Visible) =>
                {
                    continue;
                }
                Node::Image(i) if i.visibility() != usvgr::Visibility::Visible => continue,
                _ => {}
            }
            let alpha = match node {
                Node::Group(g) => opacity * g.opacity().get(),
                Node::Path(p) => opacity * p.fill().map_or(1., |f| f.opacity().get()),
                _ => opacity,
            };
            // what a viewer sees of the element, with its fill and stroke
            let visible = match node {
                Node::Path(p) => opacity * paint_opacity(p.fill(), p.stroke()),
                Node::Text(t) => {
                    let spans = t.layouted().iter();
                    opacity
                        * spans
                            .map(|s| paint_opacity(s.fill.as_ref(), s.stroke.as_ref()))
                            .fold(0., f32::max)
                }
                _ => alpha,
            };
            if !id.is_empty() {
                self.snapshot.poses.insert(
                    id.to_owned(),
                    Pose {
                        rect,
                        opacity: visible,
                    },
                );
            }
            if visible == 0. && !matches!(node, Node::Group(_)) {
                continue;
            }
            match node {
                Node::Group(g)
                    if g.mask().is_none()
                        && g.clip_path().is_none()
                        && g.filters().is_empty()
                        && g.blend_mode() == usvgr::BlendMode::Normal =>
                {
                    self.visit(g, alpha);
                }
                Node::Text(t) => {
                    self.text(t, alpha);
                    self.layers.push((rect, None));
                }
                Node::Path(path) => {
                    self.layers.push((rect, solid_rect(path, alpha)));
                    if alpha == 1.
                        && let Some(Paint::Color(color)) = path.fill().map(usvgr::Fill::paint)
                    {
                        self.shapes.push((path, *color, self.layers.len() - 1));
                    }
                }
                _ => self.layers.push((rect, None)),
            }
        }
    }

    fn text(&mut self, text: &usvgr::Text, opacity: f32) {
        if opacity < READABLE_OPACITY {
            return;
        }
        let transform = text.abs_transform();
        let mut ordinal = 0;
        for span in text.layouted() {
            if span.visibility != usvgr::Visibility::Visible {
                continue;
            }
            let Some(fill) = &span.fill else { continue };
            let alpha = opacity * fill.opacity().get();
            if alpha < READABLE_OPACITY {
                continue;
            }
            for glyphs in span
                .positioned_glyphs
                .split(|g| !g.text.is_empty() && g.text.trim().is_empty())
                .filter(|w| !w.is_empty())
            {
                let first = self.glyphs.len();
                let mut ink = None;
                let mut content = String::new();
                for glyph in glyphs {
                    content.push_str(&glyph.text);
                    let ts = transform.pre_concat(glyph.outline_transform());
                    let Some(glyph) = self
                        .outlines
                        .get(self.fonts, glyph)
                        .and_then(|path| Ink::new(path, FillRule::Winding, ts))
                    else {
                        continue;
                    };
                    let rect = glyph.rect;
                    ink = Some(ink.and_then(|prev: Rect| prev.join(&rect)).unwrap_or(rect));
                    self.glyphs.push(glyph);
                }
                ordinal += 1;
                let Some(rect) = ink.and_then(|r| self.canvas.intersect(&r)) else {
                    continue;
                };
                let key = if text.id().is_empty() {
                    format!("anon:{content}")
                } else {
                    format!("id:{}:{ordinal}:{content}", text.id())
                };
                let color = match fill.paint() {
                    Paint::Color(color) if alpha == 1. => Some(*color),
                    _ => None,
                };
                if let Some(color) = color
                    && span.stroke.is_none()
                    && let Some(bg) = self.background(rect)
                {
                    let ratio = contrast(color, bg);
                    if ratio < MIN_CONTRAST {
                        let hit = Hit {
                            // a counter with an ID changes its text and stays unreadable
                            key: if text.id().is_empty() {
                                format!("contrast:{key}")
                            } else {
                                format!("contrast:id:{}:{ordinal}", text.id())
                            },
                            // the fix is a color, so words in the same colors are one finding
                            group: format!("contrast:{color:?}:{bg:?}"),
                            message: format!(
                                "low contrast on {content:?} at {:.0},{:.0} ({ratio:.2}:1, target {MIN_CONTRAST}:1)",
                                rect.x(),
                                rect.y()
                            ),
                            detail: Some(Detail::LowContrast {
                                text: content.clone(),
                                bbox: bounds(rect),
                                ratio,
                                minimum: MIN_CONTRAST,
                            }),
                            position: center(rect),
                            tolerance: HOLD_DISTANCE,
                        };
                        self.faint.push((self.layers.len(), rect, hit));
                    }
                }
                self.words.push(Word {
                    order: self.words.len(),
                    layer: self.layers.len(),
                    color,
                    opacity: alpha,
                    key,
                    text: content,
                    rect,
                    glyphs: first..self.glyphs.len(),
                    size: span.font_size.get() * transform.sy.hypot(transform.kx),
                });
            }
        }
    }

    fn background(&self, rect: Rect) -> Option<Color> {
        let (layer, color) = self
            .layers
            .iter()
            .rev()
            .find(|(r, _)| r.intersect(&rect).is_some())?;
        if layer.intersect(&rect)? == rect {
            *color
        } else {
            None
        }
    }

    /// A solid rectangle covers `area` after the first `layer` layers.
    fn hidden_after(&self, layer: usize, area: Rect) -> bool {
        self.layers[layer..]
            .iter()
            .any(|(rect, color)| color.is_some() && rect.intersect(&area) == Some(area))
    }

    fn low_contrast(&mut self) {
        for (layer, rect, hit) in std::mem::take(&mut self.faint) {
            if !self.hidden_after(layer, rect) {
                self.snapshot.hits.push(hit);
            }
        }
    }

    /// Letters of the two words paint the same pixels.
    fn collide(&self, a: &Word, b: &Word) -> bool {
        let limit = if (a.size - b.size).abs() < 0.03 * a.size {
            LETTERING_COLLISION
        } else {
            COLLISION
        };
        self.glyphs[a.glyphs.clone()].iter().any(|a| {
            self.glyphs[b.glyphs.clone()].iter().any(|b| {
                a.rect.intersect(&b.rect).is_some_and(|hit| {
                    // boxes that graze share too little ink to look closer
                    hit.width() > 1.
                        && hit.height() > 1.
                        && hit.width() * hit.height()
                            > COLLISION * a.rect.height().min(b.rect.height()).powi(2) * 0.5
                }) && {
                    let (small, large) = by_size(a, b);
                    shared_ink(small, large) >= limit
                }
            })
        })
    }

    fn collisions(&mut self) {
        self.words
            .sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
        let mut hits = Vec::new();
        for (i, a) in self.words.iter().enumerate() {
            for b in &self.words[i + 1..] {
                if b.rect.left() >= a.rect.right() {
                    break;
                }
                // a word over its own copy is a shadow, an outline or a cross-fade
                if a.text != b.text
                    && let Some(hit) = a.rect.intersect(&b.rect)
                    && !self.hidden_after(a.layer.min(b.layer), hit)
                    && self.collide(a, b)
                {
                    let (low, top) = if a.order < b.order { (a, b) } else { (b, a) };
                    let ((lx, ly), (tx, ty)) = (center(low.rect), center(top.rect));
                    hits.push(Hit {
                        key: format!("overlap:{}:{}", top.key, low.key),
                        // one finding for a title over a list, not one for every line
                        group: format!("overlap:{}", top.key),
                        message: format!(
                            "text overlap at {:.0},{:.0} between {:?} and {:?}",
                            hit.x(),
                            hit.y(),
                            a.text,
                            b.text
                        ),
                        detail: Some(Detail::TextOverlap {
                            text: a.text.clone(),
                            other_text: b.text.clone(),
                            bbox: bounds(a.rect),
                            other_bbox: bounds(b.rect),
                        }),
                        // words that move together stay on each other
                        position: (tx - lx, ty - ly),
                        tolerance: HOLD_DISTANCE,
                    });
                }
            }
        }
        self.snapshot.hits.append(&mut hits);
    }

    /// Shapes that cover a part of a letter in the letter's own color: the two become one
    /// shape, like a period that lands on the last letter.
    fn merged_shapes(&mut self) {
        let mut hits = Vec::new();
        for &(path, color, layer) in &self.shapes {
            let near = |word: &&Word| {
                word.opacity == 1.
                    && word.color.is_some_and(|c| contrast(c, color) < 1.1)
                    && path
                        .abs_bounding_box()
                        .intersect(&word.rect)
                        .is_some_and(|hit| hit != word.rect)
            };
            let mut words = self.words.iter().filter(near).peekable();
            if words.peek().is_none() {
                continue;
            }
            let rule = match path.fill().map(usvgr::Fill::rule) {
                Some(usvgr::FillRule::EvenOdd) => FillRule::EvenOdd,
                _ => FillRule::Winding,
            };
            let outline = Arc::new(path.data().clone());
            let Some(shape) = Ink::new(outline, rule, path.abs_transform()) else {
                continue;
            };
            for word in words {
                let Some(hit) = shape.rect.intersect(&word.rect) else {
                    continue;
                };
                // A panel over the lower one of the two. In the color of the shape it is
                // like the shape itself, until it covers the word.
                let first = word.layer.min(layer + 1);
                let hidden = self
                    .layers
                    .iter()
                    .enumerate()
                    .skip(first)
                    .any(|(i, (rect, c))| {
                        let area = match c {
                            Some(c) if contrast(*c, color) >= 1.1 => hit,
                            Some(_) => word.rect,
                            None => return false,
                        };
                        i != layer && rect.intersect(&area) == Some(area)
                    });
                if hidden {
                    continue;
                }
                let merges = self.glyphs[word.glyphs.clone()].iter().any(|glyph| {
                    let (small, large) = by_size(glyph, &shape);
                    // all of it: the shape is invisible, or the letter is
                    small.rect.intersect(&large.rect).is_some()
                        && (MERGE..0.98).contains(&shared_ink(small, large))
                });
                if merges {
                    let ((x, y), (wx, wy)) = (center(shape.rect), center(word.rect));
                    hits.push(Hit {
                        key: format!("shape:{}", word.key),
                        group: format!("shape:{}", word.key),
                        message: format!(
                            "a shape at {:.0},{:.0} covers part of {:?} in the same color, so they look like one",
                            shape.rect.x(),
                            shape.rect.y(),
                            word.text
                        ),
                        detail: Some(Detail::ShapeOverlap {
                            text: word.text.clone(),
                            bbox: bounds(word.rect),
                            shape_bbox: bounds(shape.rect),
                        }),
                        position: (x - wx, y - wy), tolerance: HOLD_DISTANCE,
                    });
                }
            }
        }
        self.snapshot.hits.append(&mut hits);
    }
}

fn paint_opacity(fill: Option<&usvgr::Fill>, stroke: Option<&usvgr::Stroke>) -> f32 {
    let fill = fill.map_or(0., |f| f.opacity().get());
    fill.max(stroke.map_or(0., |s| s.opacity().get()))
}

fn solid_rect(path: &usvgr::Path, opacity: f32) -> Option<Color> {
    use PathVerb::{Close, Line, Move};
    let ts = path.abs_transform();
    let data = path.data();
    if opacity != 1.
        || ts.kx != 0.
        || ts.ky != 0.
        || path.stroke().is_some()
        || data.verbs() != [Move, Line, Line, Line, Close]
    {
        return None;
    }
    let [a, b, c, d] = data.points() else {
        return None;
    };
    if !(a.y == b.y && b.x == c.x && c.y == d.y && d.x == a.x) {
        return None;
    }
    match path.fill()?.paint() {
        Paint::Color(c) => Some(*c),
        _ => None,
    }
}

fn contrast(a: Color, b: Color) -> f32 {
    fn linear(v: u8) -> f32 {
        let c = f32::from(v) / 255.;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    let luminance =
        |c: Color| 0.2126 * linear(c.red) + 0.7152 * linear(c.green) + 0.0722 * linear(c.blue);
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: usize = 30;

    fn snapshot(body: &str) -> Snapshot {
        let mut db = Database::new();
        db.load_font_file(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../cargo-fframes/templates/DMSans-Medium.ttf"
        ))
        .unwrap();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="100" font-family="DM Sans" font-size="32">{body}</svg>"#
        );
        let tree = Tree::from_str(&svg, &usvgr::Options::default(), &db).unwrap();
        scan(&tree, &db, crate::Color::WHITE, &GlyphOutlines::default())
    }

    /// The findings of a clip with one frame for every string.
    fn clip(frames: impl IntoIterator<Item = String>) -> Vec<Finding> {
        let mut audit = Audit::default();
        let mut findings = Vec::new();
        for (frame, svg) in frames.into_iter().enumerate() {
            let report = FrameReport {
                frame,
                seconds: frame as f32 / FPS as f32,
                scenes: Vec::new(),
                diagnostics: Vec::new(),
            };
            audit.check(snapshot(&svg), &report, false, &mut findings);
        }
        findings
    }

    fn still(svg: &str) -> Vec<Finding> {
        clip(vec![svg.to_owned(); 10])
    }

    #[test]
    fn a_word_that_stays_on_another_one_is_one_finding() {
        let svg = r#"<text x="10" y="45">one two</text><text x="82" y="45">three</text>"#;
        let findings = still(svg);
        assert_eq!(findings.len(), 1);
        assert_eq!((findings[0].first_frame, findings[0].frames), (0, 10));
        let json = serde_json::to_value(&findings[0]).unwrap();
        assert_eq!(json["kind"], "text_overlap");
        assert_eq!(
            (&json["text"], &json["other_text"]),
            (&"two".into(), &"three".into())
        );

        let gap = [svg, svg, svg, "", svg, svg, svg].map(str::to_owned);
        assert!(clip(gap).is_empty(), "too short on both sides of the gap");
    }

    #[test]
    fn intended_overlaps_are_no_findings() {
        for (what, svg) in [
            (
                "dense lines",
                r#"<text x="10" y="40">gp</text><text x="10" y="69">HH</text>"#,
            ),
            (
                "a shadow",
                r#"<text x="10" y="40">Title</text><text x="12" y="42">Title</text>"#,
            ),
            (
                "a backdrop",
                r#"<text x="10" y="40" opacity="0.3">code</text><text x="10" y="40">Title</text>"#,
            ),
            (
                "tight lettering",
                r#"<text x="10" y="40">f</text><text x="19" y="40">frames</text>"#,
            ),
            (
                "a panel between",
                r#"<text x="10" y="48">Behind</text><rect width="400" height="100" fill="white"/><text x="10" y="48">Title</text>"#,
            ),
            (
                "a panel over both words",
                r#"<text x="10" y="45">one two</text><text x="82" y="45">three</text><rect width="400" height="100" fill="white"/>"#,
            ),
            (
                "a panel over faint text",
                r#"<text x="10" y="48" fill="white">Title</text><rect width="400" height="100" fill="white"/>"#,
            ),
            (
                "a panel over a dot",
                r#"<rect x="54" y="72" width="16" height="16"/><rect width="400" height="100" fill="white"/><text x="10" y="90" font-size="100">U</text>"#,
            ),
            (
                "a panel in the color of the text",
                r#"<text x="10" y="90" font-size="100">U</text><rect x="54" y="72" width="16" height="16"/><rect width="400" height="100"/>"#,
            ),
            (
                "contours that cancel",
                r#"<text x="10" y="90" font-size="100">U</text><path fill-rule="evenodd" d="M54 72h16v16H54z M54 72h16v16H54z"/>"#,
            ),
            (
                "an underline",
                r#"<text x="10" y="48">gypsy</text><rect x="10" y="50" width="90" height="2"/>"#,
            ),
            (
                "another color",
                r#"<text x="10" y="48">GPU</text><rect x="50" y="38" width="16" height="16" fill="red"/>"#,
            ),
            (
                "a box in the open part of a letter",
                r#"<text x="10" y="90" font-size="100">U</text><rect x="38" y="25" width="14" height="14"/>"#,
            ),
        ] {
            let findings = still(svg);
            assert!(findings.is_empty(), "{what}: {}", findings[0].message);
        }
        let scroll = (0..30).map(|i| {
            format!(
                r#"<text x="{}" y="45">scroll</text><text x="60" y="45">Title</text>"#,
                i * 4
            )
        });
        assert!(clip(scroll).is_empty(), "scrolling text");
    }

    #[test]
    fn a_shape_that_merges_with_a_letter_is_a_finding() {
        for dot in [
            r#"<rect x="54" y="72" width="16" height="16"/>"#,
            r##"<circle cx="62" cy="80" r="9" fill="#050505"/>"##,
        ] {
            let findings = still(&format!(
                r#"<text x="10" y="90" font-size="100">U</text>{dot}"#
            ));
            assert_eq!(findings.len(), 1, "{dot}");
        }
    }

    #[test]
    fn contrast_requires_a_known_backdrop() {
        let text = r#"<text x="10" y="48" fill="white">Title</text>"#;
        for (backdrop, count) in [
            ("", 1),
            (r#"<rect width="400" height="100"/>"#, 0),
            (r#"<circle cx="20" cy="40" r="30"/>"#, 0),
            (r#"<rect width="400" height="100" fill="white"/>"#, 1),
        ] {
            assert_eq!(
                still(&format!("{backdrop}{text}")).len(),
                count,
                "{backdrop}"
            );
        }
    }

    #[test]
    fn a_faint_counter_is_one_finding() {
        let count =
            (0..10).map(|i| format!(r#"<text id="n" x="10" y="48" fill="white">{i}</text>"#));
        assert_eq!(clip(count).len(), 1);
    }

    #[test]
    fn motion_needs_an_id_that_is_on_screen_once() {
        let boxes =
            |x: [i32; 4]| x.map(|x| format!(r#"<rect id="box" x="{x}" width="40" height="40"/>"#));
        let change = |frames| {
            let findings = clip(frames);
            findings
                .iter()
                .map(|f| {
                    serde_json::to_value(f).unwrap()["change"]
                        .as_str()
                        .unwrap()
                        .to_owned()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(change(boxes([0, 0, 300, 300])), ["position jump"]);
        assert_eq!(change(boxes([0, 10, 0, 0])), ["one-frame jitter"]);
        let fill = ["0.1", "0.1", "1", "1"]
            .map(|o| format!(r#"<text id="title" x="10" y="48" fill-opacity="{o}">Title</text>"#));
        assert_eq!(change(fill), ["opacity jump"]);
        let hidden = [0, 0, 300, 300].map(|x| {
            format!(r#"<text id="title" x="{x}" y="48" visibility="hidden">Title</text>"#)
        });
        assert_eq!(change(hidden), [] as [&str; 0]);
        // two instances of a scene, one of them leaves the canvas
        let mut twice = boxes([0, 0, 300, 300]);
        twice[1].push_str(r#"<rect id="box" x="300" width="40" height="40"/>"#);
        twice[2].push_str(r#"<rect id="box" x="900" width="40" height="40"/>"#);
        assert_eq!(change(twice), [] as [&str; 0]);
    }
}
