//! A silent, friendly roast of @bookazoid_ in Ukrainian. One SMS leaves a phone, crosses the
//! whole emulated radio stack of a Nokia 6600 and arrives five months later.

mod art;
mod bingo;
mod handholding;
mod phone;
mod route;
mod widest;

use fframes::{
    AudioMap, Color, Duration, FFramesContext, Frame, Scene, Scenes, Svgr, Video,
    include_media_dir, svgr,
};

include_media_dir!(pub struct BookazoidMedia, "examples/bookazoid/media");

#[derive(Debug)]
pub struct Bookazoid;

impl Video for Bookazoid {
    const FPS: usize = 60;
    const WIDTH: usize = 1080;
    const HEIGHT: usize = 1350;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Auto
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn define_scenes(&self) -> Scenes<'_> {
        let scenes: Vec<&dyn Scene> = vec![
            &phone::Send,
            &route::Uplink,
            &widest::Widest,
            &bingo::Bingo,
            &handholding::HandHolding,
            &phone::Delivered,
        ];
        Scenes::from(scenes)
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1080 1350"
                 width={Self::WIDTH} height={Self::HEIGHT}>
                {ctx.render_scenes(&frame)}
            </svg>
        )
    }
}
