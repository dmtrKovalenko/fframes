use crate::diagnostics::Diagnostic;
use crate::{
    AudioMap, Color, CpuFrameRenderer, FFramesContext, FFramesRendererError, Frame, Previewer,
    RenderOptions, Scene, Svgr, Video,
};

#[derive(Debug)]
struct Intro;

impl Scene for Intro {
    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Frames(10)
    }

    fn render_frame(&self, frame: Frame, _: &FFramesContext) -> Svgr<'_> {
        assert!(frame.index != 5, "boom at five");
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="40" height="20">
                <rect x="0" y="0" width="20" height="20" fill="#ff0000" />
            </svg>
        )
    }
}

#[derive(Debug)]
struct Outro;

impl Scene for Outro {
    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Frames(10)
    }

    fn render_frame(&self, _: Frame, ctx: &FFramesContext) -> Svgr<'_> {
        let _ = ctx.get_image("missing.png");
        crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"></svg>)
    }
}

struct TwoScenes;

impl Video for TwoScenes {
    const FPS: usize = 10;
    const WIDTH: usize = 40;
    const HEIGHT: usize = 20;
    const BACKGROUND_COLOR: Color = Color::rgb(0, 0, 255);

    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Auto
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn define_scenes(&self) -> crate::Scenes<'_> {
        crate::Scenes::from(vec![&Intro as &dyn Scene, &Outro as &dyn Scene])
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        ctx.render_scenes(&frame)
    }
}

#[cfg(feature = "cli")]
#[test]
fn a_reported_diagnostic_has_one_message_in_json() {
    let message = "boom".to_owned();
    for (diagnostic, expected) in [
        (Diagnostic::Panic { message }, "boom"),
        (Diagnostic::EmptyFrame, "frame is empty"),
    ] {
        let json = serde_json::to_string(&crate::ReportedDiagnostic::from(diagnostic)).unwrap();
        // Parsing alone would silently keep the last of two keys.
        assert_eq!(json.matches("\"message\":").count(), 1, "{json}");
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["message"], expected);
    }
}

#[cfg(feature = "cli")]
#[test]
fn frame_command_keeps_outputs_for_colliding_time_specs() {
    use crate::cli::{self, Cli, NoArgs};
    use clap::Parser;

    let output = std::env::temp_dir().join(format!("fframes-frames-{}", uuid::Uuid::new_v4()));
    let args = Cli::<NoArgs>::try_parse_from([
        "video",
        "frame",
        "1,#1,1",
        "--svg",
        "-o",
        output.to_str().unwrap(),
    ])
    .unwrap();
    let status = cli::new(&TwoScenes, RenderOptions::default())
        .args(args)
        .run();
    assert_eq!(status, std::process::ExitCode::SUCCESS);
    for extension in ["png", "svg"] {
        let first = std::fs::read(output.join(format!("1.{extension}"))).unwrap();
        let second = std::fs::read(output.join(format!("1~2.{extension}"))).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            first,
            std::fs::read(output.join(format!("1~3.{extension}"))).unwrap()
        );
    }
    std::fs::remove_dir_all(output).unwrap();
}

fn label_font_data() -> Vec<u8> {
    std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/hello-world/media/DMSans-Medium.ttf"
    ))
    .unwrap()
}

#[test]
fn labels_prefer_a_loaded_family_even_when_its_name_contains_quotes() {
    use crate::usvgr::{Node, fontdb};

    let mut fonts = fontdb::Database::new();
    fonts.load_font_data(label_font_data());
    let mut second = fonts.faces().next().unwrap().clone();
    let first = second.id;
    let name = "D'Nealian & \"Quoted\"";
    second.id = fontdb::ID::dummy();
    second.families[0].0 = name.into();
    let preferred = fonts.push_face_info(second);
    let selected = |family| {
        let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="50" height="20"><text id="label" y="15">A</text></svg>"#;
        let tree = crate::sheet::label_tree(svg, &fonts, family).unwrap();
        let Some(Node::Text(text)) = tree.node_by_id("label") else {
            panic!("missing label");
        };
        text.layouted()[0].positioned_glyphs[0].font
    };
    assert_eq!(selected(name), preferred);
    assert_eq!(selected("Unavailable"), first);
}

