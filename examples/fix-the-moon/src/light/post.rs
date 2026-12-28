//! From light to a picture: glow, lens and film.

use rayon::prelude::*;

use super::image::{BAND, Image, Px, add, mix, scale};
use crate::math::{hash, spread};

#[derive(Clone, Copy, Debug)]
pub struct Finish {
    pub exposure: f32,
    /// How much of the light the lens scatters, 0 to 1.
    pub bloom: f32,
    pub vignette: f32,
    /// Color fringes in the corners, in pixels.
    pub fringe: f32,
    /// Everything turns into this light, 0 to 1.
    pub white: f32,
    pub black: f32,
    pub grain: f32,
    pub frame: u32,
    /// Multiplies red, green and blue before the tone curve.
    pub tint: [f32; 3],
}

impl Default for Finish {
    fn default() -> Self {
        Self {
            exposure: 1.0,
            bloom: 0.16,
            vignette: 0.32,
            fringe: 1.1,
            white: 0.0,
            black: 0.0,
            grain: 1.0,
            frame: 0,
            tint: [1.0; 3],
        }
    }
}

/// The light a lens scatters around bright things: the sum of ever wider blurs, in half
/// the size of the picture.
pub fn bloom(image: &Image) -> Image {
    const LEVELS: usize = 7;
    // The widest levels are what fills a dark room with the light of one candle.
    const WEIGHTS: [f32; LEVELS] = [0.30, 0.22, 0.16, 0.12, 0.09, 0.07, 0.04];
    let mut first = image.half();
    // A single very bright pixel must not flicker through the whole pyramid.
    first.change(|_, _, p| {
        let peak = p[0].max(p[1]).max(p[2]);
        scale(p, 1.0 / (1.0 + peak * 0.012))
    });
    let mut levels = vec![first];
    for i in 1..LEVELS {
        levels.push(levels[i - 1].half());
    }
    let mut sum: Option<Image> = None;
    for (level, weight) in levels.iter().zip(WEIGHTS).rev() {
        let mut blurred = level.blur(1.6);
        let wide = sum.take();
        blurred.change(|x, y, p| {
            let below = wide
                .as_ref()
                .map_or([0.0; 4], |w| w.sample(x * 0.5, y * 0.5));
            add(scale(p, weight), below)
        });
        sum = Some(blurred);
    }
    sum.unwrap_or_default()
}

/// The film curve of the Academy (fit by Stephen Hill): strong light turns white, not into
/// a flat patch of one color.
#[inline]
fn film(p: [f32; 3]) -> [f32; 3] {
    let [r, g, b] = p;
    let v = [
        0.597_19 * r + 0.354_58 * g + 0.048_23 * b,
        0.076_00 * r + 0.908_34 * g + 0.015_66 * b,
        0.028_40 * r + 0.133_83 * g + 0.837_77 * b,
    ];
    let v = v.map(|v| {
        let a = v * (v + 0.024_578_6) - 0.000_090_537;
        let b = v * (0.983_729 * v + 0.432_951) + 0.238_081;
        a / b
    });
    [
        1.604_75 * v[0] - 0.531_08 * v[1] - 0.073_67 * v[2],
        -0.102_08 * v[0] + 1.108_13 * v[1] - 0.006_05 * v[2],
        -0.003_27 * v[0] - 0.072_76 * v[1] + 1.076_02 * v[2],
    ]
    .map(|v| v.clamp(0.0, 1.0))
}

/// The color of one pixel on the screen, without glow and grain.
pub fn tone(p: [f32; 3], exposure: f32) -> [u8; 3] {
    film(p.map(|c| c * exposure)).map(|v| (encode(v) * 255.0 + 0.5) as u8)
}

fn encode(v: f32) -> f32 {
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

/// The finished picture as opaque RGBA bytes.
pub fn develop(image: &Image, glow: &Image, finish: &Finish) -> Vec<u8> {
    let (w, h) = (image.width as f32, image.height as f32);
    let curve: Vec<f32> = (0..=4096)
        .map(|i| encode(i as f32 / 4096.0) * 255.0)
        .collect();
    let mut bytes = vec![0u8; image.width * image.height * 4];
    let unit = h / 1080.0;
    bytes
        .par_chunks_mut(image.width * 4 * BAND)
        .enumerate()
        .for_each(|(band, rows)| {
            for (i, out) in rows.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (ix, iy) = (i % image.width, band * BAND + i / image.width);
                let (x, y) = (ix as f32 + 0.5, iy as f32 + 0.5);
                let (dx, dy) = (x / w - 0.5, (y - h * 0.5) / w);
                let r2 = (dx * dx + dy * dy) * 4.0;
                let sharp: Px = if finish.fringe > 0.0 && r2 > 0.12 {
                    let push = finish.fringe * unit * 2.0 * r2;
                    let red = image.sample(x + dx * push, y + dy * push);
                    let blue = image.sample(x - dx * push, y - dy * push);
                    [red[0], image.px[iy * image.width + ix][1], blue[2], 1.0]
                } else {
                    image.px[iy * image.width + ix]
                };
                let p = mix(sharp, glow.sample(x * 0.5, y * 0.5), finish.bloom);
                let corner = 1.0 - finish.vignette * (r2 * 0.75).min(1.0).powf(1.3);
                let light = finish.exposure * corner;
                let p = [
                    p[0] * light * finish.tint[0],
                    p[1] * light * finish.tint[1],
                    p[2] * light * finish.tint[2],
                ];
                let p = film(p);
                let seed = (iy * image.width + ix) as u32 ^ finish.frame.wrapping_mul(0x9E37_79B1);
                // The grain of film, strongest in the middle tones, and never the same twice.
                let luma = 0.3 * p[0] + 0.6 * p[1] + 0.1 * p[2];
                let grain = (spread(seed) + spread(seed ^ 0x3c6e_f372))
                    * finish.grain
                    * (0.9 + 5.0 * (luma * (1.0 - luma)).max(0.0));
                for (c, value) in p.into_iter().enumerate() {
                    let v = value + (1.0 - value) * finish.white;
                    let v = v * (1.0 - finish.black);
                    let index = v * 4096.0;
                    let k = (index as usize).min(4095);
                    let byte = curve[k] + (curve[k + 1] - curve[k]) * (index - k as f32);
                    // Dithered, so the dark gradients of the night have no steps.
                    let dither = hash(seed ^ (c as u32 + 1).wrapping_mul(0x1656_67b1)) - 0.5;
                    let shade = grain * (1.0 - finish.black);
                    out[c] = (byte + shade + dither + 0.5).clamp(0.0, 255.0) as u8;
                }
                out[3] = 255;
            }
        });
    bytes
}

