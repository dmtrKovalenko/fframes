//! The phone: the SMS leaves it in the first scene and comes back in the last one.

use fframes::{Duration, FFramesContext, Frame, Scene, Svgr, Transform, animation::Easing, svgr};

use crate::{
    art::{BLUE, INK, YELLOW, envelope, headline, typed},
    route,
};

/// Multi-tap presses of "мяу" on a Ukrainian keypad: second, key, text on the screen.
const PRESSES: [(f32, usize, &str); 8] = [
    (0.70, 5, "м"),
    (1.05, 9, "мь"),
    (1.19, 9, "мю"),
    (1.33, 9, "мя"),
    (1.66, 6, "мяр"),
    (1.79, 6, "мяс"),
    (1.92, 6, "мят"),
    (2.05, 6, "мяу"),
];
const PRESS_SECONDS: f32 = 0.09;
const SENT_AT: f32 = 2.6;

const KEYS: [&str; 9] = [
    "", "абвг", "деєж", "иіїй", "мноп", "рсту", "фхцч", "шщ", "ьюя",
];

fn phone(screen: Svgr<'_>, pressed: Option<usize>, joystick: bool) -> Svgr<'_> {
    let keys = KEYS
        .iter()
        .enumerate()
        .map(|(i, letters)| {
            let down = pressed == Some(i + 1);
            let x = 235. + (i % 3) as f32 * 210.;
            let y = 1040. + (i / 3) as f32 * 104. + if down { 6. } else { 0. };
            let fill = if down { YELLOW } else { "#d9dce6" };
            svgr!(
                <g>
                    <rect x={x} y={y} width="190" height="86" rx="34" fill={fill} />
                    <text x={x + 30.} y={y + 63.} font-family="Handjet" font-weight="700" font-size="64" fill="#0b0b14">{(i + 1).to_string()}</text>
                    <text x={x + 74.} y={y + 56.} font-family="Handjet" font-weight="700" font-size="42" fill="#4a4e63">{*letters}</text>
                </g>
            )
        })
        .collect::<Vec<_>>();
    let stick = if joystick { YELLOW } else { "#d9dce6" };

    svgr!(
        <g>
            <path d="M300 400 H780 Q900 400 915 540 L960 1000 Q975 1200 960 1500 H120 Q105 1200 120 1000 L165 540 Q180 400 300 400 Z" fill="#23263a" />
            <path d="M320 425 H760 Q872 425 887 545 L932 1000 Q945 1200 932 1500 H148 Q135 1200 148 1000 L193 545 Q208 425 320 425 Z" fill="#343955" />
            <rect x="238" y="470" width="604" height="424" rx="26" fill="#0b0b14" />
            <rect x="258" y="490" width="564" height="384" fill="#d5f5dc" />
            {screen}
            <rect x="250" y="930" width="180" height="58" rx="29" fill="#00c945" />
            <rect x="650" y="930" width="180" height="58" rx="29" fill="#f0142d" />
            <circle cx="540" cy="958" r="52" fill="#0b0b14" />
            <circle cx="540" cy="958" r="36" fill={stick} />
            {keys}
        </g>
    )
}

fn title_bar(title: &str) -> Svgr<'static> {
    svgr!(
        <g>
            <rect x="258" y="490" width="564" height="70" fill="#0a1fd1" />
            <text x="284" y="542" font-family="Handjet" font-weight="700" font-size="52" fill="#fff">{title.to_owned()}</text>
        </g>
    )
}

#[derive(Debug)]
pub struct Send;

