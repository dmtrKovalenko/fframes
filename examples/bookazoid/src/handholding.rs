//! His verdict on AI agents: one loves the process, one the result, both need a hand to hold.

use std::sync::LazyLock;

use fframes::{Duration, FFramesContext, Frame, Scene, Svgr, Transform, animation::Easing, svgr};

use crate::art::{INK, RED, headline, pixels};

pub const TRACK_Y: f32 = 800.;
pub const TRACK_RADIUS: f32 = 270.;
const GROUND: f32 = 1130.;

const CRITTER: [&str; 8] = [
    "..########..",
    "..########..",
    "..#o####o#..",
    "###o####o###",
    "############",
    "..########..",
    "..########..",
    "..########..",
];
const LEGS: [[&str; 2]; 2] = [
    ["..#.#..#.#..", "..#.#..#.#.."],
    ["..#.#..#.#..", "...#....#..."],
];
const MAN: [&str; 17] = [
    "....hhhhhh....",
    "...hhhhhhhh...",
    "...hffffffh...",
    "...ffoffoff...",
    "...ffffffff...",
    "....ffffff....",
    ".....ffff.....",
    "...jjjjjjjj...",
    "..jjjjjjjjjj..",
    "..jjjjjjjjjj..",
    "..jjjjjjjjjj..",
    "..jjjjjjjjjj..",
    "..jjjjjjjjjj..",
    "..jjjjjjjjjj..",
    "...jjjjjjjj...",
    "...pppppppp...",
    "...ppp..ppp...",
];
const MAN_LEGS: [[&str; 5]; 2] = [
    [
        "...ppp..ppp...",
        "...ppp..ppp...",
        "...ppp..ppp...",
        "...ppp..ppp...",
        "...oooo.oooo..",
    ],
    [
        "..ppp....ppp..",
        "..ppp....ppp..",
        ".ppp......ppp.",
        ".ppp......ppp.",
        ".oooo.....oooo",
    ],
];

struct Sprites {
    critter: [String; 2],
    critter_legs: [String; 2],
    man: Vec<(char, String)>,
    man_legs: [[String; 2]; 2],
}

static SPRITES: LazyLock<Sprites> = LazyLock::new(|| Sprites {
    critter: ['#', 'o'].map(|ink| pixels(&CRITTER, ink, 14.)),
    critter_legs: LEGS.map(|legs| pixels(&legs, '#', 14.)),
    man: "hfojp"
        .chars()
        .map(|ink| (ink, pixels(&MAN, ink, 22.)))
        .collect(),
    man_legs: MAN_LEGS.map(|legs| ['p', 'o'].map(|ink| pixels(&legs, ink, 22.))),
});

/// An agent standing on the origin, 168 units wide and 140 high.
fn critter(color: &'static str, step: usize) -> Svgr<'static> {
    svgr!(
        <g transform="translate(-84,-140)">
            <path d={SPRITES.critter[0].as_str()} fill={color} />
            <path d={SPRITES.critter[1].as_str()} fill="#fff" />
            <g transform="translate(0,112)"><path d={SPRITES.critter_legs[step].as_str()} fill={color} /></g>
        </g>
    )
}

fn man(step: usize) -> Svgr<'static> {
    let parts = SPRITES
        .man
        .iter()
        .map(|(ink, path)| {
            let fill = match ink {
                'h' => "#3a2413",
                'f' => "#ffc79a",
                'j' => "#ffe500",
                'p' => "#0a1fd1",
                _ => INK,
            };
            svgr!(<path d={path.as_str()} fill={fill} />)
        })
        .collect::<Vec<_>>();
    let [legs, shoes] = &SPRITES.man_legs[step];
    svgr!(
        <g transform="translate(-154,-484)">
            {parts}
            <g transform="translate(0,374)">
                <path d={legs.as_str()} fill="#0a1fd1" />
                <path d={shoes.as_str()} fill="#0b0b14" />
            </g>
        </g>
    )
}

const CODEX: &str = "#0b0b14";
const CLAUDE: &str = "#d9623b";

fn process(t: f32) -> Svgr<'static> {
    let degrees = (t + 0.2) * 210.;
    let (sin, cos) = degrees.to_radians().sin_cos();
    let place = format!(
        "translate({} {}) rotate({})",
        540. + TRACK_RADIUS * sin,
        TRACK_Y - TRACK_RADIUS * cos,
        degrees
    );
    svgr!(
        <g>
            <circle cx="540" cy={TRACK_Y} r={TRACK_RADIUS} fill="none" stroke={RED} stroke-width="14" />
            <g transform={place}>{critter(CODEX, (t * 9.) as usize % 2)}</g>
        </g>
    )
}

