pub mod bird;
pub mod captions;
pub mod cast;
pub mod clock;
pub mod crowd;
pub mod light;
pub mod math;
pub mod moon;
pub mod plan;
pub mod shots;
pub mod sparks;
pub mod stage;
pub mod swarm;
pub mod terminal;

use fframes::{
    AudioMap, AudioTimestamp::*, AudioTrack, Color, Duration, FFramesContext, Frame, Svgr, Video,
    include_media_dir, rendered_image, svgr,
};

include_media_dir!(pub struct FixTheMoonMedia, "examples/fix-the-moon/media", stereo);

#[derive(Debug)]
pub struct FixTheMoon {
    /// The size of the painted picture. A smaller one is faster to look at.
    pub size: [usize; 2],
}

impl Video for FixTheMoon {
    const FPS: usize = 30;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(clock::SECONDS)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([
            AudioTrack::new("music.flac", Second(0.0)..Eof),
            AudioTrack::new("effects.flac", Second(0.0)..Eof),
        ])
    }

    fn render_frame<'a>(&'a self, frame: Frame, _ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        let picture = rendered_image(
            self.size[0] as u32,
            self.size[1] as u32,
            shots::picture(t, frame.index as u32, self.size),
        );
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080"
                 width={Self::WIDTH} height={Self::HEIGHT}>
                <image href={picture.href()} x="0" y="0" width="1920" height="1080" />
                {captions::log(t)}
                {captions::card(t)}
            </svg>
        )
    }
}
