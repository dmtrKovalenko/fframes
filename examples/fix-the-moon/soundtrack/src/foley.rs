//! What the effects are made of: textures out of many small pieces of recordings, tones of
//! rubbed glass, noise of the wind and keys.

use crate::dsp::{
    Biquad, Rng, SR, Sweep, db, fade, filter, hertz, peak, read, repitch, rms, samples,
};
use crate::sample::{Library, Stereo};

/// An even texture as long as you like: many short pieces from random loud places of a
/// recording lie over each other, so that its own rhythm is gone. The loudness is 1 (RMS).
pub fn texture(source: &[f32], seconds: f32, piece: f32, rng: &mut Rng) -> Vec<f32> {
    let n = samples(seconds);
    let grain = samples(piece).max(32);
    let mut out = vec![0.0; n + grain];
    let hop = grain / 2;
    let levels: Vec<f32> = source.chunks(hop).map(rms).collect();
    let top = levels.iter().fold(0.0_f32, |a, b| a.max(*b));
    let loud: Vec<usize> = (0..levels.len().saturating_sub(3))
        .filter(|&i| levels[i] > 0.12 * top)
        .collect();
    if loud.is_empty() {
        return vec![0.0; n];
    }
    let mut at = 0;
    while at < n {
        let start = loud[rng.below(loud.len())] * hop + rng.below(hop);
        let part = &source[start.min(source.len())..(start + grain).min(source.len())];
        let gain = 1.0 / rms(part).max(top * 0.05);
        for (i, v) in part.iter().enumerate() {
            let w = (std::f32::consts::PI * i as f32 / grain as f32).sin();
            out[at + i] += v * gain * w * w;
        }
        at += grain / 8;
    }
    out.truncate(n);
    let gain = 1.0 / rms(&out).max(1e-6);
    crate::dsp::scale(&mut out, gain);
    out
}

/// A continuous sound with a different left and right side, made from two places of a longer
/// recording. Loops with cross fades when the recording is too short.
pub fn bed(source: &Stereo, seconds: f32, offset: f32) -> Stereo {
    let mono = source.mid();
    let side = |start: f32| {
        let n = samples(seconds);
        let overlap = samples(1.2).min(mono.len() / 4).max(1);
        let mut out = vec![0.0; n + overlap];
        let mut at = 0;
        let mut from = samples(start) % mono.len().max(1);
        while at < n && !mono.is_empty() {
            let part = &mono[from..];
            let len = part.len().min(out.len() - at);
            for (i, v) in part[..len].iter().enumerate() {
                let up = if at == 0 {
                    1.0
                } else {
                    (i as f32 / overlap as f32).min(1.0).sqrt()
                };
                let down = ((part.len() - i) as f32 / overlap as f32).min(1.0).sqrt();
                out[at + i] += v * up * down;
            }
            at += part.len().saturating_sub(overlap).max(1);
            from = 0;
        }
        out.truncate(n);
        out
    };
    let mut out = Stereo {
        l: side(offset),
        r: side(offset + 0.37 * source.seconds()),
        lead: 0.0,
    };
    let gain = 1.0 / rms(&out.l).max(rms(&out.r)).max(1e-6);
    for x in [&mut out.l, &mut out.r] {
        crate::dsp::scale(x, gain);
    }
    out
}

/// Runs a filter whose cutoff moves over the sound: 0 low pass, 1 band pass, 2 high pass.
pub fn sweep(x: &mut [f32], kind: usize, q: f32, hz: impl Fn(f32) -> f32) {
    let mut moving = Sweep::default();
    for (block, part) in x.chunks_mut(32).enumerate() {
        let cutoff = hz((block * 32) as f32 / SR);
        for v in part {
            *v = moving.run(*v, cutoff, q)[kind];
        }
    }
}