/// Runs in its own time: the agent pulls the finish line to itself.
fn result(frame: &Frame, t: f32) -> Svgr<'static> {
    let flag = frame.animate(&fframes::timeline!(
        at 3.05 => 3.35, animate 900.0_f32 => 400.0, Easing::EaseIn,
    ));
    let done = (t > 3.45).then(|| {
        svgr!(
            <g>
                <path d="M120 650 h330 v130 h-180 l-30 40 v-40 h-120 z" fill="#fff" />
                <text x="154" y="748" font-family="Handjet" font-weight="700" font-size="110" fill="#0b0b14">"Готово!"</text>
            </g>
        )
    });
    svgr!(
        <g>
            <rect x="0" y={GROUND} width="1080" height="14" fill="#0b0b14" />
            <path d="M400 1160 H900" stroke="#0b0b14" stroke-width="10" stroke-dasharray="30 24" />
            <g transform={Transform::translate(flag, GROUND)}>
                <rect x="-7" y="-300" width="14" height="300" fill="#0b0b14" />
                <rect x="7" y="-300" width="180" height="120" fill="#fff" />
                <path d="M7 -300h45v40h-45zM97 -300h45v40h-45zM52 -260h45v40h-45zM142 -260h45v40h-45zM7 -220h45v40h-45zM97 -220h45v40h-45z" fill="#0b0b14" />
            </g>
            <g transform={Transform::translate(240., GROUND)}>{critter(CLAUDE, 0)}</g>
            {done}
        </g>
    )
}

fn walk(frame: &Frame, t: f32) -> Svgr<'static> {
    let x = frame.animate(&fframes::timeline!(
        at 4.6 => 5.9, animate -480.0_f32 => 540.0, Easing::EaseOut,
        at 6.7 => 7.5, animate 540.0 => 1560.0, Easing::EaseIn,
    ));
    let step = (t * 5.) as usize % 2;
    let bob = step as f32 * -8.;
    // One is dragged behind, the other already runs ahead.
    let lag = (t * 7.).sin() * 14.;
    let (codex, claude) = (-330. + lag, 330. - lag);
    svgr!(
        <g>
            <rect x="0" y={GROUND} width="1080" height="14" fill="#0b0b14" />
            <g transform={Transform::translate(x, GROUND)}>
                <g transform={Transform::translate(codex, -bob - 8.)}>{critter(CODEX, step)}</g>
                <g transform={Transform::translate(claude, -bob - 8.)}>{critter(CLAUDE, 1 - step)}</g>
                <path d={format!("M-105 {} L{} -80 M105 {} L{} -80", bob - 290., codex + 80., bob - 290., claude - 80.)}
                    fill="none" stroke="#ffe500" stroke-width="42" />
                <rect x={codex + 60.} y="-102" width="44" height="44" fill="#ffc79a" />
                <rect x={claude - 104.} y="-102" width="44" height="44" fill="#ffc79a" />
                <g transform={Transform::translate(0., bob)}>{man(step)}</g>
            </g>
        </g>
    )
}

#[derive(Debug)]
pub struct HandHolding;

impl Scene for HandHolding {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(7.4)
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        // One camera pans over three stages.
        let camera = frame.animate(&fframes::timeline!(
            at 2.0 => 2.5, animate 0.0_f32 => -1080.0, Easing::EaseInOut,
            at 4.2 => 4.7, animate -1080.0 => -2160.0, Easing::EaseInOut,
        ));
        let stage = |i: usize, content: Svgr<'a>| svgr!(<g transform={Transform::translate(camera + i as f32 * 1080., 0.)}>{content}</g>);
        svgr!(
            <g>
                <rect width="1080" height="1350" fill="#00e0e6" />
                {(t < 2.5).then(|| stage(0, process(t)))}
                {(2.0..4.7).contains(&t).then(|| stage(1, result(&frame, t)))}
                {(t > 4.2).then(|| stage(2, walk(&frame, t)))}
                {headline("Codex думає, що", 190., 150., INK, t, 0.0, 2.2)}
                {headline("ціль — це процес", 330., 150., INK, t, 0.35, 2.2)}
                {headline("Claude думає, що", 190., 144., INK, t, 2.25, 4.4)}
                {headline("ціль — це результат", 330., 126., INK, t, 2.6, 4.4)}
                {headline("Обох треба", 190., 150., INK, t, 4.5, 99.)}
                {headline("вести за руку", 330., 150., INK, t, 4.8, 99.)}
            </g>
        )
    }
}