#[cfg(feature = "cli")]
#[test]
fn waveform_labels_fall_back_to_the_project_font() {
    use crate::cli::{self, Cli, NoArgs};
    use clap::Parser;

    let media = crate::DynamicMediaProvider::default().with_font(crate::RawFontData {
        file_name: "DMSans-Medium.ttf".into(),
        data: std::sync::Arc::new(label_font_data()),
    });
    let output = std::env::temp_dir().join(format!("waveform-{}.png", uuid::Uuid::new_v4()));
    for default_font in ["Arial", "D'Nealian & \"Quoted\""] {
        let options = RenderOptions {
            media: Some(&media),
            default_font,
            load_system_fonts: false,
            ..Default::default()
        };
        let args = Cli::<NoArgs>::try_parse_from([
            "video",
            "audio",
            "analyze",
            "--waveform",
            output.to_str().unwrap(),
        ])
        .unwrap();
        let status = cli::new(&TwoScenes, options).args(args).run();
        assert_eq!(status, std::process::ExitCode::SUCCESS);
        let image = image::open(&output).unwrap().into_rgb8();
        std::fs::remove_file(&output).unwrap();

        // Only scene names draw above the waveform and its markers.
        let background = image.get_pixel(0, 0);
        assert!(
            image
                .rows()
                .take(28)
                .flatten()
                .any(|pixel| pixel != background)
        );
    }
}

#[test]
fn previews_paint_the_background_and_fit_the_output_size() {
    let video = TwoScenes;
    let mut previewer = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();

    let frame = previewer.render(0, &mut renderer).unwrap();
    assert_eq!((frame.width, frame.height), (40, 20));
    // Left half is the red rect, right half the video's blue background (not transparent).
    assert_eq!(&frame.pixels[..4], &[255, 0, 0, 255]);
    let right = (10 * 40 + 35) * 4;
    assert_eq!(&frame.pixels[right..right + 4], &[0, 0, 255, 255]);

    previewer.set_scale(0.5);
    let small = previewer.render(0, &mut renderer).unwrap();
    assert_eq!((small.width, small.height), (20, 10));
    assert_eq!(&small.pixels[..4], &[255, 0, 0, 255]);
    let right = (5 * 20 + 18) * 4;
    assert_eq!(&small.pixels[right..right + 4], &[0, 0, 255, 255]);
}

#[test]
fn panics_report_frame_time_and_scene() {
    let video = TwoScenes;
    let mut previewer = Previewer::new(&video, &RenderOptions::default()).unwrap();

    match previewer.svg_tree(5) {
        Err(FFramesRendererError::FramePanicked(panic)) => {
            assert_eq!(panic.frame, 5);
            assert_eq!(panic.seconds, 0.5);
            assert_eq!(panic.scenes, vec!["Intro".to_owned()]);
            assert!(panic.message.contains("boom at five"));
        }
        other => panic!("expected a frame panic, got {:?}", other.map(|_| ())),
    }

    let report = previewer.inspect(5).unwrap();
    assert!(report.diagnostics.iter().any(
        |d| matches!(&d.diagnostic, Diagnostic::Panic { message } if message.contains("boom"))
    ));
}

#[test]
fn inspect_reports_missing_media_and_empty_frames() {
    let video = TwoScenes;
    let mut previewer = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let frame = previewer.timeline().resolve_frame("Outro@2").unwrap();
    assert_eq!(frame, 12);

    let report = previewer.inspect(frame).unwrap();
    assert_eq!(report.scenes, vec!["Outro".to_owned()]);
    let kinds: Vec<&Diagnostic> = report.diagnostics.iter().map(|d| &d.diagnostic).collect();
    assert!(
        kinds
            .iter()
            .any(|d| matches!(d, Diagnostic::MissingMedia { name, .. } if name == "missing.png"))
    );
    assert!(kinds.iter().any(|d| matches!(d, Diagnostic::EmptyFrame)));
}

struct Labelled;

impl Video for Labelled {
    const FPS: usize = 10;
    const WIDTH: usize = 200;
    const HEIGHT: usize = 100;
    const BACKGROUND_COLOR: Color = Color::rgb(255, 255, 255);

