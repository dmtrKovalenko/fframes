use std::io::BufReader;

use image::{AnimationDecoder, codecs::gif::GifDecoder};

use crate::{
    AudioMap, Duration, FFramesContext, FFramesLoggerVariant, Frame, RenderOptions, Svgr, Video,
    cpu::CpuRenderingBackend, render, svgr,
};

struct Flash;

impl Video for Flash {
    const FPS: usize = 60;
    const WIDTH: usize = 3;
    const HEIGHT: usize = 2;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(10)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let fill = if frame.index == 4 { "red" } else { "blue" };
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="3" height="2">
            <rect width="3" height="2" fill={fill} />
        </svg>)
    }
}

#[test]
fn gif_preserves_the_timing_of_a_flash_in_a_trimmed_60_fps_clip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("flash.gif");
    render(
        &path,
        &Flash,
        CpuRenderingBackend::default(),
        &RenderOptions {
            logger: FFramesLoggerVariant::Silent,
            frame_range: Some(2..8),
            ..Default::default()
        },
    )
    .unwrap();

    let file = BufReader::new(std::fs::File::open(path).unwrap());
    let frames = GifDecoder::new(file)
        .unwrap()
        .into_frames()
        .collect_frames()
        .unwrap();
    // The GIF samples source frames 2, 4 and 6 over the selected 100 ms.
    let pictures: Vec<_> = frames
        .iter()
        .map(|frame| {
            let color = frame.buffer().get_pixel(1, 1).0;
            let ms = std::time::Duration::from(frame.delay()).as_millis();
            (color, ms)
        })
        .collect();
    assert_eq!(
        pictures,
        [
            ([0, 0, 255, 255], 30),
            ([252, 0, 0, 255], 40),
            ([0, 0, 255, 255], 30),
        ]
    );
}
