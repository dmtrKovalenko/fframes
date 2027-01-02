//! Map shaped text to ordinary SVG in fragment-local coordinates.
use std::{
    collections::HashMap,
    fmt::Write,
    hash::{DefaultHasher, Hash, Hasher},
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use lru::LruCache;
use parking_lot::Mutex;
use usvgr::{
    Rect,
    fontdb::Database,
    layout::PositionedGlyph,
    svgtree::{
        SvgAttributeValue,
        svgrtypes::{Length, LengthUnit},
    },
    tiny_skia_path::{PathBuilder, PathSegment},
};

use crate::{FFramesContext, Svgr, Transform, svgr};

/// Geometry of a visible text fragment, before the outer SVG transform.
/// The callback draws at (0, 0), the top left of the ink box. The mapper
/// places the returned SVG at (`x`, `y`) afterwards.
pub struct TextFragment<'a> {
    /// Glyph labels in drawing order. A ligature can contain several characters.
    /// Line labels preserve the internal spaces from SVG layout.
    pub text: &'a str,
    /// Zero-based index among the visible fragments.
    pub index: usize,
    /// Number of callbacks for this text element.
    pub count: usize,
    /// Zero-based line index of the first glyph.
    pub line_index: usize,
    /// Zero-based word index across the entire text element.
    pub word_index: usize,
    /// Left edge in the text element's coordinate system.
    pub x: f32,
    /// Top edge in the text element's coordinate system.
    pub y: f32,
    /// Ink width, excluding stroke.
    pub width: f32,
    /// Ink height, excluding stroke.
    pub height: f32,
    /// Distance from the top of the local ink box to the first baseline.
    pub baseline: f32,
    path: &'a SvgAttributeValue<'static>,
}

static NEXT_DEFINITION: AtomicUsize = AtomicUsize::new(0);

impl TextFragment<'_> {
    /// Clip local SVG to the resting ink box, excluding the stroke. Translate
    /// the content inside this clip to reveal a word as it slides into place.
    pub fn clip<'a>(&self, content: Svgr<'a>) -> Svgr<'a> {
        let id = format!(
            "ff-text-clip-{}",
            NEXT_DEFINITION.fetch_add(1, Ordering::Relaxed)
        );
        svgr!(
            <defs><clipPath id={id.clone()} clipPathUnits="userSpaceOnUse">
                <rect width={self.width} height={self.height}/>
            </clipPath></defs>
            <g clip-path={format!("url(#{id})")}>{content}</g>
        )
    }

    /// Show local SVG only through the shaped glyph outlines.
    pub fn mask_text<'a>(&self, content: Svgr<'a>) -> Svgr<'a> {
        let id = format!(
            "ff-text-mask-{}",
            NEXT_DEFINITION.fetch_add(1, Ordering::Relaxed)
        );
        svgr!(
            <defs><mask id={id.clone()} maskUnits="userSpaceOnUse" maskContentUnits="userSpaceOnUse"
                x="-1" y="-1" width={self.width + 2.} height={self.height + 2.} mask-type="alpha">
                <path d={self.path.clone()} fill="white" fill-opacity="1" stroke="none"
                    fill-rule="nonzero" shape-rendering="geometricPrecision"
                    marker-start="none" marker-mid="none" marker-end="none"/>
            </mask></defs>
            <g mask={format!("url(#{id})")}>{content}</g>
        )
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Unit {
    Letter,
    Word,
    Line,
}

#[derive(Debug)]
struct Part {
    text: String,
    line: usize,
    word: usize,
    baseline: f32,
    rect: Rect,
    path: SvgAttributeValue<'static>,
}

/// Successful layouts for a single font database. Share this cache between
/// workers and clear it when changing the database.
#[derive(Debug)]
pub struct TextLayouts(Mutex<LruCache<u64, Arc<Vec<Part>>>>);

impl Default for TextLayouts {
    fn default() -> Self {
        Self(Mutex::new(LruCache::new(NonZeroUsize::new(64).unwrap())))
    }
}

impl TextLayouts {
    /// Forget all shapes after loading or replacing fonts.
    pub fn clear(&mut self) {
        self.0.get_mut().clear();
    }
}

