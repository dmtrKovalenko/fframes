//! Loudness (ITU-R BS.1770), the limiter and the files.

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::dsp::{Biquad, Rng, SR, db, samples, to_db};
use crate::sample::Stereo;

/// The mean square of both channels with the ear's weighting, one value per 100 ms.
fn weighted_blocks(x: &Stereo) -> Vec<f64> {
    // The two stages of the K weighting at 48 kHz: a shelf for the head and a high pass.
    let weigh = |x: &[f32]| {
        let mut shelf = Biquad::new(
            [
                1.535_124_859_586_97,
                -2.691_696_189_406_38,
                1.198_392_810_852_85,
            ],
            [1.0, -1.690_659_293_182_41, 0.732_480_774_215_85],
        );
        let mut high = Biquad::new(
            [1.0, -2.0, 1.0],
            [1.0, -1.990_047_454_833_98, 0.990_072_250_366_21],
        );
        let hop = samples(0.1);
        let mut blocks = vec![0.0_f64; x.len() / hop];
        for (i, v) in x.iter().enumerate() {
            let y = f64::from(high.run(shelf.run(*v)));
            if let Some(b) = blocks.get_mut(i / hop) {
                *b += y * y / hop as f64;
            }
        }
        blocks
    };
    weigh(&x.l)
        .iter()
        .zip(weigh(&x.r))
        .map(|(l, r)| l + r)
        .collect()
}

fn lufs(power: f64) -> f32 {
    (-0.691 + 10.0 * power.max(1e-12).log10()) as f32
}

fn mean(x: impl Iterator<Item = f64> + Clone) -> f64 {
    x.clone().sum::<f64>() / x.count().max(1) as f64
}

/// The blocks between two moments.
fn part(blocks: &[f64], from: f32, to: f32) -> &[f64] {
    let place = |t: f32| ((t * 10.0) as usize).min(blocks.len());
    &blocks[place(from)..place(to)]
}

/// Loudness with both gates, in LUFS.
fn gated(blocks: &[f64]) -> f32 {
    let windows: Vec<f64> = blocks
        .windows(4)
        .map(|w| w.iter().sum::<f64>() / 4.0)
        .collect();
    let loud: Vec<f64> = windows.into_iter().filter(|p| lufs(*p) > -70.0).collect();
    let gate = lufs(mean(loud.iter().copied())) - 10.0;
    lufs(mean(loud.into_iter().filter(|p| lufs(*p) > gate)))
}

/// Integrated loudness of the whole film, in LUFS.
pub fn integrated(x: &Stereo) -> f32 {
    gated(&weighted_blocks(x))
}

/// The loudest `n` blocks in a row.
fn loudest(blocks: &[f64], n: usize) -> f32 {
    let n = n.min(blocks.len()).max(1);
    lufs(
        blocks
            .windows(n)
            .map(|w| w.iter().sum::<f64>() / n as f64)
            .fold(0.0, f64::max),
    )
}

/// The coefficients that read a signal between its samples, for three points in between.
fn between_samples() -> [[f32; 24]; 4] {
    std::array::from_fn(|phase| {
        std::array::from_fn(|i| {
            let x = i as f32 - 11.0 - phase as f32 / 4.0;
            let sinc = if x.abs() < 1e-6 {
                1.0
            } else {
                (std::f32::consts::PI * x).sin() / (std::f32::consts::PI * x)
            };
            sinc * (0.5 + 0.5 * (std::f32::consts::PI * x / 12.5).cos())
        })
    })
}

/// The highest level between the samples `i` and `i + 1`, for every sample.
fn true_peaks(x: &[f32]) -> Vec<f32> {
    let table = between_samples();
    (0..x.len())
        .map(|i| {
            let Some(part) = i.checked_sub(11).and_then(|a| x.get(a..a + 24)) else {
                return x[i].abs();
            };
            table.iter().fold(0.0, |top: f32, taps| {
                top.max(taps.iter().zip(part).map(|(a, b)| a * b).sum::<f32>().abs())
            })
        })
        .collect()
}

pub fn true_peak(x: &Stereo) -> f32 {
    let top = |x: &[f32]| true_peaks(x).into_iter().fold(0.0, f32::max);
    to_db(top(&x.l).max(top(&x.r)))
}