/// A finger on the rim of a wine glass, at any pitch and length. Level 1 at its loudest.
pub fn glass(lib: &Library, midi: f32, seconds: f32, rise: f32, fall: f32) -> Vec<f32> {
    // The recording is an F sharp of 739.7 Hz; its middle is steady.
    let source = lib.mono("sonic-pi/ambi_glass_rub.flac");
    let ratio = f64::from(hertz(midi) / 739.7);
    let (a, b) = (0.7 * f64::from(SR), 2.3 * f64::from(SR));
    let n = samples(seconds);
    let mut out = vec![0.0; n];
    // Two readers half a cycle apart hide the seam.
    for shift in [0.0, 0.5] {
        for (i, v) in out.iter_mut().enumerate() {
            let phase = (i as f64 * ratio / (b - a) + shift).fract();
            let window = (std::f64::consts::PI * phase).sin() as f32;
            *v += read(&source, a + phase * (b - a)) * window * window;
        }
    }
    let gain = 1.0 / peak(&out).max(1e-6);
    crate::dsp::scale(&mut out, gain);
    fade(&mut out, rise, fall);
    out
}

/// Two glasses that touch, at any pitch: a short clear tone, and the glitter above it.
pub fn chip(lib: &Library, midi: f32, seconds: f32) -> Vec<f32> {
    // The clearest tones of the two recordings are at 2257.7 and at 2125.5 Hz.
    let mut out = vec![0.0; samples(seconds)];
    for (name, from, hz, level) in [
        ("earshot/glass-tap.mp3", 0.098, 2257.7, 0.0),
        ("earshot/glass-cheers.mp3", 0.096, 2125.5, -5.0),
    ] {
        let sound = lib.get(name);
        let part = sound.cut(from, sound.seconds()).peak_at(level).mid();
        for (o, v) in out.iter_mut().zip(repitch(&part, hertz(midi) / hz)) {
            *o += v;
        }
    }
    filter(&mut out, &[Biquad::highpass(0.6 * hertz(midi), 0.7)]);
    let gain = 1.0 / peak(&out).max(1e-6);
    crate::dsp::scale(&mut out, gain);
    fade(&mut out, 0.0005, 0.75 * seconds);
    out
}

/// A soft sine far below everything, that sinks a little and dies away.
pub fn sub(hz: f32, sink: f32, rise: f32, decay: f32) -> Vec<f32> {
    let n = samples(decay * 5.0);
    let mut phase = 0.0_f64;
    let mut out: Vec<f32> = (0..n)
        .map(|i| {
            let t = i as f32 / SR;
            let f = hz * (1.0 + sink * (-t * 6.0).exp());
            phase += std::f64::consts::TAU * f64::from(f / SR);
            let up = (t / rise).min(1.0);
            phase.sin() as f32 * up * up * (3.0 - 2.0 * up) * (-t / decay).exp()
        })
        .collect();
    fade(&mut out, 0.0, decay);
    out
}

/// A key of a real keyboard: the way down and the way up.
#[derive(Debug, Clone)]
pub struct Key {
    pub down: Stereo,
    pub up: Stereo,
}

/// Reads the two recordings of a key from a sound pack.
pub fn key(lib: &Library, pack: &str, name: &str, take: usize) -> Option<Key> {
    let (sound, table) = lib.packed(&format!("clackety/{pack}.js"));
    let zone = &table[table.find(&format!("\"{name}\""))?..];
    let slice = |way: &str| {
        let list = &zone[zone.find(way)?..];
        let list = &list[list.find("[[")? + 1..=list.find("]]")?];
        let pieces: Vec<Vec<f32>> = list
            .split(']')
            .map(|p| {
                p.split(',')
                    .filter_map(|v| v.trim_matches(['[', ' ']).parse().ok())
                    .collect()
            })
            .filter(|p: &Vec<f32>| p.len() == 2)
            .collect();
        let piece = pieces.get(take % pieces.len().max(1))?;
        // The table counts samples at 44.1 kHz.
        let from = piece[0] / 44_100.0;
        Some(
            sound
                .cut(from, from + piece[1] / 44_100.0)
                .filter(&[Biquad::highpass(40.0, 0.7)]),
        )
    };
    let mut down = slice("\"down\"")?;
    down.lead = down.onset();
    let mut up = slice("\"up\"")?;
    up.lead = up.onset();
    Some(Key {
        down: down.fade(0.001, 0.01),
        up: up.fade(0.001, 0.01),
    })
}