impl Svgr<'_> {
    /// Map the visible glyph clusters in one SVG `<text>` element. The shaper
    /// positions the whole run first, so kerning and ligatures survive the split.
    /// Spaces keep their advance without consuming a callback. A single
    /// callback can receive multiple characters, such as a ligature or a base
    /// letter with an accent. See [`Self::map_words`] for layout requirements.
    pub fn map_letters(
        self,
        ctx: &FFramesContext<'_, '_>,
        draw: impl FnMut(&TextFragment<'_>, Self) -> Self,
    ) -> Self {
        self.map_text(ctx, Unit::Letter, draw)
    }

    /// Map each whitespace-separated word in drawing order. The callback gets
    /// the word's ink bounds and an outline positioned at the local origin.
    /// It can return the outline, wrap it in SVG or replace it entirely.
    ///
    /// Use one horizontal `<text>` with plain text or positioned `<tspan>` rows.
    /// Set the family, absolute font size and other typography directly on the
    /// text. Layout runs before the parent SVG is available. Percentage positions
    /// and spacing, styled or nested spans, decorations, missing outlines and
    /// ambiguous mixed-direction clusters keep the original SVG without callbacks.
    ///
    /// Each fragment paints separately. Gradients can restart and overlapping
    /// letters with `fill-opacity` can darken. Set `opacity` on the text or a parent
    /// group for a single fade. Put shared filters on a parent group.
    ///
    /// ```rust
    /// # use fframes::{FFramesContext, Frame, Stagger, StaggerFrom, Svgr, Transform, animation::Easing, svgr, timeline};
    /// # fn title(frame: Frame, ctx: &FFramesContext) -> Svgr<'static> {
    /// let title = svgr!(<text font-family="DM Sans" font-size="60" x="80" y="120">
    ///     "Make videos with Rust"
    /// </text>);
    /// let stagger = Stagger::new(0.08).from(StaggerFrom::Center);
    /// let enter = timeline!(at 0.0 => 0.5, animate 0.0_f32 => 1.0, Easing::EaseOut);
    /// title.map_words(ctx, |word, content| {
    ///     let p = frame.animate_delayed(&enter, stagger.delay(word.index, word.count));
    ///     let slide = Transform::translate(0., (word.height + 1.) * (1. - p));
    ///     word.clip(svgr!(<g transform={slide}>{content}</g>))
    /// })
    /// # }
    /// ```
    pub fn map_words(
        self,
        ctx: &FFramesContext<'_, '_>,
        draw: impl FnMut(&TextFragment<'_>, Self) -> Self,
    ) -> Self {
        self.map_text(ctx, Unit::Word, draw)
    }

    /// Map lines separated by baseline changes, including positioned `<tspan>`
    /// rows from [`crate::Frame::text_break_lines`] when it returns a single `<text>`.
    /// See [`Self::map_words`] for layout requirements.
    pub fn map_lines(
        self,
        ctx: &FFramesContext<'_, '_>,
        draw: impl FnMut(&TextFragment<'_>, Self) -> Self,
    ) -> Self {
        self.map_text(ctx, Unit::Line, draw)
    }

    fn map_text(
        self,
        ctx: &FFramesContext<'_, '_>,
        unit: Unit,
        mut draw: impl FnMut(&TextFragment<'_>, Self) -> Self,
    ) -> Self {
        let Some((db, cache)) = ctx.font_source.and_then(|s| s.text_layouts()) else {
            return self;
        };
        let Some(key) = self.layout_key(unit, ctx) else {
            return self;
        };
        let hit = cache.0.lock().get(&key).cloned();
        let parts = if let Some(hit) = hit {
            hit
        } else {
            let size = &ctx.current_video_size;
            let source = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width={size.width} height={size.height}>
                {self.clone()}
            </svg>);
            let Ok(tree) =
                source.into_svg_tree(&usvgr::Options::default(), &mut usvgr::Cache::default(), db)
            else {
                return self;
            };
            let Some(parts) = shape(&tree, db, unit) else {
                return self;
            };
            let parts = Arc::new(parts);
            cache.0.lock().put(key, parts.clone());
            parts
        };

        let mut children = Vec::with_capacity(parts.len());
        for (index, part) in parts.iter().enumerate() {
            let r = part.rect;
            let fragment = TextFragment {
                text: &part.text,
                index,
                count: parts.len(),
                line_index: part.line,
                word_index: part.word,
                x: r.x(),
                y: r.y(),
                width: r.width(),
                height: r.height(),
                baseline: part.baseline - r.y(),
                path: &part.path,
            };
            let content = svgr!(
                <path d={part.path.clone()} fill-rule="nonzero" shape-rendering="geometricPrecision"
                    marker-start="none" marker-mid="none" marker-end="none"/>
            );
            let result = draw(&fragment, content);
            children.push(svgr!(<g transform={Transform::translate(r.x(), r.y())}>{result}</g>));
        }
        self.into_group(children.into())
    }

    fn layout_key(&self, unit: Unit, ctx: &FFramesContext<'_, '_>) -> Option<u64> {
        let mut hash = DefaultHasher::new();
        unit.hash(&mut hash);
        ctx.current_video_size.width.hash(&mut hash);
        ctx.current_video_size.height.hash(&mut hash);
        self.hash_text(&mut hash)?;
        Some(hash.finish())
    }
}

// An isolated text element has no parent font, stylesheet or viewBox. Reject
// positions that would move when the caller scales a surrounding SVG.
fn percentage(value: &SvgAttributeValue<'_>) -> bool {
    match value {
        SvgAttributeValue::StringStorage(s) => s.as_str().contains('%'),
        SvgAttributeValue::Length(l) => l.unit == LengthUnit::Percent,
        _ => false,
    }
}

fn absolute_size(value: &SvgAttributeValue<'_>) -> bool {
    let length = match value {
        SvgAttributeValue::StringStorage(s) => s.as_str().trim().parse::<Length>().ok(),
        SvgAttributeValue::Length(l) => Some(*l),
        SvgAttributeValue::Float(n, _) => return n.is_finite() && *n > 0.,
        _ => None,
    };
    length.is_some_and(|l| {
        l.number > 0.
            && l.number.is_finite()
            && !matches!(
                l.unit,
                LengthUnit::Em | LengthUnit::Ex | LengthUnit::Percent
            )
    })
}

fn text_attributes<'a>(attrs: impl Iterator<Item = (&'a str, SvgAttributeValue<'a>)>) -> bool {
    let (mut family, mut size) = (false, false);
    let mut supported = |name: &str, value: &SvgAttributeValue<'_>| match name {
        "font-family" => {
            family = true;
            matches!(value, SvgAttributeValue::StringStorage(s)
                if !matches!(s.as_str().trim(), "" | "inherit"))
        }
        "font-size" => {
            size = true;
            absolute_size(value)
        }
        "x" | "y" | "dx" | "dy" | "textLength" | "letter-spacing" | "word-spacing" => {
            !percentage(value)
        }
        "writing-mode" => matches!(value, SvgAttributeValue::StringStorage(s)
            if matches!(s.as_str(), "lr" | "rl" | "lr-tb" | "rl-tb" | "horizontal-tb")),
        "class" => false,
        _ => true,
    };
    // The tree macro expands literal inline styles at compile time. Read
    // unexpanded styles with the same tokenizer in XML and dynamic trees.
    for (name, value) in attrs {
        if name == "style" {
            let SvgAttributeValue::StringStorage(css) = value else {
                return false;
            };
            // Only the last declaration per property is effective within
            // the style. A conflicting presentation attribute must also
            // be safe to resolve without the parent.
            let declarations = simplecss::DeclarationTokenizer::from(css.as_str())
                .map(|d| (d.name, d.value))
                .collect::<HashMap<_, _>>();
            for (name, value) in declarations {
                if !supported(name, &value.into()) {
                    return false;
                }
            }
        } else if !supported(name, &value) {
            return false;
        }
    }
    family && size
}

