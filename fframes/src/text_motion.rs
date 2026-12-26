//! Map shaped text to ordinary SVG in fragment-local coordinates.
use std::{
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
    svgtree::SvgAttributeValue,
    tiny_skia_path::{PathBuilder, PathSegment},
};

use crate::{FFramesContext, Svgr, Transform, svgr};

/// Geometry of a visible text fragment, before the outer SVG transform.
/// The callback draws at (0, 0), the top left of the ink box. The mapper
/// places the returned SVG at (`x`, `y`) afterwards.
pub struct TextFragment<'a> {
    /// Original characters in drawing order. A ligature can contain several.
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
    /// Clip local SVG to the resting ink box. Translate the content inside
    /// this clip to reveal a word as it slides into place.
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
                <path d={self.path.clone()} fill="white" stroke="none"/>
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
    /// Spaces keep their advance without consuming a callback.
    pub fn map_letters(
        self,
        ctx: &FFramesContext<'_, '_>,
        draw: impl FnMut(&TextFragment<'_>, Self) -> Self,
    ) -> Self {
        self.map_text(ctx, Unit::Letter, draw)
    }

    /// Map each whitespace-separated word. Return the supplied outline or wrap it
    /// in any SVG. Set the font on the text itself and put filters on a parent group.
    /// Gradients in object bounding box units restart on each fragment.
    ///
    /// Mapping accepts a single `<text>` with plain text or positioned `<tspan>` rows.
    /// Styled spans, decorations and missing outlines keep the original SVG.
    ///
    /// ```ignore
    /// let title = svgr!(<text font-family="DM Sans" font-size="60" x="80" y="120">
    ///     "Make videos with Rust"
    /// </text>);
    /// let stagger = Stagger::new(0.08).from(StaggerFrom::Center);
    /// title.map_words(ctx, |word, content| {
    ///     let p = frame.animate_delayed(&self.enter, stagger.delay(word.index, word.count));
    ///     svgr!(<g opacity={p} transform={Transform::translate(0, 40. * (1. - p))}>
    ///         {content}
    ///     </g>)
    /// })
    /// ```
    pub fn map_words(
        self,
        ctx: &FFramesContext<'_, '_>,
        draw: impl FnMut(&TextFragment<'_>, Self) -> Self,
    ) -> Self {
        self.map_text(ctx, Unit::Word, draw)
    }

    /// Map lines separated by baseline changes, including positioned `<tspan>`
    /// rows from [`crate::Frame::text_break_lines`].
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
            let content = svgr!(<path d={part.path.clone()}/>);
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

// Only positioned tspans can share the outer group's paint.
fn span_attribute(name: &str) -> bool {
    matches!(name, "x" | "y" | "dx" | "dy" | "rotate" | "text-anchor")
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
        for child in root.children.iter().flatten() {
            if !matches!(
                child.kind,
                NestedNodeKind::Text(_)
                    | NestedNodeKind::Element {
                        tag_name: EId::Tspan
                    }
            ) || child.attrs.iter().any(|a| !span_attribute(a.name.to_str()))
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
            // usvgr hashes attribute values. Include their names in the seed.
            for node in std::iter::once(root).chain(root.children.iter().flatten()) {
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
            || root
                .children()
                .filter(usvgr::roxmltree::Node::is_element)
                .any(|c| {
                    !c.has_tag_name("tspan")
                        || c.attributes().any(|a| !span_attribute(a.name()))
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
        group.into()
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
    db: &Database,
    span: &usvgr::layout::Span,
    glyph: &PositionedGlyph,
) -> Option<usvgr::tiny_skia_path::Path> {
    db.with_face_data(glyph.font, |data, index| {
        let mut face = ttf_parser::Face::parse(data, index).ok()?;
        if span.font_optical_sizing == usvgr::FontOpticalSizing::Auto {
            face.set_variation(ttf_parser::Tag::from_bytes(b"opsz"), glyph.font_size());
        }
        for v in &span.variations {
            face.set_variation(ttf_parser::Tag::from_bytes(&v.tag), v.value);
        }
        let mut outline = Outline::default();
        face.outline_glyph(glyph.id, &mut outline)?;
        outline.0.finish()?.transform(glyph.outline_transform())
    })?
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

// usvgr attaches the source text to the last glyph of a left-to-right
// cluster and the first of a right-to-left cluster. Keep the marks with it.
fn take_cluster<'a>(
    glyphs: &mut &'a [PositionedGlyph],
) -> Option<(&'a str, &'a [PositionedGlyph])> {
    use unicode_bidi::BidiClass::{AL, R};
    let label = glyphs.iter().position(|g| !g.text.is_empty())?;
    let text = &glyphs[label].text;
    let mut end = label + 1;
    if glyphs.get(end).is_some_and(|g| g.text.is_empty())
        && matches!(unicode_bidi::bidi_class(text.chars().next()?), AL | R)
    {
        end += glyphs[end..]
            .iter()
            .take_while(|g| g.text.is_empty())
            .count();
    }
    let (cluster, rest) = glyphs.split_at(end);
    *glyphs = rest;
    Some((text, cluster))
}

// A combining mark may come first and have a vertical offset. Use the
// advancing glyph to determine the line in a multi-glyph cluster.
fn cluster_baseline(db: &Database, cluster: &[PositionedGlyph]) -> Option<f32> {
    let (last, preceding) = cluster.split_last()?;
    for glyph in preceding {
        let advance = db.with_face_data(glyph.font, |data, index| {
            ttf_parser::Face::parse(data, index)
                .ok()?
                .glyph_hor_advance(glyph.id)
        })??;
        if advance != 0 {
            return Some(glyph.transform().ty);
        }
    }
    Some(last.transform().ty)
}

fn shape(tree: &usvgr::Tree, db: &Database, unit: Unit) -> Option<Vec<Part>> {
    let text = single_text(tree.root())?;
    let mut parts = Vec::new();
    let mut run: Option<Run> = None;
    let mut space = false;
    let mut line = 0;
    let mut word = 0;
    for span in text.layouted() {
        if span.visibility != usvgr::Visibility::Visible
            || span.underline.is_some()
            || span.overline.is_some()
            || span.line_through.is_some()
        {
            return None;
        }
        let mut glyphs = span.positioned_glyphs.as_slice();
        while !glyphs.is_empty() {
            let (label, cluster) = take_cluster(&mut glyphs)?;
            if label.trim().is_empty() {
                space = true;
                continue;
            }
            let y = cluster_baseline(db, cluster)?;
            if let Some(current) = &run {
                let next_line = (current.baseline - y).abs() > 0.5;
                if next_line {
                    line += 1;
                }
                if next_line || space {
                    word += 1;
                }
                if next_line || (space && unit == Unit::Word) || unit == Unit::Letter {
                    parts.push(run.take()?.finish()?);
                } else if space {
                    run.as_mut()?.text.push(' ');
                }
            }
            let current = run.get_or_insert_with(|| Run {
                line,
                word,
                baseline: y,
                text: String::new(),
                outline: PathBuilder::new(),
            });
            current.text.push_str(label);
            for glyph in cluster {
                if glyph.id.0 == 0 {
                    return None;
                }
                current.outline.push_path(&glyph_path(db, span, glyph)?);
            }
            space = false;
        }
    }
    parts.push(run?.finish()?);
    Some(parts)
}