/// A sound from the kit with its peak at 0 dB, played at another speed, cut at `seconds`.
pub fn piece(lib: &Library, name: &str, speed: f32, seconds: f32) -> Stereo {
    lib.hit(name)
        .cut(0.0, seconds * speed)
        .repitch(speed)
        .fade(0.0, 0.3 * seconds.min(2.0))
}

/// Lets a sound ring like a body with these resonances: `(hertz, seconds, dB)`.
pub fn resonate(x: &[f32], modes: &[(f32, f32, f32)], tail: f32) -> Vec<f32> {
    let mut input = x.to_vec();
    input.resize(x.len() + samples(tail), 0.0);
    let mut out = vec![0.0; input.len()];
    for (hz, seconds, level) in modes {
        // A band pass as narrow as the ringing is long.
        let q = std::f32::consts::PI * hz * seconds / 6.9;
        let mut mode = Biquad::bandpass(*hz, q.max(0.7));
        let gain = db(*level) * q.max(1.0).sqrt();
        for (o, v) in out.iter_mut().zip(&input) {
            *o += mode.run(*v) * gain;
        }
    }
    fade(&mut out, 0.0, tail * 0.5);
    out
}

/// Speeds a sound up or down while it plays. `speed` is asked at every second of the result.
pub fn bend(x: &[f32], speed: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(x.len());
    let mut position = 0.0_f64;
    while position < x.len() as f64 && out.len() < x.len() * 8 {
        out.push(read(x, position));
        position += f64::from(speed(out.len() as f32 / SR).clamp(0.05, 8.0));
    }
    out
}

pub fn highpassed(mut x: Vec<f32>, hz: f32) -> Vec<f32> {
    filter(&mut x, &[Biquad::highpass(hz, 0.6)]);
    x
}

pub fn lowpassed(mut x: Vec<f32>, hz: f32) -> Vec<f32> {
    filter(&mut x, &[Biquad::lowpass(hz, 0.6)]);
    x
}

/// Small pieces of a recording: `count` loud places, each with a quick start and a soft end.
pub fn crumbs(
    source: &[f32],
    count: usize,
    (short, long): (f32, f32),
    rng: &mut Rng,
) -> Vec<Vec<f32>> {
    let hop = samples(0.004);
    let levels: Vec<f32> = source.chunks(hop).map(peak).collect();
    let top = levels.iter().fold(0.0_f32, |a, b| a.max(*b));
    let loud: Vec<usize> = (0..levels.len())
        .filter(|&i| levels[i] > 0.16 * top)
        .collect();
    (0..count)
        .filter_map(|_| {
            let start = loud.get(rng.below(loud.len()))? * hop;
            let mut out = source
                [start..(start + samples(rng.log_range(short, long))).min(source.len())]
                .to_vec();
            let n = out.len() as f32;
            for (i, v) in out.iter_mut().enumerate() {
                let t = i as f32 / n;
                *v *= (1.0 - t) * (1.0 - t) * (i as f32 / (0.0015 * SR)).min(1.0);
            }
            let gain = 1.0 / peak(&out).max(1e-4);
            crate::dsp::scale(&mut out, gain);
            Some(out)
        })
        .collect()
}

/// Calls `place` at random moments, `density` times per second.
pub fn scatter(
    rng: &mut Rng,
    (from, to): (f32, f32),
    density: impl Fn(f32) -> f32,
    mut place: impl FnMut(&mut Rng, f32),
) {
    let mut t = from;
    loop {
        let now = density(t);
        if now < 0.05 {
            t += 0.01;
        } else {
            // Half chance and half clock: no clumps and no pattern.
            t += (0.5 - 0.5 * (1.0 - rng.unit()).ln()) / now;
        }
        if t >= to {
            return;
        }
        if density(t) >= 0.05 {
            place(rng, t);
        }
    }
}

/// A sound that wanders between the sides without a change of pitch.
pub fn panned(x: &[f32], pan: impl Fn(f32) -> f32) -> Stereo {
    let mut out = Stereo::silence(x.len());
    for (i, v) in x.iter().enumerate() {
        let (l, r) = crate::space::pan_gains(pan(i as f32 / SR).clamp(-1.0, 1.0));
        out.l[i] = v * l * std::f32::consts::SQRT_2;
        out.r[i] = v * r * std::f32::consts::SQRT_2;
    }
    out
}