// Only positioned tspans can share the outer group's paint.
fn span_attribute(name: &str, value: &SvgAttributeValue<'_>) -> bool {
    matches!(name, "x" | "y" | "dx" | "dy" | "rotate" | "text-anchor") && !percentage(value)
}

// Keep the text's original paint, opacity, id and transform on the outer group.
// Only layout attributes belong to the input. The output paths already include them.
fn group_attribute(name: &str) -> bool {
    !matches!(
        name,
        "x" | "y"
            | "dx"
            | "dy"
            | "rotate"
            | "textLength"
            | "lengthAdjust"
            | "text-anchor"
            | "dominant-baseline"
            | "alignment-baseline"
    )
}

#[cfg(all(feature = "compile-time-svgtree", not(target_arch = "wasm32")))]
impl Svgr<'_> {
    fn hash_text(&self, hash: &mut DefaultHasher) -> Option<()> {
        use usvgr::svgtree::{EId, NestedNodeKind};
        let [Some(root)] = self.svg_tree.nodes.as_slice() else {
            return None;
        };
        if !matches!(
            root.kind,
            NestedNodeKind::Element {
                tag_name: EId::Text
            }
        ) {
            return None;
        }
        if !text_attributes(
            root.attrs
                .iter()
                .map(|a| (a.name.to_str(), a.value.clone())),
        ) {
            return None;
        }
        for child in root.children.iter().flatten() {
            if !matches!(
                child.kind,
                NestedNodeKind::Text(_)
                    | NestedNodeKind::Element {
                        tag_name: EId::Tspan
                    }
            ) || child
                .attrs
                .iter()
                .any(|a| !span_attribute(a.name.to_str(), &a.value))
                || child
                    .children
                    .iter()
                    .flatten()
                    .any(|c| !matches!(c.kind, NestedNodeKind::Text(_)))
            {
                return None;
            }
        }
        if let Some(key) = root.static_hash {
            key.hash(hash);
        } else {
            // usvgr hashes a flat sequence of values. Also distinguish attribute
            // names and which tspan owns each dynamic piece of text.
            for node in std::iter::once(root).chain(root.children.iter().flatten()) {
                std::mem::discriminant(&node.kind).hash(hash);
                node.children.iter().flatten().count().hash(hash);
                node.attrs.len().hash(hash);
                for attr in &node.attrs {
                    attr.name.to_str().hash(hash);
                }
            }
            root.compute_runtime_hash(hash.finish()).hash(hash);
        }
        Some(())
    }

    fn into_group(mut self, children: Self) -> Self {
        use usvgr::svgtree::{EId, NestedNodeKind};
        if let [Some(root)] = self.svg_tree.nodes.as_mut_slice() {
            root.kind = NestedNodeKind::Element { tag_name: EId::G };
            root.static_hash = None;
            root.attrs = std::mem::take(&mut root.attrs)
                .into_vec()
                .into_iter()
                .filter(|a| group_attribute(a.name.to_str()))
                .collect();
            root.children = children.as_subtree();
        }
        self
    }
}

