//! Optional check for sustained collisions of distinct text elements. Bounds only
//! choose where to look. The CPU renderer tells us which pixels are actually painted.
use super::{Finding, FrameReport, Severity};
use crate::TimelineIndex;
use std::collections::HashMap;
use svgr::tiny_skia::{IntRect, Paint, Pixmap, Rect, Transform};
use usvgr::{Group, Node, Tree};

/// Bound scratch space even for a full-screen title.
const TILE: i32 = 256;

#[derive(Clone, PartialEq, Eq, Hash)]
struct Label {
    id: String,
    text: String,
}

struct Layer<'a> {
    node: &'a Node,
    parent: Transform,
    bounds: Rect,
    label: Option<Label>,
}

pub(super) struct Hit {
    pair: [Label; 2],
    bounds: [Rect; 2],
    pixel: (i32, i32),
}

// Flattened text includes decorations and sometimes images. Stick to ordinary,
// opaque glyphs so these never trigger a collision.
fn plain(text: &usvgr::Text) -> bool {
    text.layouted().iter().all(|span| {
        span.underline.is_none() && span.overline.is_none() && span.line_through.is_none()
    }) && text.flattened().children().iter().all(|child| {
        matches!(child, Node::Path(path)
            if path.visibility() == usvgr::Visibility::Visible
            && path.stroke().is_none()
            && path.fill().is_some_and(|fill| fill.opacity() == usvgr::Opacity::ONE
                && matches!(fill.paint(), usvgr::Paint::Color(_))))
    })
}

// A filter can move paint in from outside the crop. Rendering a pattern can
// allocate its whole source for each tile. Only measure covers we can draw locally.
fn local_paint(node: &Node) -> bool {
    match node {
        Node::Group(group) => {
            group.filters().is_empty()
                && group.mask().is_none()
                && group.clip_path().is_none()
                && group.children().iter().all(local_paint)
        }
        // Larger images can require a full downsample for each tile. Small images
        // include transparent placeholders for content only a GPU backend draws.
        Node::Image(image) => matches!(image.kind(), usvgr::ImageKind::DATA(data)
            if data.width <= TILE as u32 && data.height <= TILE as u32),
        Node::Text(text) => text.flattened().children().iter().all(local_paint),
        Node::Path(path) => {
            path.visibility() != usvgr::Visibility::Visible
                || !(path
                    .fill()
                    .is_some_and(|fill| matches!(fill.paint(), usvgr::Paint::Pattern(_)))
                    || path
                        .stroke()
                        .is_some_and(|stroke| matches!(stroke.paint(), usvgr::Paint::Pattern(_))))
        }
        Node::FastShape(_) => false,
    }
}

// Keep the paint order. An isolated group applies opacity, clips or effects to its
// children together. Treat it as a potential cover, never as separate labels.
fn layers<'a>(group: &'a Group, root: Transform, out: &mut Vec<Layer<'a>>) {
    for node in group.children() {
        let label = match node {
            Node::Group(child) if !child.should_isolate() => {
                layers(child, root, out);
                continue;
            }
            Node::Group(child) if child.opacity().get() == 0. => continue,
            Node::Image(image) if image.visibility() != usvgr::Visibility::Visible => continue,
            Node::Path(path) if path.visibility() != usvgr::Visibility::Visible => continue,
            Node::Text(text) => plain(text).then(|| Label {
                id: text.id().to_owned(),
                text: text.chunks().iter().map(usvgr::TextChunk::text).collect(),
            }),
            _ => None,
        };
        let bounds = match node {
            Node::Group(g) => g.abs_layer_bounding_box().to_rect(),
            _ => node.abs_stroke_bounding_box(),
        };
        if let Some(bounds) = bounds.transform(root) {
            out.push(Layer {
                node,
                parent: root.pre_concat(group.abs_transform()),
                bounds,
                label,
            });
        }
    }
}

