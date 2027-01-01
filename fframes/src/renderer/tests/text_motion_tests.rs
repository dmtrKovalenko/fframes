use crate::renderer::renderer_font_source::RendererFontSource;
use crate::{FFramesContext, FFramesMode, TimeBase, VideoSize, svgr};

const MEDIA_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../examples/hello-world/media");

fn text_context(fonts: &RendererFontSource) -> FFramesContext<'_, '_> {
    FFramesContext {
        time_base: TimeBase {
            fps: 30,
            sample_rate: 48_000,
        },
        current_video_size: VideoSize {
            width: 480,
            height: 200,
        },
        duration_in_frames: 30,
        mode: FFramesMode::Renderer,
        scenes: None,
        media_source: None,
        font_source: Some(fonts),
        abort_signal: None,
    }
}

#[test]
fn mapped_text_keeps_word_and_line_positions() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let title = svgr!(<text font-family="DM Sans" font-size="40">
        <tspan x="30" y="60">"AV two"</tspan>
        <tspan x="50" y="130">"Three"</tspan>
    </text>);
    let mut words = vec![];
    title.clone().map_words(&ctx, |word, content| {
        assert_eq!(word.index, words.len());
        assert_eq!(word.count, 3);
        assert!(word.width > 0. && word.height > 0.);
        assert!((word.y + word.baseline - [60., 130.][word.line_index]).abs() < 0.1);
        words.push((word.text.to_owned(), word.line_index, word.word_index));
        content
    });
    assert_eq!(
        words,
        [
            ("AV".into(), 0, 0),
            ("two".into(), 0, 1),
            ("Three".into(), 1, 2)
        ]
    );
    let mut lines = vec![];
    title.map_lines(&ctx, |line, content| {
        lines.push(line.text.to_owned());
        content
    });
    assert_eq!(lines, ["AV two", "Three"]);
}

#[test]
fn mapped_text_skips_unsupported_input_and_tracks_dynamic_text() {
    let mut fonts = RendererFontSource::new();
    let title = |s: &str| svgr!(<text font-family="DM Sans" font-size="48">{s.to_owned()}</text>);
    title("A").map_letters(&text_context(&fonts), |_, _| panic!("missing font"));
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    svgr!(<text font-family="DM Sans"><tspan fill="red">"A"</tspan></text>)
        .map_words(&ctx, |_, _| panic!("span paint"));
    svgr!(<g><text font-family="DM Sans">"A"</text></g>)
        .map_words(&ctx, |_, _| panic!("non-text root"));
    title("A\u{10fffd}").map_letters(&ctx, |_, _| panic!("missing glyph"));
    let mut clusters = Vec::new();
    title("x\u{301}b").map_letters(&ctx, |letter, content| {
        clusters.push(letter.text.to_owned());
        content
    });
    assert_eq!(clusters, ["x\u{301}", "b"]);
    for s in ["A", "A V", "Café", "A V", "Tea & <Ice>"] {
        let mut letters = String::new();
        title(s).map_letters(&ctx, |letter, content| {
            letters.push_str(letter.text);
            content
        });
        assert_eq!(letters, s.replace(' ', ""));
    }
}

#[cfg(feature = "cpu_renderer")]
#[test]
fn mapped_outlines_and_masks_match_anchored_text() {
    use crate::Svgr;

    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let render = |s| pixels(&fonts, s);
    let title = svgr!(<text x="240" y="90" transform="translate(5,12)" text-anchor="middle"
        font-family="DM Sans" font-size="52" fill="#dc3200">"AVATAR Rust"</text>);
    let original = render(title.clone());
    let first_word =
        title.clone().map_words(
            &ctx,
            |word, path| {
                if word.index == 0 { path } else { Svgr::empty() }
            },
        );
    let partial = render(first_word);
    assert!(partial.iter().any(|&v| v != 0));
    let has_second_word = |pixels: &[u8]| {
        let (rows, _) = pixels.as_chunks::<{ 480 * 4 }>();
        rows.iter()
            .any(|row| row[300 * 4..].iter().any(|&v| v != 0))
    };
    assert!(has_second_word(&original));
    assert!(!has_second_word(&partial));
    let letters = title
        .clone()
        .map_letters(&ctx, |_, path| svgr!(<g>{path}</g>));
    let masked = title.clone().map_words(&ctx, |word, _| {
        word.mask_text(
            svgr!(<rect x="-1" y="-1" width={word.width + 2.} height={word.height + 2.}/>),
        )
    });
    let clipped = title.map_words(&ctx, |word, path| word.clip(path));
    let ink: usize = original.iter().map(|&v| v as usize).sum();
    assert!(ink > 100_000);
    for layer in [letters, masked, clipped] {
        let delta: usize = original
            .iter()
            .zip(render(layer))
            .map(|(a, b)| a.abs_diff(b) as usize)
            .sum();
        assert!(delta < ink / 50, "difference {delta} of {ink}");
    }
}

