//! RGB waveforms of the straight RGBA8 pixels saved by `frame`, before video encoding.
use std::path::PathBuf;

use image::{Rgba, RgbaImage};
use serde::Serialize;

use super::RgbaFrame;
use crate::FFramesRendererResult;

const PANEL: u32 = 384;
const GAP: u32 = 12;
const SIDE: u32 = 48;
const TOP: u32 = 32;
const WIDTH: u32 = 2 * SIDE + 3 * PANEL + 2 * GAP;
const HEIGHT: u32 = TOP + 256 + 36;
const CHANNELS: [(&str, [u8; 3]); 3] = [
    ("R", [255, 112, 119]),
    ("G", [88, 239, 163]),
    ("B", [108, 176, 255]),
];

#[derive(Serialize)]
pub(super) struct Report {
    pub path: PathBuf,
    pub scale: &'static str,
    pub sampled_pixels: u32,
    // Counts in R, G, B order. A pixel at an endpoint need not be clipped.
    pub at_0: [u32; 3],
    pub at_255: [u32; 3],
}

// Counts by 8-bit level and channel. A frame has at most 16,384² pixels.
type Column = [[u32; 3]; 256];

fn columns(frame: &RgbaFrame) -> Vec<Column> {
    let width = frame.width as usize;
    let bins = width.min(PANEL as usize);
    let mut columns = vec![[[0; 3]; 256]; bins];
    for row in frame.pixels.as_chunks::<4>().0.chunks_exact(width) {
        for (x, &[r, g, b, a]) in row.iter().enumerate() {
            // Zero alpha can hide arbitrary RGB. Every other pixel counts once.
            if a != 0 {
                let column = &mut columns[x * bins / width];
                column[r as usize][0] += 1;
                column[g as usize][1] += 1;
                column[b as usize][2] += 1;
            }
        }
    }
    columns
}

pub(super) fn save(frame: &RgbaFrame, path: PathBuf) -> FFramesRendererResult<Report> {
    let columns = columns(frame);
    draw(&columns, frame.width, frame.height).save_png(&path)?;
    let at =
        |level: usize| std::array::from_fn(|c| columns.iter().map(|column| column[level][c]).sum());
    Ok(Report {
        path,
        scale: "full-range SDR RGB8 (0-255)",
        sampled_pixels: columns.iter().flatten().map(|counts| counts[0]).sum(),
        at_0: at(0),
        at_255: at(255),
    })
}

fn draw(columns: &[Column], width: u32, height: u32) -> RgbaFrame {
    let mut image = RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([20, 23, 30, 255]));
    let text = [196, 204, 218];
    for level in [0, 64, 128, 192, 255] {
        let y = TOP + 255 - level;
        let label = format!("{level:>3}");
        lettering(&mut image, 4, y - 7, &label, text);
        lettering(&mut image, WIDTH - SIDE + 8, y - 7, &label, text);
    }
    let caption = "RENDERED SDR RGB8   FULL 0-255";
    lettering(
        &mut image,
        (WIDTH - caption.len() as u32 * 12) / 2,
        HEIGHT - 23,
        caption,
        text,
    );

    let bins = columns.len() as u32;
    for (channel, (letter, tint)) in CHANNELS.into_iter().enumerate() {
        let left = SIDE + channel as u32 * (PANEL + GAP);
        lettering(&mut image, left + PANEL / 2 - 5, 9, letter, tint);
        for x in 0..PANEL {
            // Repeat narrow crops across the panel. Wider frames group adjacent
            // columns, which can differ in size by one when width is not divisible.
            let bin = x * bins / PANEL;
            let start = (bin * width).div_ceil(bins);
            let end = ((bin + 1) * width).div_ceil(bins);
            let capacity = u64::from(end - start) * u64::from(height);
            for (level, counts) in columns[bin as usize].iter().enumerate() {
                let count = counts[channel];
                let color = if count != 0 {
                    // Square-root density with a visible first hit. All channels
                    // and frames share the same scale, even on transparent layers.
                    let intensity = 128 + (u64::from(count) * 127 * 127 / capacity).isqrt();
                    tint.map(|v| (u64::from(v) * intensity / 255) as u8)
                } else if matches!(level, 0 | 64 | 128 | 192 | 255) {
                    [52, 59, 72]
                } else if x % (PANEL / 4) == 0 || x == PANEL - 1 {
                    [32, 37, 47]
                } else {
                    [10, 12, 17]
                };
                let [r, g, b] = color;
                image.put_pixel(left + x, TOP + 255 - level as u32, Rgba([r, g, b, 255]));
            }
        }
    }
    RgbaFrame {
        width: WIDTH,
        height: HEIGHT,
        pixels: image.into_raw(),
    }
}

