//! The text overlap, contrast and motion checks of `inspect`. Workers keep measurements
//! only. Motion needs the previous two frames, in order, and resets at scene boundaries.
use parking_lot::RwLock;
use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use usvgr::{Color, Group, Node, Paint, Rect, Tree, fontdb::Database, tiny_skia_path::PathVerb};

use super::{Finding, FrameReport, Severity};

#[derive(Serialize)]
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

fn bounds(r: Rect) -> [f32; 4] {
    [r.x(), r.y(), r.width(), r.height()]
}

#[derive(Clone, Copy)]
struct Pose {
    rect: Rect,
    opacity: f32,
}

#[derive(Default)]
pub(super) struct Snapshot {
    poses: BTreeMap<String, Pose>,
    warnings: Vec<(String, String, Detail)>,
    diagonal: f32,
}

#[derive(Default)]
pub(super) struct Audit {
    older: BTreeMap<String, Pose>,
    previous: BTreeMap<String, Pose>,
    last_frame: Option<usize>,
    /// The finding of every key seen so far, as an index into the findings.
    found: HashMap<String, usize>,
}

impl Audit {
    pub(super) fn check(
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
        for (id, &now) in &snapshot.poses {
            let Some(&prev) = self.previous.get(id) else {
                continue;
            };
            if let Some(change) = motion(self.older.get(id).copied(), prev, now, snapshot.diagonal)
            {
                snapshot.warnings.push((
                    format!("{change}:{id}"),
                    format!(
                        "{change} on #{id} across frames {} to {}",
                        report
                            .frame
                            .saturating_sub(if change == "one-frame jitter" { 2 } else { 1 }),
                        report.frame
                    ),
                    Detail::Motion {
                        id: id.clone(),
                        change,
                        previous_bbox: bounds(prev.rect),
                        bbox: bounds(now.rect),
                    },
                ));
            }
        }
        self.older = std::mem::replace(&mut self.previous, snapshot.poses);
        self.last_frame = Some(report.frame);
        for (key, message, detail) in snapshot.warnings {
            if let Some(&index) = self.found.get(&key) {
                let finding = &mut findings[index];
                // several words of one frame can share a key
                if finding.last_frame != report.frame {
                    finding.last_frame = report.frame;
                    finding.last_seconds = report.seconds;
                    finding.frames += 1;
                }
                for scene in &report.scenes {
                    if !finding.scenes.contains(scene) {
                        finding.scenes.push(scene.clone());
                    }
                }
            } else {
                findings.push(Finding {
                    detail: Some(detail),
                    key: format!("audit:{key}"),
                    severity: Severity::Warning,
                    message,
                    first_frame: report.frame,
                    last_frame: report.frame,
                    first_seconds: report.seconds,
                    last_seconds: report.seconds,
                    frames: 1,
                    scenes: report.scenes.clone(),
                });
                self.found.insert(key, findings.len() - 1);
            }
        }
    }
}

fn motion(older: Option<Pose>, prev: Pose, now: Pose, diagonal: f32) -> Option<&'static str> {
    if (prev.opacity - now.opacity).abs() >= 0.75 {
        return Some("opacity jump");
    }
    if prev.opacity.min(now.opacity) < 0.1 {
        return None;
    }
    let center = |r: Rect| (r.x() + r.width() * 0.5, r.y() + r.height() * 0.5);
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

/// The part of the lower word's height that two words must share. Dense lines whose
/// descenders touch the next line stay readable.
const MIN_OVERLAP: f32 = 0.25;

/// The part of a word's height that a shape in the same color must cover in both
/// directions. An underline or a strikethrough is thinner.
const MIN_SHAPE_OVERLAP: f32 = 0.15;

struct Word {
    /// The place in the paint order.
    order: usize,
    /// The number of layers painted before it.
    layer: usize,
    /// `None` when it is not one opaque color.
    color: Option<Color>,
    key: String,
    text: String,
    rect: Rect,
}

/// Each font ID belongs to this scan's database. Cache the unscaled ink box.
#[derive(Default)]
pub(super) struct GlyphBounds(RwLock<HashMap<(usvgr::fontdb::ID, u16), Option<Rect>>>);

