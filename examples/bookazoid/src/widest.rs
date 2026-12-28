//! "Огидно найширший R-Type у світі": the window grows until the game is a hairline.

use std::{fmt::Write, sync::LazyLock};

use fframes::{Duration, FFramesContext, Frame, Scene, Svgr, Transform, animation::Easing, svgr};

use crate::art::{CYAN, GREEN, WHITE, YELLOW, headline, pixels};

const CELL: f32 = 10.;
const GAME_HEIGHT: f32 = 600.;
/// Width of the game at the end, in its own units.
const GAME_WIDTH: f32 = 1080. / END_SCALE;
const END_SCALE: f32 = 0.06;
/// Screen height of the middle of the game. The next scene draws its signal there.
pub const LINE_Y: f32 = 800.;

const SHIP: [&str; 9] = [
    "..###...........",
    "...####.........",
    "#..######oo.....",
    "##.#######ooo...",
    "################",
    "##.##########...",
    "#..########.....",
    "...###..........",
    "..##............",
];
const DRONE: [&str; 9] = [
    "..#####..",
    ".#######.",
    "##oo#oo##",
    "##oo#oo##",
    "#########",
    ".#######.",
    "#.#.#.#.#",
    "#.#...#.#",
    ".#.....#.",
];
const BOSS: [&str; 13] = [
    "......#######",
    "....#########",
    "...####ooo###",
    "..####ooooo##",
    "######oo.oo##",
    "#..###ooooo##",
    "....###ooo###",
    "#..##########",
    "#############",
    "..###########",
    "....##.##.###",
    "...##..##..##",
    "..##..##...##",
];

struct Sprites {
    ship: [String; 2],
    drone: [String; 2],
    boss: [String; 2],
    cave: String,
    stars: String,
}

static SPRITES: LazyLock<Sprites> = LazyLock::new(|| {
    let both = |rows: &[&str], cell| [pixels(rows, '#', cell), pixels(rows, 'o', cell)];
    let mut cave = String::new();
    let mut stars = String::new();
    let mut seed = 76_u32;
    let mut random = |below: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 16) % below
    };
    for i in 0..460 {
        let x = i as f32 * 50.;
        let (top, bottom) = ((2 + random(6)) * 10, (3 + random(8)) * 10);
        let _ = write!(cave, "M{x} 0h51v{top}h-51zM{x} 600h51v-{bottom}h-51z");
        let (dx, y) = (random(40), 120 + random(36) * 10);
        let _ = write!(stars, "M{} {y}h6v6h-6z", x + dx as f32);
    }
    Sprites {
        ship: both(&SHIP, CELL),
        drone: both(&DRONE, CELL),
        boss: both(&BOSS, 40.),
        cave,
        stars,
    }
});

fn sprite(
    shape: &'static [String; 2],
    x: f32,
    y: f32,
    body: &'static str,
    detail: &'static str,
) -> Svgr<'static> {
    svgr!(
        <g transform={Transform::translate(x, y)}>
            <path d={shape[0].as_str()} fill={body} />
            <path d={shape[1].as_str()} fill={detail} />
        </g>
    )
}

