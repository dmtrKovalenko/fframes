//! The signal path from his post: ARM → DSP → IQ → Osmocom → IQ → DSP → ARM.

use std::fmt::Write;

use fframes::{Duration, FFramesContext, Frame, Scene, Svgr, Transform, animation::Easing, svgr};

use crate::art::{CYAN, WHITE, YELLOW, envelope};

const NODES: [&str; 7] = ["ARM", "DSP", "IQ", "Osmocom", "IQ", "DSP", "ARM"];
const STEP: f32 = 470.;
/// Where on the screen the camera holds the signal.
const FOCUS: f32 = 860.;

fn node(i: usize) -> (f32, f32) {
    (
        if i.is_multiple_of(2) { 310. } else { 770. },
        i as f32 * STEP,
    )
}

/// The trace turns twice between two chips. Returns its corners.
fn corners(i: usize) -> [(f32, f32); 4] {
    let (a, b) = (node(i), node(i + 1));
    let middle = f32::midpoint(a.1, b.1);
    [a, (a.0, middle), (b.0, middle), b]
}

fn distance(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs()
}

/// Appends the trace up to `progress` to `path` and returns its end.
fn trace(progress: f32, path: &mut String) -> (f32, f32) {
    let mut at = node(0);
    let _ = write!(path, "M{} {}", at.0, at.1);
    for i in 0..NODES.len() - 1 {
        let part = (progress - i as f32).clamp(0., 1.);
        let points = corners(i);
        let mut left = part * points.windows(2).map(|p| distance(p[0], p[1])).sum::<f32>();
        for pair in points.windows(2) {
            let length = distance(pair[0], pair[1]);
            if left <= 0. {
                break;
            }
            let k = (left / length).min(1.);
            at = (
                pair[0].0 + (pair[1].0 - pair[0].0) * k,
                pair[0].1 + (pair[1].1 - pair[0].1) * k,
            );
            left -= length;
            let _ = write!(path, "L{} {}", at.0, at.1);
        }
    }
    at
}

fn sine(phase: f32) -> String {
    (0..=60).fold(String::new(), |mut path, i| {
        let x = i as f32 * 4. - 120.;
        let y = 52. * (x / 20. + phase).sin() * (1. - (x / 124.).powi(2));
        let _ = write!(path, "{}{x} {y}", if i == 0 { 'M' } else { 'L' });
        path
    })
}

/// The message changes its form between the chips.
fn signal(progress: f32) -> Svgr<'static> {
    match progress as usize {
        0 | 5 => envelope(12.),
        1 | 4 => {
            let shift = (progress * 24.) as u32;
            let bits: String = (0..5)
                .map(|i| {
                    char::from(b'0' + (0b1011_0010_1101_u32.rotate_right(shift + i) & 1) as u8)
                })
                .collect();
            svgr!(
                <g>
                    <rect x="-150" y="-44" width="300" height="88" fill="#0b0b14" />
                    <text x="-124" y="26" font-family="Press Start 2P" font-size="50" fill="#00e64d">{bits}</text>
                </g>
            )
        }
        _ => {
            let phase = progress * 24.;
            svgr!(
                <g>
                    <rect x="-140" y="-70" width="280" height="140" fill="#0b0b14" />
                    <path d={sine(phase)} fill="none" stroke="#ffe500" stroke-width="10" />
                    <path d={sine(phase + std::f32::consts::FRAC_PI_2)} fill="none" stroke="#ff4fd8" stroke-width="10" />
                </g>
            )
        }
    }
}

fn chip(i: usize, progress: f32) -> Svgr<'static> {
    let name = NODES[i];
    let (x, y) = node(i);
    let active = (progress - i as f32).abs() < 0.16;
    let (face, ink) = if active {
        (CYAN, "#0b0b14")
    } else {
        ("#0b0b14", WHITE)
    };
    let tower = i == 3;
    let half = if tower { 200. } else { 150. };
    let size = if tower { 48. } else { 64. };
    let pins = (0..5)
        .map(|pin| {
            let y = -76. + pin as f32 * 33.;
            svgr!(<g>
                <rect x={-half - 26.} y={y} width="26" height="18" fill="#c3cbff" />
                <rect x={half} y={y} width="26" height="18" fill="#c3cbff" />
            </g>)
        })
        .collect::<Vec<_>>();
    let text_x = -(name.chars().count() as f32) * size / 2.;
    svgr!(
        <g transform={Transform::translate(x, y)}>
            {pins}
            <rect x={-half} y="-100" width={half * 2.} height="200" fill={face} />
            <text x={text_x} y={size / 2.} font-family="Press Start 2P" font-size={size} fill={ink}>{name}</text>
        </g>
    )
}

/// The board with the signal at `progress` chips, and the month counter above it.
pub fn stack(progress: f32, month: usize) -> Svgr<'static> {
    let mut full = String::new();
    trace(6., &mut full);
    let mut done = String::new();
    let (x, y) = trace(progress, &mut done);
    let camera = FOCUS - progress * STEP;
    let chips = (0..NODES.len())
        .filter(|i| (-200. ..1600.).contains(&(camera + node(*i).1)))
        .map(|i| chip(i, progress))
        .collect::<Vec<_>>();
    svgr!(
        <g>
            <rect width="1080" height="1350" fill="#0a1fd1" />
            <g transform={Transform::translate(0., camera)}>
                <path d={full} fill="none" stroke="#3c50f5" stroke-width="22" />
                <path d={done} fill="none" stroke={YELLOW} stroke-width="22" />
                <g transform={Transform::translate(x, y)}>{signal(progress.min(5.99))}</g>
                {chips}
            </g>
            <rect width="1080" height="360" fill="#0a1fd1" />
            <text x="80" y="130" font-family="Handjet" font-weight="700" font-size="80" fill="#fff">"bookazoid_ емулює Nokia 6600"</text>
            <text x="80" y="310" font-family="Handjet" font-weight="700" font-size="220" fill="#ffe500">{format!("Місяць {month}")}</text>
        </g>
    )
}

#[derive(Debug)]
pub struct Uplink;

impl Scene for Uplink {
    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(4.9)
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        let progress = frame.animate(&fframes::timeline!(
            at 0.6 => 1.4, animate 0.0_f32 => 1.0, Easing::EaseInOut,
            at 1.7 => 2.5, animate 1.0 => 2.0, Easing::EaseInOut,
            at 2.8 => 3.6, animate 2.0 => 3.0, Easing::EaseInOut,
        ));
        let rings = (0..3)
            .filter_map(|i| {
                let age = t - 3.6 - i as f32 * 0.22;
                (age > 0.).then(|| {
                    svgr!(<circle cx="770" cy={FOCUS} r={110. + age * 900.} fill="none" stroke="#00e0e6" stroke-width="16" />)
                })
            })
            .collect::<Vec<_>>();
        svgr!(
            <g>
                {stack(progress, 1 + (t / 1.2).min(3.) as usize)}
                {rings}
                // The last ring is the darkness of the next scene.
                <circle cx="770" cy={FOCUS} fill="#0b0b14" r={frame.animate(fframes::timeline!(
                    at 4.3 => 4.9, animate 0.5 => 1300.0, Easing::EaseIn,
                ))} />
            </g>
        )
    }
}