impl Scene for Send {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(3.4)
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        let last = PRESSES.iter().rev().find(|(at, ..)| t >= *at);
        let pressed = last
            .filter(|(at, ..)| t < at + PRESS_SECONDS)
            .map(|press| press.1);
        let text = last.map_or("", |press| press.2);
        let caret = if ((t * 2.4) as usize).is_multiple_of(2) {
            "_"
        } else {
            ""
        };
        let sent = t >= SENT_AT;
        let body = if sent {
            Svgr::empty()
        } else {
            svgr!(<text x="292" y="740" font-family="Press Start 2P" font-size="112" fill="#0b0b14">{text} {caret}</text>)
        };
        let screen = svgr!(
            <g>
                {title_bar(if sent { "Надсилання…" } else { "Нове СМС" })}
                {body}
            </g>
        );
        let letter = sent.then(|| {
            svgr!(
                <g transform={frame.animate(fframes::timeline!(
                    at 2.6 => 2.85, animate Transform::translate(540, 700) => Transform::translate(540, 730), Easing::EaseOut,
                    at 2.85 => 3.4, animate Transform::translate(540, 730) => Transform::translate(540, -160), Easing::EaseIn,
                ))}>
                    {envelope(20.)}
                </g>
            )
        });

        svgr!(
            <g>
                <rect width="1080" height="1350" fill="#ffe500" />
                {headline("Надіслати СМС", 190., 176., INK, t + 5., 0., 99.)}
                {headline("Нормальна людина: 5 секунд", 300., 88., BLUE, t, 0.45, 99.)}
                <g transform={frame.animate(fframes::timeline!(
                    at 0.0, animate Transform::translate(0, 130) => Transform::translate(0, 0),
                        Easing::Spring { mass: 1.0, stiffness: 170.0, damping: 20.0 },
                ))}>
                    {phone(screen, pressed, (SENT_AT - 0.1..SENT_AT + 0.05).contains(&t))}
                </g>
                {letter}
                // The camera follows the letter up into the emulator.
                <rect x="0" width="1080" height="1350" fill="#0a1fd1" y={frame.animate(fframes::timeline!(
                    at 3.05 => 3.4, animate -1350_i64 => 0, Easing::EaseInOut,
                ))} />
            </g>
        )
    }
}

const RISE_AT: f32 = 2.05;
const OPENED_AT: f32 = 3.5;

#[derive(Debug)]
pub struct Delivered;

impl Scene for Delivered {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(8.2)
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        let progress = frame.animate(&fframes::timeline!(
            at 0.15 => 0.7, animate 3.0_f32 => 4.0, Easing::EaseInOut,
            at 0.8 => 1.3, animate 4.0 => 5.0, Easing::EaseInOut,
            at 1.4 => 1.9, animate 5.0 => 6.0, Easing::EaseInOut,
        ));
        let stack = (t < 2.6).then(|| route::stack(progress, 5));
        if t < RISE_AT {
            return svgr!(<g>{stack}</g>);
        }

        let screen = if t < OPENED_AT {
            svgr!(
                <g>
                    {title_bar("1 нове СМС")}
                    <g transform={frame.animate(fframes::timeline!(
                        at 2.6, animate Transform::translate(540, 660) => Transform::translate(540, 715),
                            Easing::Spring { mass: 1.0, stiffness: 260.0, damping: 9.0 },
                    ))}>{envelope(20.)}</g>
                </g>
            )
        } else {
            svgr!(
                <g>
                    {title_bar("Від: bookazoid_")}
                    <text x="290" y="690" font-family="Press Start 2P" font-size="54" fill="#0b0b14">{typed("хаха,", t - OPENED_AT, 14.)}</text>
                    <text x="290" y="800" font-family="Press Start 2P" font-size="54" fill="#0b0b14">{typed("тобто мяу", t - OPENED_AT - 0.45, 14.)}</text>
                </g>
            )
        };
        let joystick = (OPENED_AT - 0.12..OPENED_AT + 0.05).contains(&t);

        svgr!(
            <g>
                {stack}
                <g transform={frame.animate(fframes::timeline!(
                    at 2.05 => 2.55, animate Transform::translate(0, 1350) => Transform::translate(0, 0), Easing::EaseInOut,
                ))}>
                    <rect width="1080" height="1350" fill="#ffe500" />
                    {phone(screen, None, joystick)}
                </g>
                {headline("Дійшло!", 270., 250., INK, t, 2.6, 5.1)}
                {headline("Воно було", 180., 150., INK, t, 5.1, 6.6)}
                {headline("того варте", 320., 150., INK, t, 5.35, 6.6)}
                {headline("@bookazoid_", 260., 198., BLUE, t, 6.6, 99.)}
            </g>
        )
    }
}
