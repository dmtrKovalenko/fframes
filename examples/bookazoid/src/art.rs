//! Palette, type and pixel sprites shared by the scenes.

use std::fmt::Write;

use fframes::{Svgr, svgr};

// The bright half of the ZX Spectrum palette.
pub const YELLOW: &str = "#ffe500";
pub const BLUE: &str = "#0a1fd1";
pub const CYAN: &str = "#00e0e6";
pub const RED: &str = "#f0142d";
pub const GREEN: &str = "#00e64d";
pub const WHITE: &str = "#ffffff";
pub const INK: &str = "#0b0b14";

pub const LEFT: f32 = 80.;

/// The part of `text` that a typist reached `t` seconds after starting.
pub fn typed(text: &str, t: f32, per_second: f32) -> String {
    text.chars()
        .take((t * per_second).max(0.) as usize)
        .collect()
}

/// A line of the headline, typed from `start` and cut at `end`.
pub fn headline(
    text: &str,
    y: f32,
    size: f32,
    fill: &'static str,
    t: f32,
    start: f32,
    end: f32,
) -> Svgr<'static> {
    if t < start || t >= end {
        return Svgr::empty();
    }
    let text = typed(text, t - start + 0.03, 45.);
    svgr!(<text x={LEFT} y={y} font-family="Handjet" font-weight="700" font-size={size} fill={fill}>{text}</text>)
}

/// Path of the cells of a sprite that hold `ink`, `cell` units each.
pub fn pixels(rows: &[&str], ink: char, cell: f32) -> String {
    let mut path = String::new();
    for (y, row) in rows.iter().enumerate() {
        for (x, _) in row.chars().enumerate().filter(|(_, c)| *c == ink) {
            let (x, y) = (x as f32 * cell, y as f32 * cell);
            // The overlap hides seams between cells of a scaled sprite.
            let side = cell + 0.4;
            let _ = write!(path, "M{x} {y}h{side}v{side}h-{side}z");
        }
    }
    path
}

pub const ENVELOPE: [&str; 10] = [
    "##############",
    "##oooooooooo##",
    "#o#oooooooo#o#",
    "#oo#oooooo#oo#",
    "#ooo#oooo#ooo#",
    "#oooo####oooo#",
    "#oooooooooooo#",
    "#oooooooooooo#",
    "#oooooooooooo#",
    "##############",
];

/// The SMS, centered on the origin.
pub fn envelope(cell: f32) -> Svgr<'static> {
    let (x, y) = (-7. * cell, -5. * cell);
    svgr!(
        <g transform={fframes::Transform::translate(x, y)}>
            <path d={pixels(&ENVELOPE, 'o', cell)} fill="#ffffff" />
            <path d={pixels(&ENVELOPE, '#', cell)} fill="#0b0b14" />
        </g>
    )
}
