use std::sync::Mutex;

use crate::{
    AudioMap, Clip, Duration, DynamicMediaProvider, EncoderOptions, FFramesContext,
    FFramesLoggerVariant, Frame, RenderOptions, Svgr, Video, cpu::CpuRenderingBackend,
    media::VideoMedia,
};

const FPS: usize = 10;
const FRAMES: usize = 30;

struct Plain;

impl Video for Plain {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const FPS: usize = FPS;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(FRAMES)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        crate::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="48"></svg>)
    }
}

/// Shows `first.mp4` for three frames, then `second.mp4`. Records the open decoders.
#[derive(Default)]
struct TwoClips(Mutex<Vec<usize>>);

impl Video for TwoClips {
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    const FPS: usize = FPS;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(FRAMES)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let file = if frame.index < 3 {
            "first.mp4"
        } else {
            "second.mp4"
        };
        let image = Clip::new(file, 0.0..).image(&frame, ctx).unwrap();
        self.0.lock().unwrap().push(frame.open_video_decoders());
        crate::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="64" height="48">
                <image href={image.href()} width="64" height="48" />
            </svg>
        )
    }
}

#[test]
fn export_closes_the_decoder_of_a_clip_that_ended() {
    let dir = std::env::temp_dir().join(format!("fframes-decoders-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&dir).unwrap();
    let options = RenderOptions {
        logger: FFramesLoggerVariant::Silent,
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("mpeg4"),
            ..Default::default()
        },
        ..Default::default()
    };
    let mut media = DynamicMediaProvider::default();
    for name in ["first.mp4", "second.mp4"] {
        let path = dir.join(name);
        crate::render(&path, &Plain, CpuRenderingBackend::default(), &options).unwrap();
        media = media.with_video(
            name,
            VideoMedia {
                path,
                metadata: None,
            },
        );
    }

    let video = TwoClips::default();
    crate::render(
        dir.join("out.mp4"),
        &video,
        CpuRenderingBackend {
            concurrency: 1,
            ..Default::default()
        },
        &RenderOptions {
            media: Some(&media),
            ..options
        },
    )
    .unwrap();
    std::fs::remove_dir_all(dir).unwrap();

    let open = video.0.into_inner().unwrap();
    // A clip that comes back within two seconds continues without a seek.
    assert_eq!(open[..=2 * FPS], [&[1; 3][..], &[2; 18]].concat());
    assert_eq!(open.last(), Some(&1));
}