impl GlyphBounds {
    fn get(&self, fonts: &Database, glyph: &usvgr::layout::PositionedGlyph) -> Option<Rect> {
        let key = (glyph.font, glyph.id.0);
        if let Some(rect) = self.0.read().get(&key) {
            return *rect;
        }
        let rect = fonts
            .with_face_data(glyph.font, |data, index| {
                let b = ttf_parser::Face::parse(data, index)
                    .ok()?
                    .glyph_bounding_box(glyph.id)?;
                Rect::from_ltrb(
                    b.x_min.into(),
                    b.y_min.into(),
                    b.x_max.into(),
                    b.y_max.into(),
                )
            })
            .flatten();
        self.0.write().insert(key, rect);
        rect
    }
}

struct Layout<'a> {
    glyphs: &'a GlyphBounds,
    fonts: &'a Database,
    canvas: Rect,
    words: Vec<Word>,
    // An unknown paint obscures earlier colors wherever its box intersects a word.
    layers: Vec<(Rect, Option<Color>)>,
    snapshot: Snapshot,
}

pub(super) fn scan(
    tree: &Tree,
    fonts: &Database,
    background: crate::Color,
    glyphs: &GlyphBounds,
) -> Snapshot {
    let size = tree.size();
    let canvas = size.to_rect(0., 0.).unwrap();
    let color =
        (background.a == 255).then_some(Color::new_rgb(background.r, background.g, background.b));
    let mut layout = Layout {
        fonts,
        glyphs,
        canvas,
        words: Vec::new(),
        layers: vec![(canvas, color)],
        snapshot: Snapshot {
            diagonal: size.width().hypot(size.height()),
            ..Snapshot::default()
        },
    };
    layout.visit(tree.root(), 1.);
    layout.overlaps();
    layout.merged_shapes();
    layout.snapshot
}

