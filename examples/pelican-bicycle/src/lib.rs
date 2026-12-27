//! A pelican rides along the sea, rings the bell, catches a fish in the air and leaves on
//! the rear wheel. One continuous shot, 12 seconds.

mod pelican;
mod seaside;

use fframes::{
    AudioMap,
    AudioTimestamp::{Eof, Second},
    AudioTrack, Color, Duration, FFramesContext, Frame, Svgr, Video,
    animation::{Easing, KeyFramesAnimation},
    include_media_dir, svgr, timeline,
};

include_media_dir!(pub struct PelicanMedia, "examples/pelican-bicycle/media", stereo);

pub(crate) type Anim = KeyFramesAnimation<f32>;

// Events of the story in seconds. Pictures and sounds share them; the music has 2 beats
// per second, so everything lands on a beat.
pub(crate) const BELL: f64 = 5.5;
pub(crate) const LEAP: f64 = 6.5;
pub(crate) const CATCH: f64 = 7.5;
pub(crate) const GULP: f64 = 8.5;
pub(crate) const WHEELIE: f64 = 9.5;

/// Riding speed in stage pixels per second.
const SPEED: f64 = 780.;
/// The camera stops following here and needs this long to come to rest.
const CAMERA_STOPS: f64 = 9.7;
const CAMERA_BRAKES: f64 = 1.5;

/// Distance the bicycle has travelled.
pub(crate) fn travelled(t: f64) -> f64 {
    SPEED * t + 450. * (t - WHEELIE).max(0.).powi(2)
}

/// Distance the camera has travelled.
pub(crate) fn scrolled(t: f64) -> f64 {
    let u = (t - CAMERA_STOPS).clamp(0., CAMERA_BRAKES);
    SPEED * (t.min(CAMERA_STOPS) + u - u * u / (2. * CAMERA_BRAKES))
}

/// Where the camera looks. Layers further away follow it less (`depth` 0 is the sky, 1 the
/// bicycle), which gives the parallax of a dolly shot.
#[derive(Clone, Copy)]
pub(crate) struct Camera {
    x: f64,
    y: f64,
    zoom: f64,
}

impl Camera {
    pub(crate) fn layer(self, depth: f64) -> String {
        format!(
            "translate(960 540) scale({:.4}) translate({:.2} {:.2})",
            1. + (self.zoom - 1.) * depth,
            -960. - (self.x - 960.) * depth,
            -540. - (self.y - 540.) * depth,
        )
    }
}

#[derive(Debug)]
pub struct Pelican {
    camera_x: Anim,
    camera_y: Anim,
    zoom: Anim,
    acting: pelican::Acting,
}

impl Pelican {
    #[must_use]
    pub fn new() -> Self {
        Self {
            // feet, then up the body to the head, then wide for the fish
            camera_x: timeline!(
                at 1.8 => 3.2, animate 960. => 850., Easing::EaseInOut,
                at 4.2 => 5.2, animate 850. => 1010., Easing::EaseInOut,
                at 6.0 => 6.9, animate 1010. => 1030., Easing::EaseInOut,
                at 9.0 => 10.2, animate 1030. => 960., Easing::EaseInOut,
            ),
            camera_y: timeline!(
                at 1.8 => 3.2, animate 540. => 745., Easing::EaseInOut,
                at 4.2 => 5.2, animate 745. => 385., Easing::EaseInOut,
                at 6.0 => 6.9, animate 385. => 500., Easing::EaseInOut,
                at 9.0 => 10.2, animate 500. => 540., Easing::EaseInOut,
            ),
            zoom: timeline!(
                at 1.8 => 3.2, animate 1.0 => 2.3, Easing::EaseInOut,
                at 4.2 => 5.2, animate 2.3 => 2.0, Easing::EaseInOut,
                at 6.0 => 6.9, animate 2.0 => 1.12, Easing::EaseInOut,
                at 7.5, animate 1.12 => 1.3,
                    Easing::Spring { mass: 1.0, stiffness: 120.0, damping: 18.0 },
                at 9.0 => 10.2, animate 1.3 => 1.0, Easing::EaseInOut,
            ),
            acting: pelican::Acting::new(),
        }
    }
}

impl Default for Pelican {
    fn default() -> Self {
        Self::new()
    }
}

impl Video for Pelican {
    const FPS: usize = 60;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(12.)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([
            AudioTrack::new("music.flac", Second(0.)..Eof)
                .gain_db(-3.)
                .fade_out(0.6),
            AudioTrack::new("bell.flac", Second(BELL as f32)..Eof).gain_db(-9.),
            AudioTrack::new("splash.flac", Second(LEAP as f32)..Eof)
                .gain_db(-9.)
                .pan(0.4),
            AudioTrack::new("gulp.flac", Second(GULP as f32)..Eof).gain_db(-6.),
            AudioTrack::new("whoosh.flac", Second(WHEELIE as f32 - 0.1)..Eof).gain_db(-8.),
        ])
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = f64::from(frame.seconds());
        let camera = Camera {
            x: f64::from(frame.animate(&self.camera_x)),
            y: f64::from(frame.animate(&self.camera_y)),
            zoom: f64::from(frame.animate(&self.zoom)),
        };
        let pose = self.acting.pose(&frame);

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080"
                 width={Self::WIDTH} height={Self::HEIGHT}
                 stroke-linecap="round" stroke-linejoin="round">
                {seaside::gradients()}
                {pelican::gradients()}
                {seaside::behind(t, camera)}
                <g transform={camera.layer(1.)}>
                    {seaside::splash(t)}
                    {pelican::draw(&pose)}
                    {seaside::dust(t)}
                    {seaside::feather(t)}
                </g>
                {seaside::in_front(t, camera)}
            </svg>
        )
    }
}
