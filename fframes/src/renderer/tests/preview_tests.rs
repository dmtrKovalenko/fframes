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

#[cfg(feature = "cpu_renderer")]
#[test]
fn stacking_after_wrapped_text_keeps_the_next_baseline() {
    use crate::{BreakLinesOpts, DynamicMediaProvider, FontQuery, RawFontData};

    struct Columns;

    impl Video for Columns {
        const FPS: usize = 1;
        const WIDTH: usize = 64;
        const HEIGHT: usize = 384;

        fn duration(&self) -> crate::Duration<'_> {
            crate::Duration::Frames(1)
        }

        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }

        fn render_frame<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
            let opts = BreakLinesOpts {
                font: FontQuery {
                    family: "DM Sans",
                    size: 16,
                    ..Default::default()
                },
                width: 24,
                line_height: 1.1,
                x: 4,
                y: 16usize,
                fill: "white",
                ..Default::default()
            };
            // On the left, a separate block follows twenty lines at 16 px * 1.1.
            let text = ["H"; 20].join("\n");
            let first = frame.text_break_lines_structure(ctx, &text, opts).unwrap();
            let next = BreakLinesOpts {
                y: opts.y + first.occupied_height(),
                ..opts
            };
            let last = frame.text_break_lines(ctx, "H", next).unwrap();

            // On the right, all twenty-one lines belong to the same paragraph.
            let right = BreakLinesOpts { x: 36, ..opts };
            let reference = frame
                .text_break_lines(ctx, &format!("{text}\nH"), right)
                .unwrap();
            crate::svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" width="64" height="384">
                    {first.as_svgr(opts)}{last}{reference}
                </svg>
            )
        }
    }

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
    let image = Previewer::new(&Columns, &options)
        .unwrap()
        .render(0, &mut CpuFrameRenderer::default())
        .unwrap();
    let last_row = |x| {
        image
            .crop(x, 0, 32, 384)
            .pixels
            .chunks_exact(32 * 4)
            .rposition(|row| row.chunks_exact(4).any(|pixel| pixel[0] != 0))
            .expect("each column must contain text")
    };
    let reference = last_row(32);
    // Check that the reference really paints the final H near its baseline (16 + 352).
    assert!(reference >= 360);
    assert_eq!(last_row(0), reference);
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
    for (crop, expected) in [
        ("35,14,10,8", (10, 12)),
        ("-5,-2,10,8", (10, 12)),
        ("-15,-10,5,4", (1, 1)),
    ] {
        let args = Cli::<NoArgs>::try_parse_from([
            "video",
            "frame",
            "0",
            "--zoom",
            "2",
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