#[cfg(any(not(feature = "compile-time-svgtree"), target_arch = "wasm32"))]
impl Svgr<'_> {
    fn hash_text(&self, hash: &mut DefaultHasher) -> Option<()> {
        let doc = usvgr::roxmltree::Document::parse(&self.value).ok()?;
        let root = doc.root_element();
        if !root.has_tag_name("text")
            || !text_attributes(root.attributes().map(|a| (a.name(), a.value().into())))
            || root
                .children()
                .filter(usvgr::roxmltree::Node::is_element)
                .any(|c| {
                    !c.has_tag_name("tspan")
                        || c.attributes()
                            .any(|a| !span_attribute(a.name(), &a.value().into()))
                        || c.children().any(|n| n.is_element())
                })
        {
            return None;
        }
        self.value.hash(hash);
        Some(())
    }

    fn into_group(self, children: Self) -> Self {
        let Ok(doc) = usvgr::roxmltree::Document::parse(&self.value) else {
            return self;
        };
        let root = doc.root_element();
        if !root.has_tag_name("text") {
            return self;
        }
        let mut group = String::from("<g");
        for attr in root.attributes().filter(|a| group_attribute(a.name())) {
            group.push(' ');
            group.push_str(&self.value[attr.range()]);
        }
        group.push('>');
        group.push_str(&children.value);
        group.push_str("</g>");
        Self {
            value: group,
            ..Default::default()
        }
    }
}