#[cfg(feature = "cpu_renderer")]
fn pixels(fonts: &RendererFontSource, element: crate::Svgr<'_>) -> Vec<u8> {
    use crate::{Color, CpuFrameRenderer, FrameRenderer};
    let svg =
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="480" height="200">{element}</svg>);
    let tree = svg
        .into_svg_tree(
            &usvgr::Options::default(),
            &mut usvgr::Cache::default(),
            fonts.as_db_ref(),
        )
        .unwrap();
    CpuFrameRenderer::default()
        .render_tree(&tree, Color::TRANSPARENT, 480, 200)
        .unwrap()
        .pixels
}

#[cfg(feature = "cpu_renderer")]
#[test]
fn masks_apply_fill_opacity_once_and_keep_overlapping_outlines() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    // In DM Sans these two uppercase I outlines overlap from x=32 to x=37.
    let title = svgr!(<text x="20" y="100" font-family="DM Sans" font-size="100" letter-spacing="-20">"II"</text>);
    let style = |child| {
        pixels(
            &fonts,
            svgr!(<g fill-rule="evenodd" fill-opacity="0.5">{child}</g>),
        )
    };
    let original = style(title.clone());
    let mut calls = 0;
    let mapped = style(title.clone().map_words(&ctx, |_, content| {
        calls += 1;
        content
    }));
    let masked = style(title.map_words(&ctx, |word, _| {
        calls += 1;
        word.mask_text(svgr!(<rect x="-1" y="-1" width={word.width+2.} height={word.height+2.}/>))
    }));
    assert_eq!(calls, 2);
    for x in [29, 34] {
        let alpha = |p: &[u8]| p[(60 * 480 + x) * 4 + 3];
        assert!(alpha(&original).abs_diff(128) <= 1);
        assert_eq!(alpha(&mapped), alpha(&original));
        assert_eq!(alpha(&masked), alpha(&original));
    }
}

#[test]
fn vertical_text_keeps_its_original_layout() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    for mode in ["tb", "tb-rl", "vertical-lr", "vertical-rl"] {
        let vertical = svgr!(<text font-family="DM Sans" font-size="36" writing-mode={mode} x="60" y="40">"Ink"</text>);
        vertical.map_lines(&ctx, |_, _| panic!("vertical {mode}"));
    }
}

#[test]
fn ligatures_marks_and_spacing_follow_svg_layout() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let title = svgr!(<text font-family="DM Sans" font-size="48" x="10" y="80">{"AV fi fl x\u{301}b"}</text>);
    let mut clusters = Vec::new();
    title.map_letters(&ctx, |fragment, path| {
        clusters.push((fragment.text.to_owned(), fragment.word_index));
        assert!((fragment.y + fragment.baseline - 80.).abs() < 0.1);
        path
    });
    assert_eq!(
        clusters,
        [
            ("A".into(), 0),
            ("V".into(), 0),
            ("fi".into(), 1),
            ("fl".into(), 2),
            ("x\u{301}".into(), 3),
            ("b".into(), 3),
        ]
    );
    let mut lines = vec![];
    svgr!(<text font-family="DM Sans" font-size="44">{"A\u{a0}\u{a0}B"}</text>).map_lines(
        &ctx,
        |line, path| {
            lines.push(line.text.to_owned());
            path
        },
    );
    assert_eq!(lines, ["A\u{a0}\u{a0}B"]);
}

