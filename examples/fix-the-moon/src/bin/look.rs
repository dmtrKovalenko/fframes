//! Quick looks while building.
use fix_the_moon::{light::weather::Weather, math::v3};
use rayon::prelude::*;
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (w, h) = (640usize, 300usize);
    let mut all = Vec::new();
    let sets: Vec<Weather> = args[2..]
        .iter()
        .map(|a| {
            let v: Vec<f32> = a.split(',').map(|v| v.parse().unwrap()).collect();
            Weather {
                bottom: v[0],
                top: v[1],
                cover: v[2],
                thick: v[3],
                soft: v[4],
                torn: v[5],
                size: v[6],
                seed: v3(v[7], 0.0, v[8]),
            }
        })
        .collect();
    for weather in &sets {
        let px: Vec<[f32; 3]> = (0..w * h)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let around = (x as f32 / w as f32 - 0.5) * 1.5;
                let up = (1.0 - y as f32 / h as f32) * 0.70;
                let d = v3(around.sin() * up.cos(), up.sin(), -around.cos() * up.cos());
                let [sky, glow, moon, left] = weather.march(d);
                let low = (1.0 - up).powi(5);
                let back = [0.008 + 0.02 * low, 0.022 + 0.09 * low, 0.042 + 0.12 * low];
                let g = [0.055, 0.17, 0.20];
                let a = [0.014, 0.022, 0.036];
                let k = if args[1] == "moon" { 0.6 } else { 1.0 };
                let m = if args[1] == "moon" { 0.3 } else { 0.0 };
                let g = if args[1] == "moon" { [0.0; 3] } else { g };
                std::array::from_fn(|c| back[c] * left + g[c] * glow + a[c] * sky * k + m * moon)
            })
            .collect();
        for p in px {
            all.extend(fix_the_moon::light::post::tone(p, 2.6));
        }
    }
    let mut out = format!("P6\n{w} {}\n255\n", h * sets.len()).into_bytes();
    out.extend(all);
    std::fs::File::create("sky.ppm")
        .unwrap()
        .write_all(&out)
        .unwrap();
}
