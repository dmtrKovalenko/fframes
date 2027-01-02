use crate::*;

struct StyledText;

impl Video for StyledText {
    const WIDTH: usize = 256;
    const HEIGHT: usize = 80;
    const FPS: usize = 10;

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(3)
    }

    fn render_frame<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let mut opts = BreakLinesOpts {
            font: FontQuery {
                family: "Instrument Serif",
                size: 42,
                weight: 400,
                style: FontStyle::Italic,
                stretch: FontStretch::SemiCondensed,
            },
            width: 230,
            x: 12,
            y: 52,
            fill: "#fff",
            opacity: 0.5,
            ..Default::default()
        };
        if frame.index == 2 {
            opts.font.style = FontStyle::Normal;
            opts.font.stretch = FontStretch::Normal;
        }
        let label = if frame.index == 1 {
            opts.create_text_svgr(svgr!(<tspan>"Glyph"</tspan>))
        } else {
            frame.text_break_lines(ctx, "Glyph", opts).unwrap()
        };
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="256" height="80">
                <g font-style="oblique">{label}</g>
            </svg>
        )
    }
}

fn first_font(group: &usvgr::Group) -> Option<&usvgr::Font> {
    group.children().iter().find_map(|node| match node {
        usvgr::Node::Text(text) => Some(text.chunks().first()?.spans().first()?.font()),
        usvgr::Node::Group(child) => first_font(child),
        _ => None,
    })
}

#[test]
fn wrapped_text_is_drawn_with_the_face_it_was_measured_with() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/fframes-intro/media/InstrumentSerif-Italic.ttf"
    );
    let media = DynamicMediaProvider::default().with_font(RawFontData {
        file_name: "InstrumentSerif-Italic.ttf".into(),
        data: std::sync::Arc::new(std::fs::read(path).unwrap()),
    });
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let mut preview = Previewer::new(&StyledText, &options).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    for frame in [0, 1] {
        let tree = preview.svg_tree(frame).unwrap();
        let font = first_font(tree.root()).unwrap();
        assert_eq!(font.style(), usvgr::FontStyle::Italic);
        assert_eq!(font.stretch(), usvgr::FontStretch::SemiCondensed);
    }
    let wrapped = preview.render(0, &mut renderer).unwrap();
    let custom = preview.render(1, &mut renderer).unwrap();
    assert!(wrapped.pixels == custom.pixels, "the opacity differs");

    // A normal font keeps what the text inherits.
    let tree = preview.svg_tree(2).unwrap();
    let font = first_font(tree.root()).unwrap();
    assert_eq!(font.style(), usvgr::FontStyle::Oblique);
}

struct StackedText;

impl Video for StackedText {
    const WIDTH: usize = 40;
    const HEIGHT: usize = 64;
    const FPS: usize = 1;

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(2)
    }

    fn render_frame<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        // One word per line with a 17.6 px advance.
        let mut opts = BreakLinesOpts {
            font: FontQuery {
                family: "DM Sans",
                size: 16,
                ..Default::default()
            },
            width: 32,
            line_height: 1.1,
            x: 4,
            y: 16_usize,
            fill: "white",
            ..Default::default()
        };
        let text = if frame.index == 0 {
            frame.text_break_lines(ctx, "On my way", opts).unwrap()
        } else {
            let first = frame
                .text_break_lines_structure(ctx, "On my", opts)
                .unwrap();
            let top = first.as_svgr(opts);
            opts.y += first.occupied_height();
            let last = frame.text_break_lines(ctx, "way", opts).unwrap();
            svgr!(<g>{top}{last}</g>)
        };
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="40" height="64">{text}</svg>)
    }
}

#[test]
fn stacking_after_wrapped_text_keeps_the_next_baseline() {
    let folder = MediaDirectory::read_folder(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/hello-world/media"
    ))
    .unwrap();
    let media = folder.process_media_source().unwrap();
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let mut preview = Previewer::new(&StackedText, &options).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    let paragraph = preview.render(0, &mut renderer).unwrap();
    let stacked = preview.render(1, &mut renderer).unwrap();
    assert!(stacked.pixels == paragraph.pixels);
}