#[test]
fn unsupported_layouts_keep_the_whole_input_before_any_callbacks() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    for title in [
        svgr!(<text font-family="DM Sans">"A"</text>),
        svgr!(<text font-size="48">"A"</text>),
        svgr!(<text font-family="DM Sans" font-size="2em">"A"</text>),
        svgr!(<text style="font-size:2em" font-family="DM Sans" font-size="48">"A"</text>),
        svgr!(<text font-family="DM Sans" font-size="48" x="50%">"A"</text>),
        svgr!(<text font-family="DM Sans" font-size="48"><tspan y="25%">"A"</tspan></text>),
        svgr!(<text font-family="DM Sans" font-size="48" text-decoration="underline">"A"</text>),
        svgr!(<text font-family="DM Sans" font-size="48">"A"<tspan fill="red">"B"</tspan></text>),
        svgr!(<text font-family="DM Sans" font-size="48"><tspan>"A"<tspan>"B"</tspan></tspan></text>),
        svgr!(<text font-family="DM Sans" font-size="48">{"A\u{1680}B"}</text>),
    ] {
        title.map_letters(&ctx, |_, _| panic!("partial animation"));
    }
}

#[test]
fn frame_wrapped_rows_can_move_independently() {
    use crate::{BreakLinesOpts, FontQuery, Frame};
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let title = Frame::new(0, 0, 30)
        .text_break_lines(
            &ctx,
            "First Second",
            BreakLinesOpts {
                font: FontQuery {
                    family: "DM Sans",
                    size: 38,
                    ..Default::default()
                },
                width: 158,
                x: 10,
                y: 48,
                ..Default::default()
            },
        )
        .unwrap();
    let mut rows = vec![];
    title.map_lines(&ctx, |line, path| {
        rows.push((line.text.to_owned(), line.y));
        path
    });
    assert_eq!(rows.len(), 2);
    assert_eq!(
        (rows[0].0.as_str(), rows[1].0.as_str()),
        ("First", "Second")
    );
    assert!(rows[1].1 > rows[0].1);
}

#[test]
fn installing_a_closer_weight_invalidates_cached_outlines() {
    use crate::FontSource;
    use std::sync::Arc;
    let width = |fonts: &RendererFontSource| {
        let mut w = 0.;
        svgr!(<text font-family="DM Sans" font-size="72" font-weight="400">"Vision"</text>)
            .map_words(&text_context(fonts), |word, path| {
                w = word.width;
                path
            });
        assert!(w > 0.);
        w
    };
    let regular = Arc::new(
        std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../examples/beta/media/DMSans-Regular.ttf"
        ))
        .unwrap(),
    );
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let medium_width = width(&fonts);
    assert_eq!(medium_width, width(&fonts));
    fonts.add_font("DM Sans".into(), regular.clone());
    let mut fresh = RendererFontSource::new();
    fresh.add_font("DM Sans".into(), regular);
    assert_ne!(medium_width, width(&fresh));
    assert_eq!(width(&fonts), width(&fresh));
}

#[test]
fn missing_clusters_do_not_join_separate_words() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    // At this size the space is narrower than the negative letter spacing.
    // The shaper skips the space but still positions both visible letters.
    svgr!(<text font-family="DM Sans" font-size="100" letter-spacing="-30">"A B"</text>)
        .map_words(&text_context(&fonts), |word, _| {
            panic!("unexpected word {}", word.text)
        });
}

#[test]
fn cached_layout_distinguishes_dynamic_span_boundaries() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let x = "140";
    let a = svgr!(<text font-family="DM Sans" font-size="18">
        <tspan x="20" y="60">{"A"}</tspan>
        <tspan x={x}>{"tspan"}{"140"}{"B"}</tspan>
    </text>);
    let b = svgr!(<text font-family="DM Sans" font-size="18">
        <tspan x="20" y="60">{"A"}{"tspan"}{"140"}</tspan>
        <tspan x={x}>{"B"}</tspan>
    </text>);
    let position = |title: crate::Svgr<'_>| {
        let mut result = None;
        title.map_letters(&ctx, |letter, path| {
            if letter.text == "B" {
                result = Some(letter.x);
            }
            path
        });
        result.expect("last glyph")
    };
    assert!(position(a) > 170.);
    assert!((140. ..145.).contains(&position(b)));
}

#[test]
fn a_thai_mark_moves_with_its_base_on_the_same_line() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/captions/media"
    ));
    let mut clusters = vec![];
    svgr!(<text x="15" y="90" font-family="IBM Plex Sans Thai" font-size="64">"ก้ข"</text>)
        .map_letters(&text_context(&fonts), |fragment, outline| {
            assert_eq!(fragment.line_index, 0);
            assert!((fragment.y + fragment.baseline - 90.).abs() < 0.1);
            clusters.push(fragment.text.to_owned());
            outline
        });
    assert_eq!(clusters, ["ก้", "ข"]);
}