// Fixed 5×7 labels keep the scale readable even in a project without fonts.
fn lettering(image: &mut RgbaImage, x: u32, y: u32, text: &str, [r, g, b]: [u8; 3]) {
    for (i, ch) in text.bytes().enumerate() {
        let rows = match ch {
            b'0' => [14, 17, 19, 21, 25, 17, 14],
            b'1' => [4, 12, 4, 4, 4, 4, 14],
            b'2' => [14, 17, 1, 2, 4, 8, 31],
            b'4' => [2, 6, 10, 18, 31, 2, 2],
            b'5' => [31, 16, 30, 1, 1, 17, 14],
            b'6' => [6, 8, 16, 30, 17, 17, 14],
            b'8' => [14, 17, 17, 14, 17, 17, 14],
            b'9' => [14, 17, 17, 15, 1, 2, 12],
            b'B' => [30, 17, 17, 30, 17, 17, 30],
            b'D' => [30, 17, 17, 17, 17, 17, 30],
            b'E' => [31, 16, 16, 30, 16, 16, 31],
            b'F' => [31, 16, 16, 30, 16, 16, 16],
            b'G' => [14, 17, 16, 23, 17, 17, 14],
            b'L' => [16, 16, 16, 16, 16, 16, 31],
            b'N' => [17, 25, 25, 21, 19, 19, 17],
            b'R' => [30, 17, 17, 30, 20, 18, 17],
            b'S' => [15, 16, 16, 14, 1, 1, 30],
            b'U' => [17, 17, 17, 17, 17, 17, 14],
            b'-' => [0, 0, 0, 31, 0, 0, 0],
            _ => {
                debug_assert_eq!(ch, b' ');
                continue;
            }
        };
        for dy in 0..14 {
            for dx in 0..10 {
                if rows[dy as usize / 2] & (16 >> (dx / 2)) != 0 {
                    image.put_pixel(x + i as u32 * 12 + dx, y + dy, Rgba([r, g, b, 255]));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plots_straight_rgb_and_counts_only_visible_pixels_at_the_endpoints() {
        let pixels = [
            [0, 0, 0, 255],
            [255, 255, 255, 255],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
            [255, 0, 0, 128],
            [16, 128, 235, 255],
            [255, 255, 255, 0],
        ];
        let frame = RgbaFrame {
            width: pixels.len() as u32,
            height: 1,
            pixels: pixels.concat(),
        };
        let path = std::env::temp_dir().join(format!("parade-{}.png", uuid::Uuid::new_v4()));
        let report = save(&frame, path).unwrap();
        assert_eq!(report.sampled_pixels, 7);
        assert_eq!(report.at_0, [3, 4, 4]);
        assert_eq!(report.at_255, [3, 2, 2]);
        let image = image::open(&report.path).unwrap().into_rgb8();
        std::fs::remove_file(report.path).unwrap();
        for (i, pixel) in pixels.iter().enumerate() {
            for (channel, (_, tint)) in CHANNELS.into_iter().enumerate() {
                let x = SIDE + channel as u32 * (PANEL + GAP) + i as u32 * PANEL / frame.width;
                for level in 0..=255u8 {
                    let plotted = image.get_pixel(x, TOP + 255 - u32::from(level)).0 == tint;
                    assert_eq!(plotted, pixel[3] != 0 && level == pixel[channel]);
                }
            }
        }
    }

    #[test]
    fn unequal_bins_preserve_solid_colors_and_single_pixel_highlights() {
        let mut frame = RgbaFrame {
            width: PANEL + 1,
            height: 2,
            pixels: [64, 128, 192, 255].repeat(2 * (PANEL as usize + 1)),
        };
        let bins = columns(&frame);
        assert_eq!(bins[0][64][0], 4);
        assert_eq!(bins[1][64][0], 2);
        let image = draw(&bins, frame.width, frame.height).into_image();
        for x in SIDE..SIDE + PANEL {
            assert_eq!(image.get_pixel(x, TOP + 255 - 64)[0], 255);
        }
        frame.pixels[0] = 255;
        frame.pixels[PANEL as usize * 4] = 255;
        let image = draw(&columns(&frame), frame.width, frame.height).into_image();
        let first = image.get_pixel(SIDE, TOP)[0];
        let last = image.get_pixel(SIDE + PANEL - 1, TOP)[0];
        assert!(first >= 128 && first < last && last < 255);
    }

    #[test]
    fn a_fully_transparent_one_pixel_crop_has_no_trace() {
        let frame = RgbaFrame {
            width: 1,
            height: 1,
            pixels: vec![42, 99, 255, 0],
        };
        let bins = columns(&frame);
        assert_eq!(bins, vec![[[0; 3]; 256]]);
        let image = draw(&bins, 1, 1).into_image();
        for channel in 0..3 {
            let left = SIDE + channel * (PANEL + GAP);
            for x in left..left + PANEL {
                for y in TOP..TOP + 256 {
                    // Grid lines are dimmer than even a single sample.
                    assert!(image.get_pixel(x, y).0[..3].iter().all(|&v| v < 100));
                }
            }
        }
    }
}
