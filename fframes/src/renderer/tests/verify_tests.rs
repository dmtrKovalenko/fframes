//! Renders a short `WebM` and checks that `verify_file` accepts it and rejects a truncated
//! copy and another frame count.

use crate::{
    AudioMap, Color, Duration, FFramesContext, Frame, RenderOptions, Svgr, Video,
    cpu::CpuRenderingBackend, fframes_logger::FFramesLoggerVariant, verify_file,
};

const FRAMES: usize = 60;

#[derive(Debug)]
struct MovingBar;

impl Video for MovingBar {
    const FPS: usize = 30;
    const WIDTH: usize = 128;
    const HEIGHT: usize = 96;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(FRAMES)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="128" height="96">
                <rect x={frame.index * 2} y="0" width="8" height="96" fill="#fff" />
            </svg>
        )
    }
}

#[test]
fn accepts_the_render_and_rejects_a_truncated_copy_and_another_frame_count() {
    let directory = std::env::temp_dir().join(format!("fframes-verify-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&directory).unwrap();
    let output = directory.join("out.webm");
    crate::render(
        &output,
        &MovingBar,
        CpuRenderingBackend {
            concurrency: 2,
            ..Default::default()
        },
        &RenderOptions {
            logger: FFramesLoggerVariant::Silent,
            tmp_files_directory: Some(&directory.join("chunks")),
            ..Default::default()
        },
    )
    .unwrap();

    verify_file(&output, FRAMES).unwrap();

    let error = verify_file(&output, FRAMES + 1).unwrap_err();
    assert_eq!(error, "the file has 60 video frames, the timeline has 61");

    let bytes = std::fs::read(&output).unwrap();
    let truncated = directory.join("truncated.webm");
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    verify_file(&truncated, FRAMES).expect_err("a truncated file passed");

    std::fs::remove_dir_all(directory).unwrap();
}
