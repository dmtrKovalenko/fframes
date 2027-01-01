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

struct StackedText {
    line_height: f32,
}

impl Video for StackedText {
    const WIDTH: usize = 32;
    const HEIGHT: usize = 432;
    const FPS: usize = 1;

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(2)
    }

    fn render_frame<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let opts = BreakLinesOpts {
            font: FontQuery {
                family: "DM Sans",
                size: 16,
                ..Default::default()
            },
            width: 16,
            line_height: self.line_height,
            x: 4,
            y: 16_usize,
            fill: "white",
            ..Default::default()
        };
        // One H fits per line. Compare a continuous paragraph with two stacked blocks.
        let text = ["H"; 20].join(" ");
        let paragraph = if frame.index == 0 {
            let full = format!("{text} H");
            frame.text_break_lines(ctx, &full, opts).unwrap()
        } else {
            let first = frame.text_break_lines_structure(ctx, &text, opts).unwrap();
            let mut next = opts;
            next.y += first.occupied_height();
            let last = frame.text_break_lines(ctx, "H", next).unwrap();
            svgr!(<g>{first.as_svgr(opts)}{last}</g>)
        };
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="32" height="432">
                {paragraph}
            </svg>
        )
    }
}

#[test]
fn stacking_after_wrapped_text_keeps_the_next_baseline() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/hello-world/media/DMSans-Medium.ttf"
    );
    let media = DynamicMediaProvider::default().with_font(RawFontData {
        file_name: "DMSans-Medium.ttf".into(),
        data: std::sync::Arc::new(std::fs::read(path).unwrap()),
    });
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let mut renderer = CpuFrameRenderer::default();
    // The twenty-first baseline is 16 + 20 * 17.6 or 16 + 20 * 20.
    for (line_height, baseline) in [(1.1, 368.0), (1.25, 416.0)] {
        let video = StackedText { line_height };
        let mut preview = Previewer::new(&video, &options).unwrap();
        for scale in [1.0, 1.25, 1.5] {
            preview.set_scale(scale);
            let reference = preview.render(0, &mut renderer).unwrap().into_image();
            let stacked = preview.render(1, &mut renderer).unwrap().into_image();
            // In DM Sans the H ends exactly at the baseline.
            let bottom = reference
                .enumerate_pixels()
                .filter(|(_, _, pixel)| pixel[0] != 0)
                .map(|(_, y, _)| y + 1)
                .max();
            assert_eq!(bottom, Some((baseline * scale) as u32));
            assert!(stacked == reference, "{line_height} at {scale}x");
        }
    }
}