impl Layout<'_> {
    fn visit(&mut self, group: &Group, opacity: f32) {
        for node in group.children() {
            let rect = node.abs_bounding_box();
            if self.canvas.intersect(&rect).is_none() {
                continue;
            }
            match node {
                Node::Path(p) if p.visibility() != usvgr::Visibility::Visible => continue,
                Node::Image(i) if i.visibility() != usvgr::Visibility::Visible => continue,
                _ => {}
            }
            let alpha = match node {
                Node::Group(g) => opacity * g.opacity().get(),
                Node::Path(p) => opacity * p.fill().map_or(1., |f| f.opacity().get()),
                _ => opacity,
            };
            if !node.id().is_empty() {
                self.snapshot.poses.insert(
                    node.id().to_owned(),
                    Pose {
                        rect,
                        opacity: alpha,
                    },
                );
            }
            if alpha == 0. && !matches!(node, Node::Group(_)) {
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
                }
                _ => self.layers.push((rect, None)),
            }
        }
    }

    fn text(&mut self, text: &usvgr::Text, opacity: f32) {
        if opacity < 0.1 {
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
            if alpha < 0.1 {
                continue;
            }
            for glyphs in span
                .positioned_glyphs
                .split(|g| !g.text.is_empty() && g.text.trim().is_empty())
                .filter(|w| !w.is_empty())
            {
                let mut ink = None;
                let mut content = String::new();
                for glyph in glyphs {
                    content.push_str(&glyph.text);
                    let Some(rect) = self
                        .glyphs
                        .get(self.fonts, glyph)
                        .and_then(|r| r.transform(transform.pre_concat(glyph.outline_transform())))
                    else {
                        continue;
                    };
                    ink = Some(ink.and_then(|prev: Rect| prev.join(&rect)).unwrap_or(rect));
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
                if let Paint::Color(color) = fill.paint()
                    && alpha == 1.
                    && span.stroke.is_none()
                    && let Some(bg) = self.background(rect)
                {
                    let ratio = contrast(*color, bg);
                    let size = span.font_size.get() * transform.sy.hypot(transform.kx);
                    let minimum = if size >= 24. { 3. } else { 4.5 };
                    if ratio < minimum {
                        let message = format!(
                            "low contrast on {content:?} at {:.0},{:.0} ({ratio:.2}:1, target {minimum}:1)",
                            rect.x(),
                            rect.y()
                        );
                        self.snapshot.warnings.push((
                            // the fix is a color, so words in the same colors are one finding
                            format!("contrast:{color:?}:{bg:?}:{minimum}"),
                            message,
                            Detail::LowContrast {
                                text: content.clone(),
                                bbox: bounds(rect),
                                ratio,
                                minimum,
                            },
                        ));
                    }
                }
                self.words.push(Word {
                    order: self.words.len(),
                    layer: self.layers.len(),
                    color: match fill.paint() {
                        Paint::Color(color) if alpha == 1. => Some(*color),
                        _ => None,
                    },
                    key,
                    text: content,
                    rect,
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

    /// A solid rectangle between the two words hides the part of the lower one.
    fn hidden_between(&self, a: &Word, b: &Word, hit: Rect) -> bool {
        self.layers[a.layer.min(b.layer)..a.layer.max(b.layer)]
            .iter()
            .any(|(rect, color)| color.is_some() && rect.intersect(&hit) == Some(hit))
    }

    /// Solid rectangles that cover a part of a word in the word's own color: the two
    /// become one shape, like a period that lands on the last letter.
    fn merged_shapes(&mut self) {
        // the first layer is the background of the video
        for (shape, color) in self.layers.iter().skip(1) {
            let Some(color) = color else { continue };
            for word in &self.words {
                let min = MIN_SHAPE_OVERLAP * word.rect.height();
                if word.color == Some(*color)
                    && let Some(hit) = shape.intersect(&word.rect)
                    && hit != word.rect
                    && hit.width() >= min
                    && hit.height() >= min
                {
                    self.snapshot.warnings.push((
                        format!("shape:{}", word.key),
                        format!(
                            "a shape at {:.0},{:.0} covers part of {:?} in the same color, so they look like one",
                            hit.x(),
                            hit.y(),
                            word.text
                        ),
                        Detail::ShapeOverlap {
                            text: word.text.clone(),
                            bbox: bounds(word.rect),
                            shape_bbox: bounds(*shape),
                        },
                    ));
                }
            }
        }
    }

    fn overlaps(&mut self) {
        self.words
            .sort_by(|a, b| a.rect.left().total_cmp(&b.rect.left()));
        for (i, a) in self.words.iter().enumerate() {
            for b in &self.words[i + 1..] {
                if b.rect.left() >= a.rect.right() {
                    break;
                }
                // a word over its own copy is a shadow, an outline or a cross-fade
                if a.text != b.text
                    && let Some(hit) = a.rect.intersect(&b.rect)
                    && hit.width() > 1.
                    && hit.height() > 1.
                    && hit.height() >= MIN_OVERLAP * a.rect.height().min(b.rect.height())
                    && !self.hidden_between(a, b, hit)
                {
                    self.snapshot.warnings.push((
                        // one finding for a title over a list, not one for every line
                        format!(
                            "overlap:{}",
                            if a.order > b.order { &a.key } else { &b.key }
                        ),
                        format!(
                            "text overlap at {:.0},{:.0} between {:?} and {:?}",
                            hit.x(),
                            hit.y(),
                            a.text,
                            b.text
                        ),
                        Detail::TextOverlap {
                            text: a.text.clone(),
                            other_text: b.text.clone(),
                            bbox: bounds(a.rect),
                            other_bbox: bounds(b.rect),
                        },
                    ));
                }
            }
        }
    }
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
        scan(&tree, &db, crate::Color::WHITE, &GlyphBounds::default())
    }

    fn report(frame: usize) -> FrameReport {
        FrameReport {
            frame,
            seconds: frame as f32 / 30.,
            scenes: Vec::new(),
            diagnostics: Vec::new(),
        }
    }

    #[test]
    fn overlap_is_one_finding_for_the_two_words_across_gaps() {
        let svg = r#"<text x="10" y="45">one two</text><g transform="translate(78 0)"><text y="45">three</text></g>"#;
        let mut audit = Audit::default();
        let mut findings = Vec::new();
        for (i, source) in [svg, svg, "", svg].into_iter().enumerate() {
            audit.check(snapshot(source), &report(i), false, &mut findings);
        }
        assert_eq!(findings.len(), 1);
        let first = serde_json::to_value(&findings[0]).unwrap();
        assert_eq!(first["kind"], "text_overlap");
        assert_eq!(first["text"], "two");
        assert_eq!(first["other_text"], "three");
        assert_eq!(first["frames"], 3);
        assert_eq!(first["last_frame"], 3);
        assert!(first["other_bbox"][0].as_f64().unwrap() >= 78.);
    }

    #[test]
    fn touching_lines_and_copies_of_a_word_do_not_overlap() {
        for (svg, count) in [
            (
                r#"<text x="10" y="40">gp</text><text x="10" y="67">HH</text>"#,
                0,
            ),
            (
                r#"<text x="10" y="40">Title</text><text x="12" y="42">Title</text>"#,
                0,
            ),
            (
                r#"<text x="10" y="40">gp</text><text x="10" y="50">HH</text>"#,
                1,
            ),
        ] {
            assert_eq!(snapshot(svg).warnings.len(), count, "{svg}");
        }
    }

    #[test]
    fn a_shape_in_the_color_of_a_word_must_not_cover_part_of_it() {
        let text = r#"<text x="10" y="48">GPU</text>"#;
        for (shape, count) in [
            (r#"<rect x="50" y="38" width="10" height="10"/>"#, 1),
            // another color, an underline, next to the word
            (
                r#"<rect x="50" y="38" width="10" height="10" fill="red"/>"#,
                0,
            ),
            (r#"<rect x="10" y="46" width="60" height="2"/>"#, 0),
            (r#"<rect x="120" y="38" width="10" height="10"/>"#, 0),
        ] {
            let result = snapshot(&format!("{text}{shape}"));
            assert_eq!(result.warnings.len(), count, "{shape}");
        }
    }

    #[test]
    fn words_behind_a_solid_panel_do_not_overlap() {
        let panel = r#"<rect width="400" height="100" fill="white"/>"#;
        for (panel, count) in [("", 1), (panel, 0)] {
            let svg = format!(
                r#"<text x="10" y="48">Behind</text>{panel}<text x="10" y="48">Title</text>"#
            );
            assert_eq!(snapshot(&svg).warnings.len(), count);
        }
    }

    #[test]
    fn low_contrast_is_one_finding_per_color_pair() {
        let mut audit = Audit::default();
        let mut findings = Vec::new();
        for frame in [0, 8] {
            let svg = r##"<text x="10" y="40" fill="#eee">one two</text>"##;
            audit.check(snapshot(svg), &report(frame), false, &mut findings);
        }
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].frames, 2);
    }

    #[test]
    fn named_words_keep_their_identity_when_they_cross() {
        let mut audit = Audit::default();
        let mut findings = Vec::new();
        for (frame, x) in [20, 40].into_iter().enumerate() {
            let svg = format!(
                r#"<text id="a" x="{x}" y="32">Left</text><text id="b" x="30" y="32">Right</text>"#
            );
            audit.check(snapshot(&svg), &report(frame), false, &mut findings);
        }
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].frames, 2);
    }

    #[test]
    fn tracks_a_rect_through_an_invisible_group() {
        let mut audit = Audit::default();
        let mut findings = Vec::new();
        for frame in [0, 1] {
            let svg = format!(r#"<rect id="target" opacity="{frame}" width="40" height="40"/>"#);
            audit.check(snapshot(&svg), &report(frame), false, &mut findings);
        }
        assert_eq!(findings.len(), 1);
        assert!(findings[0].message.contains("opacity jump"));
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
            let result = snapshot(&format!("{backdrop}{text}"));
            assert_eq!(result.warnings.len(), count, "{backdrop}");
        }
        assert!(
            snapshot(&format!(r#"<g opacity="0">{text}{text}</g>"#))
                .warnings
                .is_empty()
        );
    }

    #[test]
    fn motion_needs_a_stable_id_and_consecutive_frames_in_one_scene() {
        let mut audit = Audit::default();
        let mut findings = Vec::new();
        for (frame, x, opacity, cut) in [
            (0, 0, 1., false),
            (1, 10, 1., false),
            (2, 0, 1., false),
            (3, 300, 1., true),
            (4, 10, 1., false),
            (5, 10, 0.1, false),
            (7, 300, 1., false),
        ] {
            let svg = format!(
                r#"<g id="box" opacity="{opacity}"><rect x="{x}" width="40" height="40"/></g>"#
            );
            audit.check(snapshot(&svg), &report(frame), cut, &mut findings);
        }
        let changes: Vec<_> = findings
            .iter()
            .map(|f| {
                (
                    f.first_frame,
                    serde_json::to_value(f).unwrap()["change"].clone(),
                )
            })
            .collect();
        assert_eq!(
            changes,
            [
                (2, "one-frame jitter".into()),
                (4, "position jump".into()),
                (5, "opacity jump".into())
            ]
        );
    }
}