impl Layer<'_> {
    fn draw(&self, tile: IntRect, pixels: &mut Pixmap, pool: &svgr::PixmapPool) -> Option<()> {
        // render_node translates the layer to the origin. Undo that translation
        // so that every layer paints into the same crop in video coordinates.
        let bounds = self.node.abs_layer_bounding_box()?;
        let transform = Transform::from_translate(-tile.x() as f32, -tile.y() as f32)
            .pre_concat(self.parent)
            .pre_translate(bounds.x(), bounds.y());
        // Nonlocal effects are excluded by local_paint. Match CpuFrameRenderer's
        // viewport so nested isolated layers stay inside this tile.
        let ctx = svgr::Context::new_from_pixmap_unsafe(pixels);
        svgr::render_node(
            self.node,
            transform,
            &mut pixels.as_mut(),
            &mut svgr::SvgrCache::none(),
            pool,
            &ctx,
        )
    }

    fn cover(&self, tile: IntRect, pixels: &mut Pixmap, pool: &svgr::PixmapPool) {
        if local_paint(self.node) && self.draw(tile, pixels, pool).is_some() {
            return;
        }
        // A conservative upper bound on opacity for uncertain covers and paths
        // without a renderable layer box (e.g. horizontal strokes).
        let alpha = match self.node {
            Node::Group(group) => group.opacity().to_u8(),
            Node::Path(path) => {
                let stroke = path.stroke().map_or(0, |s| s.opacity().to_u8());
                if path.data().bounds().is_empty() {
                    stroke
                } else {
                    stroke.saturating_add(path.fill().map_or(0, |f| f.opacity().to_u8()))
                }
            }
            _ => 255,
        };
        let mut paint = Paint::default();
        paint.set_color_rgba8(0, 0, 0, alpha);
        pixels.fill_rect(
            self.bounds,
            &paint,
            Transform::from_translate(-tile.x() as f32, -tile.y() as f32),
            None,
        );
    }
}

/// Return a shared pixel if there is substantial contact. A graze between two
/// letters should not count. Scale the minimum with the smaller label's height.
fn shared_ink(
    layers: &[Layer<'_>],
    lower: usize,
    upper: usize,
    area: IntRect,
) -> Option<(i32, i32)> {
    let a = &layers[lower];
    let b = &layers[upper];
    let height = a.bounds.height().min(b.bounds.height());
    let minimum = (0.02 * height * height).ceil().max(4.) as usize;
    if area.width() < 2
        || area.height() < 2
        || (area.width() as usize).saturating_mul(area.height() as usize) < minimum
    {
        return None;
    }

    let pool = svgr::PixmapPool::new();
    let mut count = 0;
    let mut first = None;
    let (mut wide, mut tall) = (false, false);
    for y in (area.top()..area.bottom()).step_by(TILE as usize) {
        for x in (area.left()..area.right()).step_by(TILE as usize) {
            let tile = IntRect::from_ltrb(
                x,
                y,
                x.saturating_add(TILE).min(area.right()),
                y.saturating_add(TILE).min(area.bottom()),
            )?;
            let mut left = Pixmap::new(tile.width(), tile.height())?;
            let mut right = Pixmap::new(tile.width(), tile.height())?;
            a.draw(tile, &mut left, &pool)?;
            b.draw(tile, &mut right, &pool)?;
            // Ignore antialiased edges. At least three quarters of each pixel
            // must be ink from both labels, and less than a quarter covered.
            let mut common: Vec<_> = left
                .pixels()
                .iter()
                .zip(right.pixels())
                .enumerate()
                .filter_map(|(i, (a, b))| (a.alpha() >= 192 && b.alpha() >= 192).then_some(i))
                .collect();
            if common.is_empty() {
                continue;
            }
            let mut cover = Pixmap::new(tile.width(), tile.height())?;
            // Paint everything between the labels and above them. Even a rounded
            // panel or several partial covers can hide the shared pixels.
            for layer in layers[lower + 1..upper].iter().chain(&layers[upper + 1..]) {
                if layer.bounds.intersect(&tile.to_rect()).is_none() {
                    continue;
                }
                layer.cover(tile, &mut cover, &pool);
                common.retain(|&i| cover.pixels()[i].alpha() < 64);
                if common.is_empty() {
                    break;
                }
            }
            for i in common {
                let px = x + i as i32 % tile.width() as i32;
                let py = y + i as i32 / tile.width() as i32;
                let (first_x, first_y) = *first.get_or_insert((px, py));
                // One row or column of contact is common in dense lettering.
                wide |= px != first_x;
                tall |= py != first_y;
                count += 1;
                if count >= minimum && wide && tall {
                    return first;
                }
            }
        }
    }
    None
}

pub(super) fn scan(tree: &Tree, width: u32, height: u32) -> Vec<Hit> {
    let root = super::super::fit_transform(tree, width, height)
        .pre_concat(tree.view_box().to_transform(tree.size()));
    let mut paint = Vec::new();
    layers(tree.root(), root, &mut paint);
    let mut labels: Vec<_> = paint
        .iter()
        .enumerate()
        .filter_map(|(i, layer)| layer.label.as_ref().map(|label| (i, layer.bounds, label)))
        .collect();
    labels.sort_by(|a, b| a.1.left().total_cmp(&b.1.left()));
    let Some(canvas) = Rect::from_xywh(0., 0., width as f32, height as f32) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for (index, &(i, a, label)) in labels.iter().enumerate() {
        for &(j, b, other) in &labels[index + 1..] {
            if b.left() >= a.right() {
                break;
            }
            // Copies of the same words often form a shadow or an outline.
            if label.text != other.text
                && let Some(area) = a
                    .intersect(&b)
                    .and_then(|r| r.intersect(&canvas))
                    .and_then(|r| r.round_out())
                && let Some(pixel) = shared_ink(&paint, i.min(j), i.max(j), area)
            {
                // Paint order only matters for visibility. The words are different,
                // so they give us a stable order even if the layers trade places.
                let (pair, bounds) = if label.text < other.text {
                    ([label.clone(), other.clone()], [a, b])
                } else {
                    ([other.clone(), label.clone()], [b, a])
                };
                hits.push(Hit {
                    pair,
                    bounds,
                    pixel,
                });
            }
        }
    }
    hits
}

struct Hold {
    bounds: [Rect; 2],
    pixel: (i32, i32),
    first: usize,
    finding: Option<usize>,
}

#[derive(Default)]
pub(super) struct Overlaps {
    held: HashMap<[Label; 2], Vec<Hold>>,
    last_frame: Option<usize>,
    pub(super) findings: Vec<Finding>,
}

fn drift(a: Rect, b: Rect) -> f32 {
    (a.left() - b.left())
        .abs()
        .max((a.right() - b.right()).abs())
        .max((a.top() - b.top()).abs())
        .max((a.bottom() - b.bottom()).abs())
}

// Copies can appear anywhere in the paint order. Match the closest pair of
// starting boxes, preferring the older hold on a tie. Each match is used once.
fn take_hold(holds: &mut Vec<Hold>, bounds: [Rect; 2]) -> Option<Hold> {
    let (index, _, _) = holds
        .iter()
        .enumerate()
        .map(|(index, old)| {
            let distance = drift(old.bounds[0], bounds[0]).max(drift(old.bounds[1], bounds[1]));
            (index, distance, old.first)
        })
        .filter(|&(_, distance, _)| distance <= 1.)
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2)))?;
    Some(holds.remove(index))
}