/// Blurs each pixel by its own amount. `radius` gives pixels.
pub fn defocus(image: &Image, radius: impl Fn(f32, f32) -> f32 + Sync) -> Image {
    // A ladder of blurs, each level half the size and twice as soft.
    let mut ladder = vec![image.half().blur(1.0)];
    for i in 0..4 {
        let next = ladder[i].half().blur(1.2);
        ladder.push(next);
    }
    let mut out = Image::new(image.width, image.height);
    out.paint(|x, y| {
        let r = radius(x, y);
        let level = (r / 1.6).max(0.0);
        let sharp = |k: usize| {
            if k == 0 {
                image.sample(x, y)
            } else {
                let s = 0.5f32.powi(k as i32);
                ladder[k - 1].sample(x * s, y * s)
            }
        };
        // Level k has a blur of about 1.6 * 2^(k-1) pixels.
        let k = if level < 1.0 {
            level
        } else {
            (1.0 + level.log2()).min(4.999)
        };
        let i = k as usize;
        mix(sharp(i), sharp(i + 1), k - i as f32)
    });
    out
}

/// What the open shutter sees of a layer that has moved by `way` pixels until now. The layer
/// needs an empty border.
pub fn smear(mut layer: Image, way: [f32; 2]) -> Image {
    const STEPS: usize = 7;
    /// The shutter opens and closes softly.
    const OPEN: [f32; STEPS] = [0.05, 0.14, 0.20, 0.22, 0.20, 0.14, 0.05];
    const EVEN: [f32; STEPS] = [1.0 / STEPS as f32; STEPS];
    let long = way[0].hypot(way[1]);
    let (mut share, mut weights) = (1.0, OPEN);
    while long * share > 1.0 {
        share /= STEPS as f32;
        let mut next = Image::new(layer.width, layer.height);
        next.paint(|x, y| {
            let mut sum = [0.0; 4];
            for (step, weight) in weights.iter().enumerate() {
                let k = step as f32 * share;
                let seen = layer.sample(x + way[0] * k, y + way[1] * k);
                sum = add(sum, scale(seen, *weight));
            }
            sum
        });
        layer = next;
        // Now what lies between the steps.
        weights = EVEN;
    }
    layer
}

/// Shafts of light: smears what is bright in `source` away from the point `from`.
pub fn shafts(source: &Image, from: [f32; 2], reach: f32) -> Image {
    let mut image = source.clone();
    let mut step = reach / 8.0;
    for _ in 0..3 {
        let mut next = Image::new(image.width, image.height);
        next.paint(|x, y| {
            let mut sum = [0.0; 4];
            for k in 0..8 {
                let t = k as f32 / 8.0 * step * 8.0;
                sum = add(
                    sum,
                    image.sample(x + (from[0] - x) * t, y + (from[1] - y) * t),
                );
            }
            scale(sum, 1.0 / 8.0)
        });
        image = next;
        step /= 8.0;
    }
    image
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smear_is_as_bright_as_the_thing() {
        let mut layer = Image::new(120, 40);
        layer.px[20 * 120 + 90] = [2.0, 1.0, 0.5, 1.0];
        let seen = smear(layer, [60.0, -10.0]);
        let light: f32 = seen.px.iter().map(|p| p[0]).sum();
        assert!((light - 2.0).abs() < 0.05, "{light}");
        // It came from the lower left, and is brightest in the middle of its way.
        let (mut x, mut y) = (0.0, 0.0);
        for (i, p) in seen.px.iter().enumerate() {
            x += p[3] * (i % 120) as f32;
            y += p[3] * (i / 120) as f32;
            assert!(p[3] == 0.0 || (28..=91).contains(&(i % 120)));
        }
        assert!((x - 60.0).abs() < 5.0 && (y - 25.0).abs() < 1.0, "{x} {y}");
    }

    #[test]
    fn what_stands_still_stays_sharp() {
        let mut layer = Image::new(8, 8);
        layer.px[27] = [1.0; 4];
        assert_eq!(smear(layer.clone(), [0.3, 0.2]).px, layer.px);
    }
}