#[derive(Default)]
struct Outline(PathBuilder);

impl ttf_parser::OutlineBuilder for Outline {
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

fn glyph_path(
    face: &ttf_parser::Face<'_>,
    glyph: &PositionedGlyph,
) -> Option<usvgr::tiny_skia_path::Path> {
    let mut outline = Outline::default();
    face.outline_glyph(glyph.id, &mut outline)?;
    outline.0.finish()?.transform(glyph.outline_transform())
}

struct Run {
    line: usize,
    word: usize,
    baseline: f32,
    text: String,
    outline: PathBuilder,
}

impl Run {
    fn finish(self) -> Option<Part> {
        let path = self.outline.finish()?;
        let rect = path.compute_tight_bounds()?;
        let path = path.transform(usvgr::Transform::from_translate(-rect.x(), -rect.y()))?;
        let mut d = String::new();
        for segment in path.segments() {
            match segment {
                PathSegment::MoveTo(p) => write!(d, "M{} {} ", p.x, p.y),
                PathSegment::LineTo(p) => write!(d, "L{} {} ", p.x, p.y),
                PathSegment::QuadTo(a, p) => write!(d, "Q{} {} {} {} ", a.x, a.y, p.x, p.y),
                PathSegment::CubicTo(a, b, p) => {
                    write!(d, "C{} {} {} {} {} {} ", a.x, a.y, b.x, b.y, p.x, p.y)
                }
                PathSegment::Close => write!(d, "Z "),
            }
            .ok()?;
        }
        Some(Part {
            text: self.text,
            line: self.line,
            word: self.word,
            baseline: self.baseline,
            rect,
            path: d.into(),
        })
    }
}

fn single_text(group: &usvgr::Group) -> Option<&usvgr::Text> {
    match group.children() {
        [usvgr::Node::Text(text)] => Some(text),
        [usvgr::Node::Group(child)] => single_text(child),
        _ => None,
    }
}

// usvgr labels the last glyph in a left-to-right cluster and the first
// in a right-to-left cluster. It does not expose the cluster boundaries.
// If labels are missing at a possible direction change, do not guess which
// side owns the marks. Single-glyph clusters need no direction check.
fn cluster_order(text: &usvgr::Text) -> Option<bool> {
    if text
        .layouted()
        .iter()
        .flat_map(|s| &s.positioned_glyphs)
        .all(|g| !g.text.is_empty())
    {
        return Some(false);
    }
    let mut rtl = None;
    for chunk in text.chunks() {
        let info = unicode_bidi::BidiInfo::new(chunk.text(), Some(unicode_bidi::Level::ltr()));
        for paragraph in &info.paragraphs {
            let (levels, runs) = info.visual_runs(paragraph, paragraph.range.clone());
            for run in runs {
                let right_to_left = levels[run.start].is_rtl();
                if *rtl.get_or_insert(right_to_left) != right_to_left {
                    return None;
                }
            }
        }
    }
    rtl
}

fn take_cluster<'a>(
    glyphs: &mut &'a [PositionedGlyph],
    rtl: bool,
) -> Option<(&'a str, &'a [PositionedGlyph])> {
    let (label, end) = if rtl {
        let (first, rest) = glyphs.split_first()?;
        if first.text.is_empty() {
            return None;
        }
        (
            first,
            1 + rest.iter().take_while(|g| g.text.is_empty()).count(),
        )
    } else {
        let index = glyphs.iter().position(|g| !g.text.is_empty())?;
        (&glyphs[index], index + 1)
    };
    let (cluster, rest) = glyphs.split_at(end);
    *glyphs = rest;
    Some((&label.text, cluster))
}

// A combining mark may come first and have a vertical offset. Use the
// advancing glyph to determine the line in a multi-glyph cluster.
fn cluster_baseline(face: &ttf_parser::Face<'_>, cluster: &[PositionedGlyph]) -> Option<f32> {
    let (last, preceding) = cluster.split_last()?;
    for glyph in preceding {
        if face.glyph_hor_advance(glyph.id)? != 0 {
            return Some(glyph.transform().ty);
        }
    }
    Some(last.transform().ty)
}

