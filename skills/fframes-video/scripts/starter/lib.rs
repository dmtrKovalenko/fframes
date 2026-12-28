use fframes::{
    AudioMap, AudioTimestamp, AudioTrack, Clip, Color, Duration, FFramesContext, Frame, Svgr,
    Video, include_media_dir, svgr,
};

include_media_dir!(pub struct FilmMedia, "media");
include!("config.rs");
include!("kit.rs");
include!("scene.rs");

#[derive(Debug)]
pub struct FilmVideo;

impl Video for FilmVideo {
    const FPS: usize = FPS;
    const WIDTH: usize = WIDTH;
    const HEIGHT: usize = HEIGHT;
    const BACKGROUND_COLOR: Color = if FOOTAGE.is_some() {
        Color::BLACK
    } else {
        Color::WHITE
    };

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(FRAMES)
    }

    fn audio(&self) -> AudioMap<'_> {
        match SOUND {
            Some(name) => AudioMap::from([AudioTrack::new(
                name,
                AudioTimestamp::Second(0.0)..AudioTimestamp::Eof,
            )]),
            None => AudioMap::none(),
        }
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let i = frame.index;
        let picture = FOOTAGE.and_then(|(name, x, y, w, h)| {
            let still = Clip::new(name, 0.0..).image(&frame, ctx)?;
            Some(svgr!(
                <image x={x} y={y} width={w} height={h} preserveAspectRatio="none" href={still.href()}/>
            ))
        });
        let nodes = art(ctx, i, i as f64 / FRAMES as f64);
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={WIDTH} height={HEIGHT}>
                {picture}
                {nodes}
            </svg>
        )
    }
}
