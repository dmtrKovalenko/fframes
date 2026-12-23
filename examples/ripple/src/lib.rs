//! Two butterfly koi circle a pond. A falling petal reveals their Bézier handles,
//! and a second petal brings the color back.

mod drawing;
mod koi;
mod pond;

use std::f64::consts::TAU;

use fframes::{
    AudioMap,
    AudioTimestamp::{Eof, Second},
    AudioTrack, Color, Duration, FFramesContext, FadeCurve, Frame, Svgr, Video, include_media_dir,
    svgr,
};
use kurbo::{Point, Vec2};

use crate::drawing::{GOLD, LIGHT, Layer, Style, dot, glint, layers, noise, ring, smoothstep};
use crate::koi::{Coat, Koi};

include_media_dir!(pub struct RippleMedia, "examples/ripple/media", stereo);

const SECONDS: f64 = 12.0;
const REVEAL_SECONDS: f64 = 1.3;
const TO_INK: Splash = Splash {
    at: 3.65,
    center: Point::new(513., 600.),
};
const TO_PAINT: Splash = Splash {
    at: 7.90,
    center: Point::new(615., 746.),
};

/// A 12-second loop with a stereo score.
#[derive(Debug)]
pub struct Ripple;

impl Video for Ripple {
    const FPS: usize = 48;
    const WIDTH: usize = 1080;
    const HEIGHT: usize = 1350;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(SECONDS as f32)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([AudioTrack::new("ripples.flac", Second(0.)..Eof)
            .gain_db(-4.5)
            .fade_curve(FadeCurve::Linear)
            .fade_in(0.008)
            .fade_out(0.008)])
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let time = f64::from(frame.seconds());
        let angle = TAU * time / SECONDS;
        let koi = [Koi::new(Coat::Gold, angle), Koi::new(Coat::Red, angle)];
        let pond = |style| pond::draw(time, angle, &koi, style);
        let (drop, before, after) = if time < TO_PAINT.at {
            (TO_INK, Style::Paint, Style::Ink)
        } else {
            (TO_PAINT, Style::Ink, Style::Paint)
        };
        let age = time - drop.at;
        let view = if age <= 0. {
            pond(before)
        } else if age >= REVEAL_SECONDS {
            pond(after)
        } else {
            drop.reveal(age, pond(before), pond(after))
        };

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1080 1350"
                 width={Self::WIDTH} height={Self::HEIGHT} stroke-linecap="round" stroke-linejoin="round">
                <defs>
                    {drawing::gradients()}
                    {pond::PLANTS.clone()}
                    {koi[0].clip()}
                    {koi[1].clip()}
                </defs>
                {view}
                {TO_INK.petal(time, Style::Paint)}
                {TO_PAINT.petal(time, Style::Ink)}
                <g transform="translate(979 1230) rotate(-3)" opacity=".96">
                    <rect width="58" height="64" rx="6" fill="#bc3529" stroke="#ffda97" stroke-width="2"/>
                    <path fill="none" stroke="#fff0c9" stroke-width="5"
                          d="M30 13Q20 10 19 25L16 50 M48 13Q38 10 37 25L34 50 M11 28H45"/>
                </g>
            </svg>
        )
    }
}

/// A petal hitting the water. The reveal sits above the zooming pond in screen space.
#[derive(Clone, Copy)]
struct Splash {
    at: f64,
    center: Point,
}

impl Splash {
    fn reveal(self, age: f64, outside: Layer, inside: Layer) -> Layer {
        let radius = 1070. * (1. - (1. - age / REVEAL_SECONDS).powi(2));
        let spray = layers(0..186, |i| {
            let angle = noise(i + 73) * TAU;
            let distance = radius * (0.98 + 0.15 * (noise(i + 962) - 0.5));
            let p = self.center + Vec2::from_angle(angle) * distance;
            svgr!(
                {dot(p, 3.6 * noise(i + 32), GOLD, 0.78)}
                {(i % 13 == 0).then(|| glint(p, 17. * (age * 9. + angle).sin()))}
            )
        });
        svgr!(
            {outside}
            <clipPath id="tide"><circle cx={self.center.x} cy={self.center.y} r={radius}/></clipPath>
            <g clip-path="url(#tide)">{inside}</g>
            {ring(self.center, radius, GOLD, 38., 0.16)}
            {ring(self.center, radius, LIGHT, 3., 0.99)}
            {ring(self.center, radius - 9., LIGHT, 1.6, 0.63)}
            {ring(self.center, radius - 37., GOLD, 1.6, 0.6)}
            {spray}
        )
    }

    fn petal(self, time: f64, style: Style) -> Layer {
        let age = time - self.at;
        if !(-1.48..3.45).contains(&age) {
            return Layer::empty();
        }
        let height = (-age / 1.48).max(0.);
        let drift = age.max(0.);
        let direction = style.pick(1., -1.);
        let sway = 163. * (height * 8.).sin() * height.sqrt();
        let p = self.center
            + (
                direction * (height * 380. + sway + drift * 29.),
                -(self.center.y + 160.) * height + drift * 13.,
            );
        let rotation = direction * (height * 360. + drift * 23.) + 32.;
        let opacity = 0.53 * smoothstep((2.55 - age) / 2.4);
        let rings: Layer = (0..4)
            .map(|i| age - 0.18 * f64::from(i))
            .filter(|&t| t > 0. && opacity > 0.)
            .map(|t| ring(self.center, t.sqrt() * 134., LIGHT, 2.2, opacity))
            .collect();
        svgr!(
            {rings}
            <g opacity={smoothstep((3.45 - age) / 1.2)}>
                {pond::petal(p, rotation, 1.1 + 3.1 * height * height, style)}
                {glint(self.center, 66. * (-age.abs() * 10.).exp())}
            </g>
        )
    }
}