#[derive(Default)]
struct Fragments {
    parts: Vec<Part>,
    run: Option<Run>,
    spaces: String,
    line: usize,
    word: usize,
}

impl Fragments {
    fn append(
        &mut self,
        face: &ttf_parser::Face<'_>,
        mut glyphs: &[PositionedGlyph],
        rtl: bool,
        unit: Unit,
    ) -> Option<()> {
        while !glyphs.is_empty() {
            let (label, cluster) = take_cluster(&mut glyphs, rtl)?;
            if cluster.iter().any(|g| g.id.0 == 0) {
                return None;
            }
            if label.trim().is_empty() {
                // Some fonts draw a visible stroke for the Ogham space mark.
                // Only skip separators that really are blank.
                if cluster
                    .iter()
                    .any(|g| face.glyph_bounding_box(g.id).is_some())
                {
                    return None;
                }
                self.spaces.push_str(label);
                continue;
            }
            let y = cluster_baseline(face, cluster)?;
            let space = !self.spaces.is_empty();
            if let Some(current) = &mut self.run {
                let next_line = (current.baseline - y).abs() > 0.5;
                if next_line {
                    self.line += 1;
                }
                if next_line || space {
                    self.word += 1;
                }
                if next_line || (space && unit == Unit::Word) || unit == Unit::Letter {
                    self.parts.push(self.run.take()?.finish()?);
                } else if space {
                    current.text.push_str(&self.spaces);
                }
            }
            let current = self.run.get_or_insert_with(|| Run {
                line: self.line,
                word: self.word,
                baseline: y,
                text: String::new(),
                outline: PathBuilder::new(),
            });
            current.text.push_str(label);
            for glyph in cluster {
                current.outline.push_path(&glyph_path(face, glyph)?);
            }
            self.spaces.clear();
        }
        Some(())
    }
}

fn shape(tree: &usvgr::Tree, db: &Database, unit: Unit) -> Option<Vec<Part>> {
    let text = single_text(tree.root())?;
    // Bitmap, SVG and color glyphs are rendered as groups, even when the
    // font also contains a monochrome outline.
    if text.writing_mode() != usvgr::WritingMode::LeftToRight
        || text.rendering_mode() == usvgr::TextRendering::OptimizeSpeed
        || text
            .flattened()
            .children()
            .iter()
            .any(|node| !matches!(node, usvgr::Node::Path(_)))
    {
        return None;
    }
    // Negative letter spacing can make the shaper omit a whole cluster,
    // including the only space separating two words. Labels are slices of the
    // input, even for ligatures and visually reordered runs.
    let expected: usize = text.chunks().iter().map(|c| c.text().len()).sum();
    let actual: usize = text
        .layouted()
        .iter()
        .flat_map(|s| &s.positioned_glyphs)
        .map(|g| g.text.len())
        .sum();
    if expected != actual {
        return None;
    }
    let rtl = cluster_order(text)?;
    let mut fragments = Fragments::default();
    for span in text.layouted() {
        if span.visibility != usvgr::Visibility::Visible
            || span.underline.is_some()
            || span.overline.is_some()
            || span.line_through.is_some()
        {
            return None;
        }
        // Reuse one parsed face and variation setup for consecutive glyphs.
        // A fallback font or a size change starts a new run.
        for glyphs in span
            .positioned_glyphs
            .chunk_by(|a, b| a.font == b.font && a.font_size() == b.font_size())
        {
            let first = glyphs.first()?;
            db.with_face_data(first.font, |data, index| {
                let mut face = ttf_parser::Face::parse(data, index).ok()?;
                if span.font_optical_sizing == usvgr::FontOpticalSizing::Auto {
                    face.set_variation(ttf_parser::Tag::from_bytes(b"opsz"), first.font_size());
                }
                for v in &span.variations {
                    face.set_variation(ttf_parser::Tag::from_bytes(&v.tag), v.value);
                }
                fragments.append(&face, glyphs, rtl, unit)
            })??;
        }
    }
    fragments.parts.push(fragments.run?.finish()?);
    Some(fragments.parts)
}