    fn duration(&self) -> crate::Duration<'_> {
        crate::Duration::Frames(1)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="200" height="100">
                <g id="group" transform="translate(100 0)">
                    <rect id="box" x="10" y="20" width="30" height="40" fill="#336699" />
                </g>
                <path id="triangle" d="M10 90 L50 50 L60 90 Z" fill="#cc3300" />
                <rect x="0" y="0" width="5" height="5" fill="#000000" />
            </svg>
        )
    }
}

#[test]
fn elements_with_ids_are_listed_and_labelled() {
    use crate::renderer::element_labels::{draw_labels, labelled_elements};

    let video = Labelled;
    let mut previewer = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    let tree = previewer.svg_tree(0).unwrap();
    let elements = labelled_elements(&tree);

    let ids: Vec<&str> = elements.iter().map(|e| e.id.as_str()).collect();
    assert_eq!(ids, ["group", "box", "triangle"]);
    let rect = &elements[1];
    assert_eq!(rect.kind, "path");
    // Bounding boxes are in the video's coordinates, transforms applied.
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (110., 20., 30., 40.)
    );
    assert_eq!(elements[0].kind, "group");

    let frame = previewer.render(0, &mut renderer).unwrap();
    let labelled =
        draw_labels(&frame, &tree, &elements, previewer.font_db(), "sans-serif").unwrap();
    assert_eq!(
        (labelled.width, labelled.height),
        (frame.width, frame.height)
    );
    assert_ne!(labelled.pixels, frame.pixels);
}

#[cfg(feature = "cli")]
#[test]
fn frame_ids_follow_a_zoomed_and_cropped_view_box() {
    use crate::cli::{self, Cli, NoArgs};
    use crate::renderer::element_labels::labelled_elements_in;
    use clap::Parser;

    struct OffsetView;

    impl Video for OffsetView {
        const FPS: usize = 10;
        const WIDTH: usize = 320;
        const HEIGHT: usize = 180;

        fn duration(&self) -> crate::Duration<'_> {
            crate::Duration::Frames(1)
        }

        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }

        fn render_frame<'a>(&'a self, _: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
            let size = &ctx.current_video_size;
            crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" width={size.width} height={size.height}
                     viewBox="10 20 360 360">
                    <g transform="matrix(0 1 -1 0 358 220)">
                        <rect id="target" width="32" height="48" fill="#0000ff" />
                    </g>
                    <rect id="other" x="215" y="95" width="8" height="8" fill="red" />
                </svg>
            )
        }
    }

    let mut preview = Previewer::new(&OffsetView, &RenderOptions::default()).unwrap();
    preview.set_scale(2.);
    let tree = preview.svg_tree(0).unwrap();
    let size = crate::usvgr::Size::from_wh(320., 180.).unwrap();
    let elements = labelled_elements_in(&tree, size);
    let target = &elements[0];
    assert_eq!(target.id, "target");
    assert_eq!(
        (target.x, target.y, target.width, target.height),
        (220., 100., 24., 16.)
    );

    // Without the root mapping the crop selects "other" instead of "target".
    let output = std::env::temp_dir().join(format!("fframes-ids-{}", uuid::Uuid::new_v4()));
    let args = Cli::<NoArgs>::try_parse_from([
        "video",
        "frame",
        "0",
        "--zoom",
        "2",
        "--crop",
        "208,88,48,40",
        "--ids",
        "--json",
        "-o",
        output.to_str().unwrap(),
    ])
    .unwrap();
    let status = cli::new(&OffsetView, RenderOptions::default())
        .args(args)
        .run();
    assert_eq!(status, std::process::ExitCode::SUCCESS);
    let png = image::open(output.join("0.png")).unwrap().into_rgba8();
    std::fs::remove_dir_all(output).unwrap();
    assert_eq!(png.dimensions(), (96, 80));
    assert_eq!(png.get_pixel(48, 48).0, [0, 0, 255, 255]);
    // The magenta outline straddles both edges below the text label.
    for edge in [24, 72] {
        assert!((edge - 1..=edge).any(|x| {
            let [r, g, b, _] = png.get_pixel(x, 48).0;
            r > 65 && g < 120 && b > 90
        }));
    }
}