/// A gain for every sample that keeps the signal below the ceiling: it looks 6 ms ahead,
/// lets go slowly and touches nothing else.
pub fn limiter(x: &Stereo, ceiling_db: f32, release: f32) -> Vec<f32> {
    let ceiling = db(ceiling_db);
    let (l, r) = rayon::join(|| true_peaks(&x.l), || true_peaks(&x.r));
    let need: Vec<f32> = l
        .iter()
        .zip(&r)
        .map(|(l, r)| (ceiling / l.max(*r).max(1e-9)).min(1.0))
        .collect();
    let ahead = samples(0.006);
    // The lowest gain within the next `ahead` samples.
    let mut lowest = vec![1.0_f32; need.len()];
    let mut queue: std::collections::VecDeque<usize> = std::collections::VecDeque::new();
    for i in 0..need.len() + ahead {
        if let Some(v) = need.get(i) {
            while queue.back().is_some_and(|&j| need[j] >= *v) {
                queue.pop_back();
            }
            queue.push_back(i);
        }
        if let Some(from) = i.checked_sub(ahead) {
            if let Some(&j) = queue.front() {
                lowest[from] = need[j];
            }
            if queue.front() == Some(&from) {
                queue.pop_front();
            }
        }
    }
    // Let go slowly, then round the corners with a running mean as long as the look ahead.
    let k = 1.0 - (-1.0 / (release * SR)).exp();
    let mut held = 1.0_f32;
    for v in &mut lowest {
        held = v.min(held + (1.0 - held) * k);
        *v = held;
    }
    let mut out = vec![1.0; lowest.len()];
    let mut sum = ahead as f64;
    for i in 0..lowest.len() {
        sum += f64::from(lowest[i]) - f64::from(i.checked_sub(ahead).map_or(1.0, |j| lowest[j]));
        out[i] = (sum / ahead as f64) as f32;
    }
    out
}

/// 16 bit FLAC with triangular dither.
pub fn write_flac(path: &Path, x: &Stereo, seed: u64) -> Result<(), String> {
    let mut rng = Rng::new(seed);
    let mut bytes = Vec::with_capacity(x.len() * 4);
    for (l, r) in x.l.iter().zip(&x.r) {
        for v in [l, r] {
            // Digital silence stays silent.
            let noise = if *v == 0.0 {
                0.0
            } else {
                rng.unit() - rng.unit()
            };
            let v = (v * 32767.0 + noise).round().clamp(-32768.0, 32767.0) as i16;
            bytes.extend_from_slice(&v.to_le_bytes());
        }
    }
    let mut ffmpeg = Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "s16le", "-ar", "48000", "-ac", "2", "-i", "-",
        ])
        .args([
            "-c:a",
            "flac",
            "-compression_level",
            "8",
            "-bitexact",
            "-map_metadata",
            "-1",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("can not start ffmpeg: {e}"))?;
    if let Some(mut stdin) = ffmpeg.stdin.take() {
        stdin
            .write_all(&bytes)
            .map_err(|e| format!("ffmpeg stopped: {e}"))?;
    }
    let status = ffmpeg.wait().map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("ffmpeg could not write {}", path.display()))
    }
}

/// One line per scene that is not silent: how loud it is on average, and its loudest 400 ms
/// and 3 s.
pub fn table(x: &Stereo, scenes: &[(&str, f32, f32)]) -> String {
    let blocks = weighted_blocks(x);
    let mut out = String::from("scene               from     to    LUFS  momentary  short term\n");
    for &(name, from, to) in scenes {
        let part = part(&blocks, from, to);
        let (momentary, short) = (loudest(part, 4), loudest(part, 30));
        if momentary > -100.0 {
            let _ = writeln!(
                out,
                "{name:<16} {from:7.2} {to:6.2} {:7.1} {momentary:10.1} {short:11.1}",
                gated(part)
            );
        }
    }
    out
}

/// How much the limiter takes in every scene where it does something: at most, and on average.
pub fn limited(gain: &[f32], scenes: &[(&str, f32, f32)]) -> String {
    let mut out = String::from("limiter            at most   average\n");
    for &(name, from, to) in scenes {
        let part = &gain[samples(from).min(gain.len())..samples(to).min(gain.len())];
        let least = part.iter().fold(1.0_f32, |a, b| a.min(*b));
        if least < 0.98 {
            let middle = part.iter().map(|g| to_db(*g)).sum::<f32>() / part.len() as f32;
            let _ = writeln!(out, "{name:<16} {:9.1} {middle:9.1}", to_db(least));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(hz: f32, gain: f32, seconds: f32) -> Stereo {
        let x = (0..samples(seconds))
            .map(|i| gain * (std::f32::consts::TAU * hz * i as f32 / SR).sin());
        Stereo::mono(x.collect())
    }

    #[test]
    fn a_full_scale_sine_measures_as_the_standard_says() {
        // EBU 3341: a stereo sine of 1 kHz at -23 dBFS measures -23 LUFS.
        let level = integrated(&sine(1000.0, db(-23.0), 20.0));
        assert!((level + 23.0).abs() < 0.15, "{level}");
    }

    #[test]
    fn the_limiter_keeps_the_ceiling() {
        let mut x = sine(997.0, 0.3, 1.0);
        for v in &mut x.l[20_000..20_400] {
            *v *= 5.0;
        }
        let gain = limiter(&x, -1.0, 0.1);
        for (v, g) in x.l.iter_mut().zip(&gain) {
            *v *= g;
        }
        assert!(true_peak(&x) < -0.9);
        assert!(gain[..19_000].iter().all(|g| (g - 1.0).abs() < 1e-4));
    }
}