impl Overlaps {
    pub(super) fn check(&mut self, timeline: &TimelineIndex, report: &FrameReport, hits: Vec<Hit>) {
        let frame = report.frame;
        let mut previous = std::mem::take(&mut self.held);
        if self.last_frame != frame.checked_sub(1)
            || timeline
                .scenes
                .iter()
                .any(|s| s.frames.start == frame || s.frames.end == frame)
        {
            previous.clear();
        }
        self.last_frame = Some(frame);
        for Hit {
            pair,
            bounds,
            pixel,
        } in hits
        {
            // Compare both labels against the *first* frame. Comparing adjacent
            // frames alone lets a slow scroll masquerade as a stationary caption.
            let mut hold = previous
                .get_mut(&pair)
                .and_then(|holds| take_hold(holds, bounds))
                .unwrap_or(Hold {
                    bounds,
                    pixel,
                    first: frame,
                    finding: None,
                });
            // Count the last displayed frame too. At 30 fps six frames last 0.2s.
            let frames = frame - hold.first + 1;
            if frames >= timeline.fps.div_ceil(5) {
                let index = hold.finding.get_or_insert_with(|| {
                    let (x, y) = hold.pixel;
                    let index = self.findings.len();
                    self.findings.push(Finding {
                        severity: Severity::Warning,
                        key: String::new(),
                        message: format!(
                            "text overlap at {x},{y} between {:?} and {:?}",
                            pair[0].text, pair[1].text
                        ),
                        first_frame: hold.first,
                        last_frame: frame,
                        first_seconds: timeline.frame_to_seconds(hold.first),
                        last_seconds: report.seconds,
                        frames,
                        scenes: report.scenes.clone(),
                    });
                    index
                });
                let finding = &mut self.findings[*index];
                finding.last_frame = frame;
                finding.last_seconds = report.seconds;
                finding.frames = frames;
            }
            self.held.entry(pair).or_default().push(hold);
        }
    }
}