#[cfg(feature = "cpu_renderer")]
#[test]
fn group_opacity_paints_overlapping_letters_once() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let title = svgr!(<text x="20" y="100" font-family="DM Sans" font-size="100"
        opacity="0.5" letter-spacing="-20" style="fill:#e6401a">"II"</text>);
    let mut calls = 0;
    let mapped = title.clone().map_letters(&ctx, |_, path| {
        calls += 1;
        svgr!(<g>{path}</g>)
    });
    assert_eq!(calls, 2);
    let original = pixels(&fonts, title);
    let actual = pixels(&fonts, mapped);
    for x in [29, 34] {
        let idx = (60 * 480 + x) * 4;
        assert!(original[idx + 3].abs_diff(128) <= 1);
        assert_eq!(&actual[idx..idx + 4], &original[idx..idx + 4]);
    }
}

#[test]
fn fallback_faces_can_change_in_the_middle_of_a_run() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/captions/media"
    ));
    let ctx = text_context(&fonts);
    let mut letters = vec![];
    // DM Sans has the macron, IBM Plex Sans Thai has the Thai cluster.
    let title = svgr!(<text x="10" y="100" font-family="DM Sans" font-size="68">"Āก้Ā"</text>);
    let mapped = title.clone().map_letters(&ctx, |letter, content| {
        letters.push(letter.text.to_owned());
        content
    });
    assert_eq!(letters, ["Ā", "ก้", "Ā"]);
    #[cfg(feature = "cpu_renderer")]
    {
        let expected = pixels(&fonts, title);
        let actual = pixels(&fonts, mapped);
        let error: usize = expected
            .iter()
            .zip(actual)
            .map(|(a, b)| a.abs_diff(b) as usize)
            .sum();
        assert!(error < expected.iter().map(|v| *v as usize).sum::<usize>() / 100);
    }
    #[cfg(not(feature = "cpu_renderer"))]
    let _ = mapped;
}

#[test]
fn percent_spacing_requires_the_parent_viewport() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    for title in [
        svgr!(<text font-family="DM Sans" font-size="48" word-spacing="10%">"A B"</text>),
        svgr!(<text font-family="DM Sans" font-size="48" style="letter-spacing:5%">"A B"</text>),
    ] {
        title.map_words(&ctx, |_, _| panic!("missing viewBox"));
    }
}

#[test]
fn reads_font_attributes_from_literal_and_dynamic_styles() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let css = "font-family: DM Sans; font-size: 2em; font-size: 48px; letter-spacing:10%; letter-spacing:2px";
    let mut widths = vec![];
    for title in [
        svgr!(<text font-family="DM Sans" font-size="48" letter-spacing="2">"AB"</text>),
        svgr!(<text style="font-family: DM Sans; font-size: 2em; font-size: 48px; letter-spacing:10%; letter-spacing:2px">"AB"</text>),
        svgr!(<text style={css}>"AB"</text>),
    ] {
        title.map_words(&ctx, |f, path| {
            widths.push(f.width);
            path
        });
    }
    assert_eq!(widths.len(), 3);
    assert_eq!(widths[0], widths[1]);
    assert_eq!(widths[0], widths[2]);
}

#[cfg(feature = "cpu_renderer")]
#[test]
fn paths_do_not_pick_up_markers_from_the_surrounding_diagram() {
    let mut fonts = RendererFontSource::new();
    fonts.read_folder(MEDIA_DIR);
    let ctx = text_context(&fonts);
    let title = svgr!(<text x="20" y="100" font-family="DM Sans" font-size="68">"AV"</text>);
    let diagram = |content| {
        pixels(
            &fonts,
            svgr!(
                <defs><marker id="dot" markerWidth="8" markerHeight="8"><circle cx="4" cy="4" r="4" fill="red"/></marker></defs>
                <g marker-mid="url(#dot)">{content}</g>
            ),
        )
    };
    let expected = diagram(title.clone());
    assert!(expected.iter().any(|&v| v != 0));
    let actual = diagram(title.map_words(&ctx, |_, path| path));
    let red = |pixels: &[u8]| {
        pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 200)
            .count()
    };
    assert_eq!(red(&expected), 0);
    assert_eq!(red(&actual), 0);
}