/// The game in its own units, from the ship on the left to the boss on the right.
fn game(t: f32, visible: f32) -> Svgr<'static> {
    const HIT_X: f32 = 470.;
    let lane = |x: f32| 250. + (x * 0.8).sin() * 26.;
    let ship_y = lane(t * 3.);
    let mut nearest = 1300.;
    let drones = (0..44)
        .filter_map(|i| {
            let x = 700. + i as f32 * 400. - t * 420.;
            if x > visible || x < HIT_X - 60. {
                return None;
            }
            let y = if i < 8 { ship_y } else { 170. + (i * 97 % 200) as f32 };
            if x < HIT_X {
                let r = 30. + (HIT_X - x);
                return Some(svgr!(<path d={format!("M{} {y}h{r}v{r}h-{r}zM{} {}h{r}v{r}h-{r}z", HIT_X - r, HIT_X + 10., y + 10. + r)} fill="#ffe500" />));
            }
            nearest = f32::min(nearest, x);
            let color = ["#ff4fd8", GREEN, "#f0142d"][i % 3];
            Some(sprite(&SPRITES.drone, x, y, color, WHITE))
        })
        .collect::<Vec<_>>();
    let shots = (0..5)
        .filter_map(|i| {
            let x = 260. + ((t * 5. + i as f32) % 5.) * 220.;
            (x < nearest).then(
                || svgr!(<rect x={x} y={ship_y + 40.} width="60" height="10" fill="#ffe500" />),
            )
        })
        .collect::<Vec<_>>();
    svgr!(
        <g>
            <g transform={Transform::translate(-t * 70., 0.)}><path d={SPRITES.stars.as_str()} fill="#7d86c8" /></g>
            <g transform={Transform::translate(-t * 260., 0.)}><path d={SPRITES.cave.as_str()} fill="#0a5bd1" /></g>
            {shots}
            {drones}
            {sprite(&SPRITES.boss, GAME_WIDTH - 620., 40., "#f0142d", YELLOW)}
            {sprite(&SPRITES.ship, 90., ship_y, WHITE, CYAN)}
        </g>
    )
}

#[derive(Debug)]
pub struct Widest;

impl Scene for Widest {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(6.8)
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        // The logarithm of the scale, so the zoom looks even.
        let scale = frame
            .animate(&fframes::timeline!(
                at 2.5 => 4.3, animate 0.0_f32 => -2.813_41, Easing::EaseInOut,
            ))
            .exp();
        let x = frame.animate(&fframes::timeline!(
            at 1.7, animate 140.0_f32 => 0.0, Easing::Spring { mass: 1.0, stiffness: 260.0, damping: 30.0 },
        ));
        let width = 1080. - 2. * x;
        let open = frame.animate(&fframes::timeline!(
            at 0.1 => 0.5, animate 0.002_f32 => 1.0, Easing::EaseOut,
            at 6.3 => 6.7, animate 1.0 => 0.17, Easing::EaseIn,
        ));
        let height = GAME_HEIGHT * scale * open;
        let labels = (t > 4.45).then(|| {
            svgr!(
                <g font-family="Handjet" font-weight="700" font-size="76" opacity={frame.animate(fframes::timeline!(
                    at 6.2 => 6.4, animate 1.0 => 0.0, Easing::EaseIn,
                ))}>
                    <path d="M40 836 v34 M1040 836 v34" stroke="#fff" stroke-width="8" />
                    <text x="40" y="940" fill="#fff">"ти"</text>
                    <text x="1040" y="940" text-anchor="end" fill="#f0142d">"бос"</text>
                    <text x="540" y="940" text-anchor="middle" fill="#ffe500">{typed_arrival(t)}</text>
                </g>
            )
        });

        svgr!(
            <g>
                <defs>
                    <clipPath id="game">
                        <rect x={x} y={LINE_Y - height / 2.} width={width} height={height.max(1.)} />
                    </clipPath>
                </defs>
                <rect width="1080" height="1350" fill="#0b0b14" />
                {headline("Поки СМС іде,", 190., 150., WHITE, t, 0.1, 2.5)}
                {headline("він робить R-Type", 330., 150., YELLOW, t, 0.75, 2.5)}
                {headline("«Огидно найширший", 190., 128., WHITE, t, 2.5, 6.3)}
                {headline("R-Type у світі»", 330., 128., YELLOW, t, 2.95, 6.3)}
                <g clip-path="url(#game)">
                    <rect width="1080" height="1350" fill="#000533" />
                    <g transform={format!("translate({x} {}) scale({scale})", LINE_Y - GAME_HEIGHT * scale / 2.)}>
                        {game(t, width / scale)}
                    </g>
                    <rect width="1080" height="1350" fill="#00e64d" opacity={frame.animate(fframes::timeline!(
                        at 6.3 => 6.7, animate 0.0 => 1.0, Easing::Linear,
                    ))} />
                </g>
                {labels}
            </g>
        )
    }
}

fn typed_arrival(t: f32) -> String {
    crate::art::typed("зустріч у четвер", t - 4.9, 24.)
}
