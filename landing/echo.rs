//! Echo, the animated logo on fframes.studio.
//!
//! Save as `my-video/src/lib.rs` after `cargo fframes new my-video --yes`.
//! Run `cargo run --release -- frame 3s` for a still or `cargo run --release -- render`
//! for a seamless loop. Try changing LAYERS or the colors in the gradients.

use fframes::{
    AudioMap, Color, Duration, FFramesContext, Frame, Svgr, Transform, Video,
    animation::{AnimationRuntime, Easing},
    include_media_dir, svgr,
};

/// Size of the square canvas in pixels.
pub const WIDTH: usize = 1080;
/// The CLI uses both dimensions when it opens a GPU context.
pub const HEIGHT: usize = WIDTH;
const SECONDS: f32 = 12.0;
const LAYERS: usize = 54;

// These names match the CLI and GPU preview in the generated my-video project.
include_media_dir!(pub struct MyVideoMedia, "media");
pub use Echo as MyVideoVideo;

/// A wave of italic letters. Each layer starts a little further into the cycle.
pub struct Echo {
    easing: AnimationRuntime,
}

impl Echo {
    /// The whole scene uses vector paths, so it needs no fonts or images.
    pub fn new(_media: &MyVideoMedia, _title: &str) -> Self {
        Self {
            easing: AnimationRuntime::new(1.0, &Easing::CubicBezier(0.38, 0.0, 0.62, 1.0)),
        }
    }

    // Ease from 0 to 1 and back. Both turns have zero velocity.
    fn wave(&self, phase: f32) -> f32 {
        let triangle = 1.0 - (2.0 * phase.fract() - 1.0).abs();
        self.easing.solve(&triangle)
    }
}

impl Video for Echo {
    const WIDTH: usize = WIDTH;
    const HEIGHT: usize = HEIGHT;
    const FPS: usize = 60;
    const BACKGROUND_COLOR: Color = Color::hex("#f2f1eb");

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(SECONDS)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds() / SECONDS;
        let layers = (0..LAYERS)
            .map(|i| {
                let u = i as f32 / LAYERS.saturating_sub(1).max(1) as f32;
                let phase = t + 0.72 + 0.70 * u;
                let tilt = 31.0 - 21.0 * u.powi(4);
                let lean = 17.0 * (u - 1.0);
                let angle = lean + tilt * (2.0 * self.wave(phase + 0.361) - 1.0);
                let pose = Transform {
                    rotate: angle.into(),
                    scale: (0.87 + 0.21 * u).into(),
                    ..Transform::translate(68.0 * (u - 0.5), 24.0 * self.wave(phase) - 12.0)
                };
                let (face, edge) = if u < 0.34 {
                    ("url(#enamel)", "url(#copper)")
                } else {
                    ("url(#graphite)", "url(#silver)")
                };
                svgr!(<use href="#slice" x="-27" y="-49" transform={pose}
                       fill={face} stroke={edge} stroke-width=".36" />)
            })
            .collect::<Vec<_>>();

        // The shadow deepens as the foot of each group approaches the floor.
        let shadow = |rx, ry, x: [f32; 2], opacity: [f32; 2], shift| {
            let x = x[0] + (x[1] - x[0]) * self.wave(t + shift + 0.361);
            let alpha = opacity[0] + (opacity[1] - opacity[0]) * self.wave(t + shift);
            svgr!(<ellipse rx={rx} ry={ry} cx={x} cy="61" fill="url(#ambient)" opacity={alpha}/>)
        };

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="-71 -71 142 142"
                 width={WIDTH} height={HEIGHT}>
                <defs>
                    <path id="slice" d="
                        M5.2675 93.76Q3.7075 93.76 4.0675 92.2L16.1875 40.36Q17.2675 35.92 13.3075 35.92
                        H10.7875Q8.8675 35.92 8.8675 34.24Q8.8675 32.56 11.0275 32.56
                        Q14.7475 32.56 16.6075 31.6Q18.4675 30.64 19.0675 27.76
                        Q20.6275 20.92 23.6875 15.58Q26.7475 10.24 31.0675 7.12Q35.3875 4 40.5475 4
                        Q44.7475 4 47.3275 5.98Q49.9075 7.96 49.9075 11.44Q49.9075 14.08 48.5275 15.7
                        Q47.1475 17.32 45.1075 17.32Q42.5875 17.32 41.8075 15.88
                        Q41.0275 14.44 40.8475 12.52Q40.6675 10.6 40.0675 9.16Q39.4675 7.72 37.3075 7.72
                        Q34.5475 7.72 32.4475 10.42Q30.3475 13.12 28.6675 20.56L26.2675 31
                        Q25.9075 32.56 27.5875 32.56H37.1875Q39.4675 32.56 38.9875 34.24
                        Q38.6275 35.92 36.8275 35.92H26.3875Q25.1875 35.92 24.8275 37.12L11.9875 92.44
                        Q11.6275 93.76 10.3075 93.76Z" />
                    <radialGradient id="ambient">
                        <stop offset="0" stop-color="#534638" />
                        <stop offset=".6" stop-color="#534638" stop-opacity=".38" />
                        <stop offset="1" stop-color="#534638" stop-opacity="0" />
                    </radialGradient>
                    <linearGradient id="graphite" gradientTransform="rotate(75 .5 .5)">
                        <stop offset="0" stop-color="#444851" />
                        <stop offset="0.2" stop-color="#1a191a" />
                        <stop offset="0.4" stop-color="#090a0c" />
                        <stop offset="0.6" stop-color="#34363a" />
                        <stop offset="0.8" stop-color="#0c0e0f" />
                        <stop offset="1" stop-color="#37393d" />
                    </linearGradient>
                    <linearGradient id="silver" gradientTransform="rotate(85 .5 .5)">
                        <stop offset="0" stop-color="#fff" />
                        <stop offset="0.143" stop-color="#323035" />
                        <stop offset="0.286" stop-color="#d0cecc" />
                        <stop offset="0.429" stop-color="#222123" />
                        <stop offset="0.571" stop-color="#eee0d4" />
                        <stop offset="0.714" stop-color="#312d2f" />
                        <stop offset="0.857" stop-color="#292628" />
                        <stop offset="1" stop-color="#807d7b" />
                    </linearGradient>
                    <linearGradient id="enamel" gradientTransform="rotate(75 .5 .5)">
                        <stop offset="0" stop-color="#ff7609" />
                        <stop offset="0.25" stop-color="#971700" />
                        <stop offset="0.5" stop-color="#a42b00" />
                        <stop offset="0.75" stop-color="#701500" />
                        <stop offset="1" stop-color="#9b1d00" />
                    </linearGradient>
                    <linearGradient id="copper" gradientTransform="rotate(85 .5 .5)">
                        <stop offset="0" stop-color="#ffe8ab" />
                        <stop offset="0.143" stop-color="#ff5505" />
                        <stop offset="0.286" stop-color="#ffa046" />
                        <stop offset="0.429" stop-color="#ec4800" />
                        <stop offset="0.571" stop-color="#ff892e" />
                        <stop offset="0.714" stop-color="#dc2c01" />
                        <stop offset="0.857" stop-color="#fa4300" />
                        <stop offset="1" stop-color="#ff6e0c" />
                    </linearGradient>
                </defs>
                {shadow(52., 9.5, [5., -10.], [0.13, 0.19], 0.23)}
                {shadow(31., 5., [4., -33.], [0., 0.12], 0.03)}
                {shadow(25., 4., [23., 7.], [0., 0.18], 0.42)}
                {layers}
            </svg>
        )
    }
}