#[test]
fn frames_crop_to_a_clamped_rectangle() {
    let video = Labelled;
    let mut previewer = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let frame = previewer
        .render(0, &mut CpuFrameRenderer::default())
        .unwrap();

    let crop = frame.crop(110, 20, 30, 40);
    assert_eq!((crop.width, crop.height), (30, 40));
    // The crop is exactly the blue rect.
    assert!(
        crop.pixels
            .chunks(4)
            .all(|px| px == [0x33, 0x66, 0x99, 255])
    );

    let corner = frame.crop(190, 90, 50, 50);
    assert_eq!((corner.width, corner.height), (10, 10));
}

#[cfg(feature = "cli")]
#[test]
fn frame_command_clips_scaled_crops_at_each_edge() {
    use crate::cli::{self, Cli, NoArgs};
    use clap::Parser;

    let output = std::env::temp_dir().join(format!("fframes-crop-{}", uuid::Uuid::new_v4()));
    for (crop, zoom, expected) in [
        ("35,14,10,8", "2", (10, 12)),
        ("-5,-2,10,8", "2", (10, 12)),
        ("-15,-10,5,4", "2", (1, 1)),
        // A 40 x 20 video at quarter size rounds to 10 x 6 for encoding.
        ("0,0,40,20", "0.25", (10, 6)),
    ] {
        let args = Cli::<NoArgs>::try_parse_from([
            "video",
            "frame",
            "0",
            "--zoom",
            zoom,
            &format!("--crop={crop}"),
            "-o",
            output.to_str().unwrap(),
        ])
        .unwrap();
        let status = cli::new(&TwoScenes, RenderOptions::default())
            .args(args)
            .run();
        assert_eq!(status, std::process::ExitCode::SUCCESS);
        assert_eq!(
            image::image_dimensions(output.join("0.png")).unwrap(),
            expected,
            "{crop}"
        );
    }
    std::fs::remove_dir_all(output).unwrap();
}

#[test]
fn audio_device_rate_is_only_requested_for_playable_tracks() {
    use crate::{AudioTimestamp::Second, FFramesRendererRuntime, Scenes, TimeBase};
    #[derive(Debug)]
    struct Sound;
    impl Scene for Sound {
        fn audio(&self) -> AudioMap<'_> {
            AudioMap::from([("clip.wav", Second(0.)..Second(1.))])
        }
        fn duration(&self) -> crate::Duration<'_> {
            crate::Duration::Seconds(1.)
        }
        fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext) -> Svgr<'a> {
            unreachable!()
        }
    }

    let time = TimeBase {
        fps: 10,
        sample_rate: 44100,
    };
    let silent = FFramesRendererRuntime::with_audio_sample_rate(
        time,
        &TwoScenes,
        &TwoScenes.define_scenes(),
        None,
        || panic!("silent scenes opened the audio device"),
    )
    .unwrap();
    assert_eq!(silent.time_base.sample_rate, 44100);

    let scenes = Scenes::from(vec![&Sound as &dyn Scene]);
    let voiced =
        FFramesRendererRuntime::with_audio_sample_rate(time, &TwoScenes, &scenes, None, || 48000)
            .unwrap();
    assert_eq!(voiced.time_base.sample_rate, 48000);
    assert_eq!(
        voiced.timeline.audio_map.unwrap().tracks()[0].range.end.0,
        48000
    );
}

#[cfg(all(feature = "cpu_renderer", target_os = "linux"))]
#[test]
fn non_utf8_paths_do_not_replace_another_file() {
    use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt};

    let root = std::env::temp_dir().join(format!("fframes-output-{}", uuid::Uuid::new_v4()));
    let segments = root.join(OsStr::from_bytes(b"segments-\xff"));
    fs::create_dir_all(&segments).unwrap();
    let output = root.join(OsStr::from_bytes(b"clip-\x80.mkv"));
    let other = root.join("clip-\u{fffd}.mkv");
    fs::write(&other, b"existing output").unwrap();

    let options = RenderOptions {
        tmp_files_directory: Some(&segments),
        frame_range: Some(0..4),
        video_encoder_options: crate::EncoderOptions {
            preferred_encoder: Some("ffv1"),
            ..Default::default()
        },
        ..Default::default()
    };
    let backend = crate::cpu::CpuRenderingBackend::default();
    crate::render(&output, &TwoScenes, backend, &options).unwrap();

    assert_eq!(fs::read(other).unwrap(), b"existing output");
    assert!(output.exists());
    fs::remove_dir_all(root).unwrap();
}
