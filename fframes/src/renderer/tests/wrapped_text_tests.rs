use crate::*;

struct StyledText;

impl Video for StyledText {
    const WIDTH: usize = 256;
    const HEIGHT: usize = 80;
    const FPS: usize = 10;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(4)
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
        if frame.index == 3 {
            opts.font.style = FontStyle::Normal;
            opts.font.stretch = FontStretch::Normal;
        }
        let label = match frame.index {
            1 => opts.create_text_svgr(svgr!(<tspan>"Glyph"</tspan>)),
            2 => svgr!(
                <text x="12" y="52" font-family="Instrument Serif" font-size="42" font-weight="400"
                      font-style="italic" font-stretch="semi-condensed" fill="#fff" opacity="0.5">
                    "Glyph"
                </text>
            ),
            _ => frame.text_break_lines(ctx, "Glyph", opts).unwrap(),
        };
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="256" height="80">
                <g font-style="oblique" font-stretch="expanded">{label}</g>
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
fn wrapped_and_custom_text_use_the_requested_face_and_opacity() {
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
    // With only one registered face a fallback can hide the wrong request.
    // Inspect the parsed span as well as the rendered ink.
    let [wrapped, custom, reference] = [0, 1, 2].map(|index| {
        let tree = preview.svg_tree(index).unwrap();
        let font = first_font(tree.root()).unwrap();
        assert_eq!(font.style(), usvgr::FontStyle::Italic);
        assert_eq!(font.stretch(), usvgr::FontStretch::SemiCondensed);
        preview.render(index, &mut renderer).unwrap().pixels
    });
    let alpha = reference.chunks_exact(4).map(|px| px[3]).max().unwrap();
    assert!((127..=128).contains(&alpha));
    assert!(wrapped == reference, "unexpected wrapped text pixels");
    assert!(custom == reference, "unexpected custom text pixels");

    let tree = preview.svg_tree(3).unwrap();
    let font = first_font(tree.root()).unwrap();
    assert_eq!(font.style(), usvgr::FontStyle::Normal);
    assert_eq!(font.stretch(), usvgr::FontStretch::Normal);
}
