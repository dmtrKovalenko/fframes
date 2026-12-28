//! The number station UVB-76 and the bingo card he posted for it.

use std::fmt::Write;

use fframes::{
    Color, Duration, FFramesContext, Frame, Scene, Svgr, Transform, animation::Easing, svgr,
};

use crate::{
    art::{WHITE, YELLOW, headline},
    handholding::{TRACK_RADIUS, TRACK_Y},
    widest::LINE_Y,
};

/// His predictions for the next broadcasts, the first variant of each line.
const PICKS: [&str; 5] = [
    "7487 7999",
    "4372 7356",
    "9434 4997",
    "9838 1865",
    "3052 9507",
];
// The ring ends as the track of the next scene, with the literals of the timelines below.
const _: () = assert!(TRACK_Y == 800. && TRACK_RADIUS == 270.);
const FIRST_ROW: f32 = 700.;
const ROW: f32 = 112.;

/// The buzzer: a bit more than a second of noise, a pause, again.
fn buzz(t: f32) -> String {
    (0..=360).fold(String::new(), |mut path, i| {
        let x = i as f32 * 3.;
        let clock = t - (1080. - x) / 900. + 0.7;
        let beat = clock.rem_euclid(1.5);
        let gate = if clock > 0.8 && beat < 0.95 {
            (beat * 14.).min((0.95 - beat) * 14.).min(1.)
        } else {
            0.
        };
        let noise = (x * 0.9).sin() * 0.6 + (x * 2.3 + clock * 9.).sin() * 0.4;
        let _ = write!(
            path,
            "{}{x} {}",
            if i == 0 { 'M' } else { 'L' },
            noise * gate * 170.
        );
        path
    })
}

#[derive(Debug)]
pub struct Bingo;

impl Scene for Bingo {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(6.6)
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        let rows = PICKS
            .iter()
            .enumerate()
            .map(|(i, pick)| {
                let y = FIRST_ROW + i as f32 * ROW;
                let drawn = ((t - 3.0 - i as f32 * 0.28) / 0.24).clamp(0., 1.);
                // The last mark leaves the card as the track of the next scene.
                let mark = (drawn > 0. && (i < 4 || t < 5.7)).then(|| {
                    svgr!(<ellipse cx="590" cy={y - 26.} rx="290" ry="50" fill="none" stroke="#f0142d" stroke-width="12"
                        stroke-dasharray="1240" stroke-dashoffset={1240. * (1. - drawn)} />)
                });
                svgr!(
                    <g>
                        <text x="190" y={y} font-family="Handjet" font-weight="700" font-size="76" fill="#7a7466">{format!("№{}", i + 1)}</text>
                        <text x="347" y={y} font-family="Press Start 2P" font-size="54" fill="#0b0b14">{*pick}</text>
                        {mark}
                    </g>
                )
            })
            .collect::<Vec<_>>();
        let stamp = (t > 4.6).then(|| {
            svgr!(
                <g transform={frame.animate(fframes::timeline!(
                    at 4.6, animate Transform::translate(0, -40) => Transform::translate(0, 0),
                        Easing::Spring { mass: 1.0, stiffness: 500.0, damping: 24.0 },
                ))}>
                    <g transform="rotate(-6 640 1240)">
                        <rect x="330" y="1180" width="620" height="116" fill="#f0142d" />
                        <text x="640" y="1266" text-anchor="middle" font-family="Handjet" font-weight="700" font-size="88" fill="#fff">"«можете скрінити»"</text>
                    </g>
                </g>
            )
        });
        let card = (t > 1.9).then(|| {
            svgr!(
                <g transform={frame.animate(fframes::timeline!(
                    at 1.95, animate Transform::translate(0, 1000) => Transform::translate(0, 0),
                        Easing::Spring { mass: 1.0, stiffness: 130.0, damping: 18.0 },
                    at 5.75 => 6.2, animate Transform::translate(0, 0) => Transform::translate(0, 1000), Easing::EaseIn,
                ))}>
                    <path d="M140 440 h800 v780 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 l-40 24 l-40 -24 z" fill="#fff6dc" />
                    <text x="190" y="560" font-family="Press Start 2P" font-size="50" fill="#0b0b14">"УВБ-76 бінго"</text>
                    <path d="M190 596 H890" stroke="#0b0b14" stroke-width="8" stroke-dasharray="16 12" />
                    {rows}
                    {stamp}
                </g>
            )
        });
        let ring = (t >= 5.7).then(|| {
            svgr!(<ellipse cx="540" fill="none" stroke="#f0142d" stroke-width="14"
                cy={frame.animate(fframes::timeline!(at 5.7 => 6.4, animate 1122.0 => 800.0, Easing::EaseInOut))}
                rx={frame.animate(fframes::timeline!(at 5.7 => 6.4, animate 290.0 => 270.0, Easing::EaseInOut))}
                ry={frame.animate(fframes::timeline!(at 5.7 => 6.4, animate 50.0 => 270.0, Easing::EaseInOut))} />)
        });
        let line_y = frame.animate(&fframes::timeline!(
            at 1.9 => 2.4, animate 0.0_f32 => -190.0, Easing::EaseInOut,
        ));

        svgr!(
            <g>
                <rect width="1080" height="1350" fill={frame.animate(fframes::timeline!(
                    at 5.9 => 6.5, animate Color::hex("#0b0b14") => Color::hex("#00e0e6"), Easing::EaseInOut,
                ))} />
                <g transform={Transform::translate(0., LINE_Y + line_y)} opacity={frame.animate(fframes::timeline!(
                    at 5.6 => 5.9, animate 1.0 => 0.0, Easing::EaseIn,
                ))}>
                    <path d={buzz(t)} fill="none" stroke="#00e64d" stroke-width="6" stroke-linejoin="round" />
                </g>
                {headline("УВБ-76:", 190., 150., YELLOW, t, 0.15, 2.0)}
                {headline("радіо Судного дня", 330., 150., WHITE, t, 0.4, 2.0)}
                {headline("Він грає з ним", 190., 150., WHITE, t, 2.1, 5.8)}
                {headline("у бінго", 330., 150., YELLOW, t, 2.45, 5.8)}
                {card}
                {ring}
            </g>
        )
    }
}
