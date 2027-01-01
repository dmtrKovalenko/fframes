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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, CpuFrameRenderer, FrameRenderer, TimelineScene};
    use std::sync::LazyLock;

    const LEFT: &str = r#"<text x="10" y="45">one two</text>"#;
    const RIGHT: &str = r#"<text x="82" y="45">three</text>"#;
    const PANEL: &str = r#"<rect width="400" height="100" rx="8" fill="white"/>"#;

    fn tree(body: &str) -> Tree {
        static FONTS: LazyLock<usvgr::fontdb::Database> = LazyLock::new(|| {
            let mut db = usvgr::fontdb::Database::new();
            db.load_font_file(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../cargo-fframes/templates/DMSans-Medium.ttf"
            ))
            .unwrap();
            db.load_font_file(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../examples/fframes-intro/media/IBMPlexMono-Medium.ttf"
            ))
            .unwrap();
            db
        });
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="800" height="200" viewBox="0 0 400 100" font-family="DM Sans" font-size="32">{body}</svg>"#
        );
        Tree::from_str(&svg, &usvgr::Options::default(), &FONTS).unwrap()
    }

    fn hits(body: &str) -> Vec<Hit> {
        scan(&tree(body), 400, 100)
    }

    #[test]
    fn the_cli_checks_every_frame_once_and_only_warns_on_request() {
        use crate::{
            AudioMap, Duration, DynamicMediaProvider, FFramesContext, Frame, RawFontData,
            RenderOptions, Svgr, Video, cli,
        };
        use clap::Parser;
        use std::process::ExitCode;
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };

        struct Labels(AtomicUsize);
        impl Video for Labels {
            const FPS: usize = 30;
            const WIDTH: usize = 400;
            const HEIGHT: usize = 100;
            fn duration(&self) -> Duration<'_> {
                Duration::Frames(30)
            }
            fn audio(&self) -> AudioMap<'_> {
                AudioMap::none()
            }
            fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
                self.0.fetch_add(1, Ordering::Relaxed);
                crate::svgr!(
                    <svg xmlns="http://www.w3.org/2000/svg" width="400" height="100" font-family="DM Sans" font-size="32">
                        <text x="10" y="45">"one two"</text>
                        <text x="82" y="45">"three"</text>
                    </svg>
                )
            }
        }

        let media = DynamicMediaProvider::default().with_font(RawFontData {
            file_name: "DMSans-Medium.ttf".into(),
            data: Arc::new(include_bytes!(
                "../../../../cargo-fframes/templates/DMSans-Medium.ttf"
            )),
        });
        let run = |args: &[&str]| {
            let video = Labels(AtomicUsize::new(0));
            let options = RenderOptions {
                media: Some(&media),
                default_font: "DM Sans",
                ..Default::default()
            };
            let args = cli::Cli::<cli::NoArgs>::try_parse_from(
                ["video", "inspect", "--fail-on", "warning"]
                    .into_iter()
                    .chain(args.iter().copied()),
            )
            .unwrap();
            let status = cli::new(&video, options).args(args).run();
            (status, video.0.load(Ordering::Relaxed))
        };
        assert_eq!(run(&[]), (ExitCode::SUCCESS, 6));
        assert_eq!(run(&["--all-frames"]), (ExitCode::SUCCESS, 30));
        assert_eq!(run(&["--text-overlap", "0..5"]), (ExitCode::SUCCESS, 5));
        assert_eq!(run(&["--text-overlap", "0..6"]), (ExitCode::from(2), 6));
    }

    #[test]
    fn checks_ink_and_paint_order_including_partial_covers() {
        let pair = format!("{LEFT}{RIGHT}");
        assert_eq!(hits(&pair).len(), 1);
        assert_eq!(hits(&format!("{PANEL}{pair}")).len(), 1);
        assert!(hits(&format!("{LEFT}{PANEL}{RIGHT}")).is_empty());
        assert!(hits(&format!("{pair}{PANEL}")).is_empty());
        // Two panels hide the collision, neither covers either label completely.
        let covers =
            r#"<rect x="80" width="20" height="60"/><rect x="100" width="40" height="60"/>"#;
        assert!(hits(&format!("{pair}{covers}")).is_empty());
        // A horizontal path has a zero-height fill box. Its stroke covers one row only.
        let rule = r#"<path d="M0 35H400" stroke="white"/>"#;
        assert_eq!(hits(&format!("{pair}{rule}")).len(), 1);
        let hole = r#"<path fill-rule="evenodd" d="M0 0H400V100H0Z M80 10H140V60H80Z"/>"#;
        assert_eq!(hits(&format!("{pair}{hole}")).len(), 1);
        let slit = r#"<path fill-rule="evenodd" d="M0 0H400V100H0Z M116 10H117V60H116Z"/>"#;
        assert!(hits(&format!("{pair}{slit}")).is_empty());
        let clear = r#"<path d="M0 35H400" stroke="white" stroke-width="80" stroke-opacity="0"/>"#;
        assert_eq!(hits(&format!("{pair}{clear}")).len(), 1);
        let faint = r#"<g opacity="0.1"><rect width="400" height="100"/></g>"#;
        assert_eq!(hits(&format!("{pair}{faint}")).len(), 1);
        assert!(hits(&format!("{pair}{faint}{faint}{faint}")).is_empty());
        let border = r#"<g opacity="0.9" style="mix-blend-mode:difference">
            <rect width="4" height="100"/><rect x="396" width="4" height="100"/></g>"#;
        assert_eq!(hits(&format!("{pair}{border}")).len(), 1);
        let nested = format!(
            r#"<g transform="translate(200 0)">{pair}</g>
            <g opacity="0.9"><g opacity="0.9"><g opacity="0.9">{PANEL}</g></g></g>"#
        );
        assert!(hits(&nested).is_empty());
        let pattern = r#"<pattern id="p" patternUnits="userSpaceOnUse" width="30" height="30">
            <rect width="30" height="30"/></pattern>
            <rect width="400" height="100" fill="url(#p)"/>"#;
        assert!(hits(&format!("{pair}{pattern}")).is_empty());
    }

    #[test]
    fn an_offset_filter_can_hide_a_collision_from_outside_the_crop() {
        let filter = r##"<filter id="offset" filterUnits="userSpaceOnUse" x="0" y="0" width="400" height="100">
            <feOffset dx="-180" dy="0"/></filter>
            <g filter="url(#offset)"><rect x="260" width="80" height="80" fill="#ffffff"/></g>"##;
        let body = format!("{LEFT}{RIGHT}{filter}");
        let frame = CpuFrameRenderer::default()
            .render_tree(&tree(&body), Color::TRANSPARENT, 400, 100)
            .unwrap();
        let (x, y) = hits(&format!("{LEFT}{RIGHT}"))[0].pixel;
        let i = (y * 400 + x) as usize * 4;
        assert_eq!(frame.pixels[i..i + 4], [255, 255, 255, 255]);
        assert!(hits(&body).is_empty());
    }

    #[test]
    fn unrelated_text_appearing_does_not_interrupt_a_hold() {
        let timeline = TimelineIndex::new(30, 100, None);
        let mut overlaps = Overlaps::default();
        let pair = format!("{LEFT}{RIGHT}");
        let extra = format!(r#"<text x="240" y="90">one two</text>{pair}"#);
        for frame in 0..6 {
            check(
                &mut overlaps,
                &timeline,
                frame,
                if frame % 2 == 0 { &extra } else { &pair },
            );
        }
        assert_eq!(overlaps.findings.len(), 1);
    }

    #[test]
    fn changing_paint_order_keeps_the_hold_but_covers_and_new_ids_break_it() {
        let timeline = TimelineIndex::new(30, 100, None);
        let mut visible = Overlaps::default();
        let mut covered = Overlaps::default();
        let mut replaced = Overlaps::default();
        for frame in 0..7 {
            let (a, b) = if frame % 2 == 0 {
                (LEFT, RIGHT)
            } else {
                (RIGHT, LEFT)
            };
            let pair = format!("{a}{b}");
            check(&mut visible, &timeline, frame, &pair);
            let panel = if frame == 3 { PANEL } else { "" };
            check(&mut covered, &timeline, frame, &format!("{a}{panel}{b}"));
            let id = if frame < 3 { "first" } else { "other" };
            let new_left = LEFT.replace("<text ", &format!(r#"<text id="{id}" "#));
            check(
                &mut replaced,
                &timeline,
                frame,
                &format!("{new_left}{RIGHT}"),
            );
        }
        assert_eq!(visible.findings.len(), 1);
        let f = &visible.findings[0];
        assert_eq!((f.first_frame, f.last_frame, f.frames), (0, 6, 7));
        assert!(covered.findings.is_empty());
        assert!(replaced.findings.is_empty());
    }

    #[test]
    fn a_new_copy_cannot_take_an_existing_pairs_hold() {
        let timeline = TimelineIndex::new(30, 100, None);
        let mut overlaps = Overlaps::default();
        let near = format!("{LEFT}{RIGHT}");
        let far = format!(r#"<g transform="translate(200 0)">{near}</g>"#);
        let both = format!("{near}{far}");
        for frame in 0..9 {
            check(
                &mut overlaps,
                &timeline,
                frame,
                if frame < 3 { &far } else { &both },
            );
        }
        assert_eq!(overlaps.findings.len(), 2);
        for (f, body, first) in [
            (&overlaps.findings[0], &far, 0),
            (&overlaps.findings[1], &near, 3),
        ] {
            let (x, y) = hits(body)[0].pixel;
            assert!(f.message.contains(&format!("{x},{y}")));
            assert_eq!(
                (f.first_frame, f.last_frame, f.frames),
                (first, 8, 9 - first)
            );
        }
    }

    #[test]
    fn skips_intentional_or_invisible_contacts() {
        for body in [
            // The dense wall in fframes-intro's ScaleScene, shifted by whole pixels.
            // The descender and zero share four solid pixels, all on one row.
            r#"<g font-family="IBM Plex Mono" font-weight="500" font-size="13">
                <text x="81.6129" y="56.3889">gp</text>
                <text x="81.6129" y="66.6666">0x</text></g>"#,
            r#"<text x="10" y="40">gp</text><text x="10" y="69">HH</text>"#,
            r#"<text x="10" y="40">f</text><text x="19" y="40">frames</text>"#,
            r#"<text x="10" y="40">Title</text><text x="12" y="42">Title</text>"#,
            r#"<text x="10" y="40" opacity="0.3">code</text><text x="10" y="40">Title</text>"#,
            r#"<text x="10" y="40" visibility="hidden">code</text><text x="10" y="40">Title</text>"#,
            r#"<text x="10" y="40" fill-opacity="0">code</text><text x="10" y="40">Title</text>"#,
            r#"<text x="410" y="40">code</text><text x="410" y="40">Title</text>"#,
        ] {
            assert!(hits(body).is_empty(), "{body}");
        }
    }

    #[test]
    fn reported_pixel_is_painted_in_both_full_frame_renders() {
        let transformed = |body: &str| {
            tree(&format!(
                r#"<g transform="translate(40 8)"><g transform="scale(1.25)">{body}</g></g>"#
            ))
        };
        let result = scan(&transformed(&format!("{LEFT}{RIGHT}")), 1200, 300);
        assert_eq!(result.len(), 1);
        let (x, y) = result[0].pixel;
        for label in [LEFT, RIGHT] {
            let frame = CpuFrameRenderer::default()
                .render_tree(&transformed(label), Color::TRANSPARENT, 1200, 300)
                .unwrap();
            assert!(frame.pixels[((y * 1200 + x) as usize) * 4 + 3] >= 192);
        }
    }

    #[test]
    fn large_labels_can_collide_beyond_the_first_tile() {
        let left = r#"<text x="5" y="45">MMMMMMMMMMMM</text>"#;
        let right = r#"<text x="5" y="45">HHHHHHHHHHHHHHHH</text>"#;
        let result = hits(&format!(r#"{left}{right}<rect width="290" height="100"/>"#));
        assert_eq!(result.len(), 1);
        let (x, y) = result[0].pixel;
        assert!(x >= 290);
        for label in [left, right] {
            let frame = CpuFrameRenderer::default()
                .render_tree(&tree(label), Color::TRANSPARENT, 400, 100)
                .unwrap();
            assert!(frame.pixels[((y * 400 + x) as usize) * 4 + 3] >= 192);
        }
    }

    fn check(overlaps: &mut Overlaps, timeline: &TimelineIndex, frame: usize, body: &str) {
        let report = FrameReport {
            frame,
            seconds: timeline.frame_to_seconds(frame),
            scenes: timeline.scenes_at(frame).map(|s| s.name.clone()).collect(),
            diagnostics: vec![],
        };
        overlaps.check(timeline, &report, hits(body));
    }

    #[test]
    fn counts_displayed_frames_and_keeps_the_first_location() {
        for (fps, needed) in [(24, 5), (30, 6), (60, 12)] {
            let timeline = TimelineIndex::new(fps, 100, None);
            let mut overlaps = Overlaps::default();
            let pair = format!("{LEFT}{RIGHT}");
            let (x, y) = hits(&pair)[0].pixel;
            check(&mut overlaps, &timeline, 10, &pair);
            for n in 1..needed + 2 {
                assert_eq!(overlaps.findings.len(), usize::from(n >= needed));
                let shifted = format!(r#"<g transform="translate(1 0)">{pair}</g>"#);
                check(&mut overlaps, &timeline, 10 + n, &shifted);
            }
            let f = &overlaps.findings[0];
            assert_eq!(
                (f.first_frame, f.last_frame, f.frames),
                (10, 11 + needed, needed + 2)
            );
            assert!(f.message.contains(&format!("{x},{y}")));
            assert!(f.message.contains("one two") && f.message.contains("three"));
            assert_eq!(f.severity, Severity::Warning);
        }
    }

    #[test]
    fn cuts_gaps_and_slow_motion_break_a_hold() {
        let mut timeline = TimelineIndex::new(30, 100, None);
        for (index, frames) in [0..3, 3..100].into_iter().enumerate() {
            timeline.scenes.push(TimelineScene {
                index,
                name: "Intro".into(),
                full_name: "Intro".into(),
                frames,
            });
        }
        let pair = format!("{LEFT}{RIGHT}");
        let mut overlaps = Overlaps::default();
        for frame in [0, 1, 2, 3, 4, 5, 7, 8, 9] {
            check(&mut overlaps, &timeline, frame, &pair);
        }
        check(&mut overlaps, &timeline, 10, "");
        for frame in 11..30 {
            let moving = format!(
                r#"<g transform="translate({} 0)">{pair}</g>"#,
                (frame - 11) as f32 * 0.5
            );
            check(&mut overlaps, &timeline, frame, &moving);
        }
        assert!(overlaps.findings.is_empty());
    }

    #[test]
    fn anonymous_copies_and_separate_runs_stay_distinct() {
        let timeline = TimelineIndex::new(30, 100, None);
        let mut overlaps = Overlaps::default();
        let pair = format!(r#"{LEFT}{RIGHT}<g transform="translate(200 0)">{LEFT}{RIGHT}</g>"#);
        for frame in 0..13 {
            check(
                &mut overlaps,
                &timeline,
                frame,
                if frame == 6 { "" } else { &pair },
            );
        }
        let spans: Vec<_> = overlaps
            .findings
            .iter()
            .map(|f| (f.first_frame, f.last_frame, f.frames))
            .collect();
        assert_eq!(spans, [(0, 5, 6), (0, 5, 6), (7, 12, 6), (7, 12, 6)]);
        assert_ne!(overlaps.findings[0].message, overlaps.findings[1].message);
    }
}
