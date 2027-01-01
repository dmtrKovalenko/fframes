//! The audio mixer: places every track of the resolved audio map on the output timeline
//! with sample accuracy and mixes them to stereo.
//!
//! - tracks start and end at their exact sample, also in the middle of an encoder frame,
//! - each track has gain, pan, fades, a file offset and range-driven ducking (`TrackMix`),
//! - a Kaiser-windowed sinc resamples sources at other sample rates and plays them at their
//!   `rate`,
//! - a track with effects (`Effect`) is rendered with its effects once, when the mixer is
//!   built, and is then read from that buffer,
//! - the mixer sums overlapping tracks linearly and runs the sum through a lookahead peak
//!   limiter, so loud overlaps neither intermodulate nor clip.
use crate::{
    AudioData, AudioTimelineSamples, AudioTimelineUnit, Ducking, Effect, MediaProvider,
    ResolvedAudioMap, TrackMix,
    audio_analysis::{WavEncoder, wav_header},
};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::Arc;

/// Master bus settings.
#[derive(Debug, Clone, Copy)]
pub struct AudioMixOptions {
    pub master_gain_db: f32,
    /// Peak limiter on the master bus. `None` sums without any protection against clipping.
    pub limiter: Option<LimiterOptions>,
    /// 5 ms fades wherever a track or the rendered range cuts into a sound, so cuts do not
    /// click. A track edge with its own fade keeps that fade.
    pub declick: bool,
}

impl Default for AudioMixOptions {
    fn default() -> Self {
        Self {
            master_gain_db: 0.,
            limiter: Some(LimiterOptions::default()),
            declick: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LimiterOptions {
    /// Maximum sample level in dBFS.
    pub ceiling_db: f32,
    /// The limiter starts reducing the level this long before a peak.
    pub lookahead_ms: f32,
    /// Time constant of the level coming back after a peak. Zero disables release
    /// smoothing. The lookahead window still applies.
    pub release_ms: f32,
}

impl Default for LimiterOptions {
    fn default() -> Self {
        Self {
            ceiling_db: -1.,
            lookahead_ms: 5.,
            release_ms: 80.,
        }
    }
}

fn db_to_gain(db: f32) -> f32 {
    10f32.powf(db / 20.)
}

const DECLICK_SECONDS: f64 = 0.005;
const MIX_BLOCK: usize = 4096;

/// Modified Bessel function of the first kind, order 0 (for the Kaiser window).
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.;
    let mut term = 1.;
    let half = x / 2.;
    for k in 1..50 {
        term *= (half / f64::from(k)) * (half / f64::from(k));
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

/// Polyphase table of a Kaiser-windowed sinc low-pass. When downsampling the cutoff drops to
/// the output Nyquist so nothing above it aliases.
#[derive(Clone)]
struct SincResampler {
    half: usize,
    phases: usize,
    table: Arc<[f32]>,
}

impl SincResampler {
    const ZERO_CROSSINGS: f64 = 8.;
    const PHASES: usize = 256;
    const KAISER_BETA: f64 = 8.6;

    /// The table depends only on the cutoff, tracks with the same one share it.
    fn for_rates(tables: &mut HashMap<u64, Self>, source_rate: f64, output_rate: f64) -> Self {
        let cutoff = (output_rate / source_rate).min(1.) * 0.95;
        tables
            .entry(cutoff.to_bits())
            .or_insert_with(|| Self::new(cutoff))
            .clone()
    }

    fn new(cutoff: f64) -> Self {
        let half = (Self::ZERO_CROSSINGS / cutoff).ceil() as usize;
        let taps = 2 * half;
        let phases = Self::PHASES;
        let norm = bessel_i0(Self::KAISER_BETA);
        let mut table = Vec::with_capacity((phases + 1) * taps);

        for p in 0..=phases {
            let frac = p as f64 / phases as f64;
            let row_start = table.len();
            for j in 0..taps {
                // Distance between the interpolated position and source sample `floor + k`.
                let k = j as f64 - half as f64 + 1.;
                let d = k - frac;
                let v = d / half as f64;
                let window = if v.abs() < 1. {
                    bessel_i0(Self::KAISER_BETA * (1. - v * v).sqrt()) / norm
                } else {
                    0.
                };
                let x = cutoff * d;
                let sinc = if x.abs() < 1e-12 {
                    1.
                } else {
                    (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
                };
                table.push((cutoff * sinc * window) as f32);
            }
            // Unity DC gain for every phase.
            let sum: f32 = table[row_start..].iter().sum();
            if sum.abs() > 1e-9 {
                table[row_start..].iter_mut().for_each(|c| *c /= sum);
            }
        }

        Self {
            half,
            phases,
            table: table.into(),
        }
    }

    /// The filter for the fractional position `t`, the same for every channel.
    fn at(&self, t: f64) -> SincPhase<'_> {
        let base = t.floor();
        let frac = t - base;
        let base = base as isize;
        let p = frac * self.phases as f64;
        let p0 = (p.floor() as usize).min(self.phases - 1);
        let w = (p - p0 as f64) as f32;
        let taps = 2 * self.half;
        SincPhase {
            first: base - self.half as isize + 1,
            row0: &self.table[p0 * taps..(p0 + 1) * taps],
            row1: &self.table[(p0 + 1) * taps..(p0 + 2) * taps],
            w,
        }
    }
}

/// The coefficients of `SincResampler` at one position, between two rows of its table.
struct SincPhase<'t> {
    /// Source sample of the first coefficient, negative before the start of the file.
    first: isize,
    row0: &'t [f32],
    row1: &'t [f32],
    w: f32,
}

impl SincPhase<'_> {
    /// Value of `samples` at the position. NaN and infinite samples are silent.
    fn sample(&self, samples: &[f32]) -> f32 {
        let value = self.convolve(samples, |sample| sample);
        if value.is_finite() {
            return value;
        }
        self.convolve(samples, |s| if s.is_finite() { s } else { 0. })
    }

    fn convolve(&self, samples: &[f32], read: impl Fn(f32) -> f32) -> f32 {
        // Only the coefficients that lie on samples of the file.
        let skip = self.first.min(0).unsigned_abs().min(self.row0.len());
        let samples = samples.get(self.first.max(0) as usize..).unwrap_or(&[]);
        self.row0[skip..]
            .iter()
            .zip(&self.row1[skip..])
            .zip(samples)
            .fold(0., |acc, ((c0, c1), &sample)| {
                acc + read(sample) * (c0 + (c1 - c0) * self.w)
            })
    }
}

/// Lookahead brickwall limiter (linked stereo). The gain is the sliding minimum of the gain
/// each sample needs, released exponentially and smoothed by a moving average as long as the
/// lookahead, so it reaches the required gain exactly at the (delayed) peak.
struct Limiter {
    ceiling: f64,
    lookahead: usize,
    beta: f64,
    delay: VecDeque<(f32, f32)>,
    min_window: VecDeque<(u64, f64)>,
    released: f64,
    boxcar: Vec<f64>,
    boxcar_sum: f64,
    n: u64,
}

impl Limiter {
    fn new(options: LimiterOptions, sample_rate: usize) -> Self {
        let lookahead = ((f64::from(options.lookahead_ms) / 1000. * sample_rate as f64).round()
            as usize)
            .max(1);
        let release = f64::from(options.release_ms) / 1000.;
        let mut limiter = Self {
            ceiling: 10f64.powf(f64::from(options.ceiling_db) / 20.),
            lookahead,
            beta: 1. - crate::audio_effects::decay_coefficient(release, sample_rate as f64),
            delay: VecDeque::with_capacity(lookahead),
            min_window: VecDeque::new(),
            released: 1.,
            boxcar: vec![1.; lookahead],
            boxcar_sum: lookahead as f64,
            n: 0,
        };
        limiter.reset();
        limiter
    }

    /// Output samples lag the input by this many samples.
    fn latency(&self) -> usize {
        self.lookahead - 1
    }

    fn reset(&mut self) {
        self.delay.clear();
        for _ in 0..self.latency() {
            self.delay.push_back((0., 0.));
        }
        self.min_window.clear();
        self.released = 1.;
        self.boxcar.iter_mut().for_each(|g| *g = 1.);
        self.boxcar_sum = self.lookahead as f64;
        self.n = 0;
    }

    fn process(&mut self, left: f32, right: f32) -> (f32, f32) {
        let peak = f64::from(left.abs().max(right.abs()));
        let required = if peak > self.ceiling {
            self.ceiling / peak
        } else {
            1.
        };

        while self.min_window.back().is_some_and(|(_, g)| *g >= required) {
            self.min_window.pop_back();
        }
        self.min_window.push_back((self.n, required));
        while self
            .min_window
            .front()
            .is_some_and(|(i, _)| *i + self.lookahead as u64 <= self.n)
        {
            self.min_window.pop_front();
        }
        let hold = self.min_window.front().map_or(1., |(_, g)| *g);

        self.released = if hold < self.released {
            hold
        } else {
            self.released + (hold - self.released) * self.beta
        };

        let slot = (self.n % self.lookahead as u64) as usize;
        self.boxcar_sum += self.released - self.boxcar[slot];
        self.boxcar[slot] = self.released;
        if self.n.is_multiple_of(1_000_000) {
            // Kill floating point drift of the running sum.
            self.boxcar_sum = self.boxcar.iter().sum();
        }
        let gain = (self.boxcar_sum / self.lookahead as f64) as f32;
        self.n += 1;

        self.delay.push_back((left, right));
        let (dl, dr) = self.delay.pop_front().unwrap_or((0., 0.));
        let ceiling = self.ceiling as f32;
        (
            (dl * gain).clamp(-ceiling, ceiling),
            (dr * gain).clamp(-ceiling, ceiling),
        )
    }
}

/// Value of `channel` at the source position `position`.
fn read_sample(resampler: Option<&SincResampler>, channel: &[f32], position: f64) -> f32 {
    match resampler {
        None => channel
            .get(position.round() as usize)
            .copied()
            .filter(|sample| sample.is_finite())
            .unwrap_or(0.),
        Some(resampler) => resampler.at(position).sample(channel),
    }
}

struct PreparedTrack<'m> {
    file: String,
    left: &'m [f32],
    right: Option<&'m [f32]>,
    /// The track after its effects, one or two channels from `range.start` at the output
    /// rate. `None` for a track without effects, which is read from the file.
    processed: Option<Vec<Vec<f32>>>,
    /// Gain in dB that `Effect::NormalizeLufs` applied.
    normalize_db: f32,
    /// Output samples.
    range: Range<usize>,
    /// Position in the file (source samples) at `range.start`.
    source_start: f64,
    /// Source samples per output sample.
    ratio: f64,
    resampler: Option<SincResampler>,
    gain: f32,
    /// Mono: equal-power pan gains; stereo: balance attenuation per side.
    pan: (f32, f32),
    mix: TrackMix,
    fade_in: f64,
    fade_out: f64,
    declick_in: bool,
    declick_out: bool,
    /// Voice ranges (output samples) this track is ducked under, merged.
    duck_under: Vec<Range<f64>>,
}

impl PreparedTrack<'_> {
    /// Left sample and right sample (`None` for mono) at output sample `n`.
    fn frame(&self, n: usize) -> (f32, Option<f32>) {
        if let Some(channels) = &self.processed {
            let i = n - self.range.start;
            return (channels[0][i], channels.get(1).map(|right| right[i]));
        }
        let position = self.source_start + (n - self.range.start) as f64 * self.ratio;
        if let Some(resampler) = &self.resampler {
            let phase = resampler.at(position);
            return (
                phase.sample(self.left),
                self.right.map(|right| phase.sample(right)),
            );
        }
        (
            read_sample(None, self.left, position),
            self.right.map(|right| read_sample(None, right, position)),
        )
    }

    /// Voice ranges without the leading ones whose release has ended at output sample `n`.
    fn voices_from(&self, n: usize, sample_rate: f64) -> &[Range<f64>] {
        let Some(ducking) = self.mix.duck else {
            return &[];
        };
        let hold = f64::from(ducking.hold) * sample_rate;
        let release = f64::from(ducking.release) * sample_rate;
        let ended = self
            .duck_under
            .iter()
            .take_while(|voice| n as f64 >= voice.end + hold + release)
            .count();
        &self.duck_under[ended..]
    }

    fn envelope(&self, n: usize, sample_rate: f64, voices: &[Range<f64>]) -> f32 {
        let from_start = (n - self.range.start) as f64;
        let to_end = (self.range.end - n) as f64;
        let mut gain = self.gain;

        if self.fade_in > 0. {
            if from_start < self.fade_in {
                gain *= self.mix.fade_curve.gain((from_start / self.fade_in) as f32);
            }
        } else if self.declick_in && from_start < DECLICK_SECONDS * sample_rate {
            gain *= (from_start / (DECLICK_SECONDS * sample_rate)) as f32;
        }

        if self.fade_out > 0. {
            if to_end <= self.fade_out {
                gain *= self
                    .mix
                    .fade_curve
                    .gain(((to_end - 1.) / self.fade_out) as f32);
            }
        } else if self.declick_out && to_end <= DECLICK_SECONDS * sample_rate {
            gain *= ((to_end - 1.) / (DECLICK_SECONDS * sample_rate)).max(0.) as f32;
        }

        if let Some(ducking) = self.mix.duck {
            gain *= db_to_gain(duck_db(voices, &ducking, n as f64, sample_rate));
        }

        gain
    }
}

/// Attenuation of a ducked track at output sample `n`.
fn duck_db(voices: &[Range<f64>], ducking: &Ducking, n: f64, sample_rate: f64) -> f32 {
    let attack = f64::from(ducking.attack) * sample_rate;
    let hold = f64::from(ducking.hold) * sample_rate;
    let release = f64::from(ducking.release) * sample_rate;
    let raised_cosine = |t: f64| (1. - (t.clamp(0., 1.) * std::f64::consts::PI).cos()) * 0.5;

    let mut depth: f64 = 0.;
    for voice in voices {
        let down_from = voice.start - attack;
        let up_from = voice.end + hold;
        if n < down_from {
            // The voices are sorted by their start.
            break;
        }
        if n >= up_from + release {
            continue;
        }
        let amount = if n < voice.start {
            if attack > 0. {
                raised_cosine((n - down_from) / attack)
            } else {
                1.
            }
        } else if n < up_from {
            1.
        } else {
            1. - raised_cosine((n - up_from) / release.max(1.))
        };
        depth = depth.max(amount);
    }
    ducking.depth_db * depth as f32
}

/// Mixes the resolved audio map block by block. Blocks are expected in order (the limiter is
/// stateful); jumping elsewhere resets the limiter.
pub struct AudioMixer<'m> {
    tracks: Vec<PreparedTrack<'m>>,
    sample_rate: usize,
    master_gain: f32,
    limiter: Option<Limiter>,
    /// The next raw sample the limiter expects.
    next_raw: Option<usize>,
    output_range: Range<usize>,
    total_samples: usize,
    declick: bool,
    missing: Vec<String>,
}

impl<'m> AudioMixer<'m> {
    /// `output_range` is the part of the timeline being rendered (in samples at
    /// `sample_rate`), `total_samples` the length of the whole video.
    pub fn new(
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        media: Option<&'m dyn MediaProvider<'m>>,
        sample_rate: usize,
        output_range: Range<usize>,
        total_samples: usize,
        options: AudioMixOptions,
    ) -> Self {
        Self::new_rescaled(
            audio_map,
            sample_rate,
            media,
            sample_rate,
            output_range,
            total_samples,
            options,
        )
    }

    /// Like `new` for an audio map resolved at `map_sample_rate` while the output runs at
    /// `sample_rate`, e.g. when the encoder does not support the requested rate (Opus is
    /// 48 kHz only). `output_range` and `total_samples` are at `sample_rate`.
    pub fn new_rescaled(
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        map_sample_rate: usize,
        media: Option<&'m dyn MediaProvider<'m>>,
        sample_rate: usize,
        output_range: Range<usize>,
        total_samples: usize,
        options: AudioMixOptions,
    ) -> Self {
        let mut missing = Vec::new();
        let mut tables = HashMap::new();
        let resolved = audio_map.map_or_default(super::audio_map::ResolvedAudioMap::tracks);
        let rate = sample_rate as f64;
        let rescale = sample_rate as f64 / map_sample_rate.max(1) as f64;
        let to_output = |sample: usize| (sample as f64 * rescale).round() as usize;

        let mut voices = Vec::new();
        let mut tracks = Vec::new();
        for track in resolved {
            let audio = match media.and_then(|m| m.resolve_audio(&track.file)) {
                Some(AudioData::Preloaded(data)) => data,
                Some(AudioData::Lazy) => continue,
                None => {
                    crate::diagnostics::report_missing_media(
                        crate::diagnostics::MediaKind::Audio,
                        &track.file,
                    );
                    missing.push(track.file.clone());
                    continue;
                }
            };

            let range =
                to_output(track.range.start.as_usize())..to_output(track.range.end.as_usize());
            if range.is_empty() || audio.sample_rate == 0 {
                continue;
            }

            let source_rate = f64::from(audio.sample_rate);
            let speed = f64::from(track.mix.rate);
            let ratio = source_rate / rate * speed;
            let source_start = f64::from(track.mix.offset) * source_rate;
            let natural_end =
                range.start as f64 + (audio.samples.len() as f64 - source_start) / ratio;
            #[expect(
                clippy::float_cmp,
                reason = "1.0 means the file is read sample by sample"
            )]
            let resampler = (ratio != 1.)
                .then(|| SincResampler::for_rates(&mut tables, source_rate * speed, rate));

            let mut normalize_db = 0.;
            let processed = (!track.mix.effects.is_empty()).then(|| {
                let read = |channel: &[f32]| -> Vec<f32> {
                    (0..range.len())
                        .map(|i| {
                            let position = source_start + i as f64 * ratio;
                            read_sample(resampler.as_ref(), channel, position)
                        })
                        .collect()
                };
                let mut channels: Vec<Vec<f32>> = std::iter::once(audio.samples.as_ref())
                    .chain(audio.right.as_deref())
                    .map(read)
                    .collect();
                normalize_db = crate::audio_effects::apply_effects(
                    &track.mix.effects,
                    sample_rate,
                    &mut channels,
                );
                channels
            });
            let stereo = processed
                .as_ref()
                .map_or(audio.is_stereo(), |channels| channels.len() == 2);

            let pan = track.mix.pan.clamp(-1., 1.);
            let pan = if pan.abs() < 1e-6 {
                (1., 1.)
            } else if stereo {
                // Balance: attenuate the opposite side. The cosine of `FRAC_PI_2` is slightly
                // negative, the clamp makes a hard pan exact.
                let attenuation = (pan.abs() * std::f32::consts::FRAC_PI_2).cos().max(0.);
                if pan > 0. {
                    (attenuation, 1.)
                } else {
                    (1., attenuation)
                }
            } else {
                // Equal power, compensated to unity at the center.
                let x = f32::midpoint(pan, 1.) * std::f32::consts::FRAC_PI_2;
                (
                    (std::f32::consts::SQRT_2 * x.cos()).clamp(0., 1.),
                    (std::f32::consts::SQRT_2 * x.sin()).min(1.),
                )
            };

            // Missing or empty narration has no attack or release envelope.
            if track.mix.voice && source_start < audio.samples.len() as f64 {
                voices.push(range.start as f64..range.end as f64);
            }

            tracks.push(PreparedTrack {
                file: track.file.clone(),
                left: audio.samples.as_ref(),
                right: audio.right.as_deref(),
                processed,
                normalize_db,
                source_start,
                ratio,
                resampler,
                gain: db_to_gain(track.mix.gain_db),
                pan,
                mix: track.mix.clone(),
                fade_in: f64::from(track.mix.fade_in) * rate,
                fade_out: f64::from(track.mix.fade_out) * rate,
                declick_in: options.declick && track.mix.offset > 0.,
                declick_out: options.declick && (range.end as f64) < natural_end - 1.,
                range,
                duck_under: Vec::new(),
            });
        }

        for track in &mut tracks {
            if let Some(ducking) = track.mix.duck {
                let own_range = track.range.start as f64..track.range.end as f64;
                track.duck_under = merge_ranges(
                    voices
                        .iter()
                        .filter(|v| !track.mix.voice || **v != own_range)
                        .cloned()
                        .collect(),
                    f64::from(ducking.merge_gap) * rate,
                );
            }
        }

        Self {
            tracks,
            sample_rate,
            master_gain: db_to_gain(options.master_gain_db),
            limiter: options.limiter.map(|l| Limiter::new(l, sample_rate)),
            next_raw: None,
            output_range,
            total_samples,
            declick: options.declick,
            missing,
        }
    }

    /// Audio files of the map the media provider does not have.
    pub fn missing_files(&self) -> &[String] {
        &self.missing
    }

    pub fn sample_rate(&self) -> usize {
        self.sample_rate
    }

    /// Sums all tracks for `start..start + left.len()` without the master bus.
    fn mix_raw(&self, start: usize, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.);
        right.fill(0.);
        let end = start + left.len();
        let rate = self.sample_rate as f64;

        for track in &self.tracks {
            let from = track.range.start.max(start);
            let to = track.range.end.min(end);
            if from >= to {
                continue;
            }
            let voices = track.voices_from(from, rate);

            for n in from..to {
                let gain = track.envelope(n, rate, voices);
                if gain == 0. {
                    continue;
                }

                let i = n - start;
                let (l, r) = track.frame(n);
                if let Some(r) = r {
                    left[i] += l * gain * track.pan.0;
                    right[i] += r * gain * track.pan.1;
                } else {
                    left[i] += l * gain * track.pan.0;
                    right[i] += l * gain * track.pan.1;
                }
            }
        }

        if self.master_gain != 1. {
            for s in left.iter_mut() {
                *s *= self.master_gain;
            }
            for s in right.iter_mut() {
                *s *= self.master_gain;
            }
        }
    }

    /// Fills `left`/`right` with the final mix of the timeline samples starting at `start`.
    pub fn render(&mut self, start: usize, left: &mut [f32], right: &mut [f32]) {
        let len = left.len().min(right.len());
        let (left, right) = (&mut left[..len], &mut right[..len]);

        // The limiter is taken out while `mix_raw` borrows the mixer and put back after.
        if let Some(mut limiter) = self.limiter.take() {
            let latency = limiter.latency();
            let mut raw_l = vec![0.; len];
            let mut raw_r = vec![0.; len];

            // The limiter delays by `latency`, so it runs that far ahead of the output.
            if self.next_raw != Some(start + latency) {
                let mut prime_l = vec![0.; latency];
                let mut prime_r = vec![0.; latency];
                self.mix_raw(start, &mut prime_l, &mut prime_r);
                limiter.reset();
                for (l, r) in prime_l.into_iter().zip(prime_r) {
                    limiter.process(l, r);
                }
            }

            self.mix_raw(start + latency, &mut raw_l, &mut raw_r);
            for i in 0..len {
                let (l, r) = limiter.process(raw_l[i], raw_r[i]);
                left[i] = l;
                right[i] = r;
            }
            self.next_raw = Some(start + latency + len);
            self.limiter = Some(limiter);
        } else {
            self.mix_raw(start, left, right);
        }

        if self.declick {
            let edge = (DECLICK_SECONDS * self.sample_rate as f64) as usize;
            for i in 0..len {
                let n = start + i;
                let mut gain = 1.;
                if self.output_range.start > 0 && n < self.output_range.start + edge {
                    gain *= n.saturating_sub(self.output_range.start) as f32 / edge as f32;
                }
                if self.output_range.end < self.total_samples && n + edge >= self.output_range.end {
                    gain *= self.output_range.end.saturating_sub(n + 1) as f32 / edge as f32;
                }
                if gain < 1. {
                    left[i] *= gain;
                    right[i] *= gain;
                }
            }
        }
    }

    /// Writes the whole output range as a WAV file, the same bytes as `encode_wav` of
    /// `render_all`, without holding the mix in memory.
    pub fn write_wav(
        &mut self,
        mut output: impl std::io::Write,
        float: bool,
    ) -> std::io::Result<()> {
        let range = self.output_range.clone();
        output.write_all(&wav_header(range.len(), self.sample_rate, float))?;
        let mut bytes = Vec::new();
        let mut encoder = WavEncoder::new(float);
        let mut left = vec![0.; MIX_BLOCK];
        let mut right = vec![0.; MIX_BLOCK];
        for start in range.clone().step_by(MIX_BLOCK) {
            let len = MIX_BLOCK.min(range.end - start);
            self.render(start, &mut left[..len], &mut right[..len]);
            bytes.clear();
            encoder.encode(&left[..len], &right[..len], &mut bytes);
            output.write_all(&bytes)?;
        }
        output.flush()
    }

    /// Mixes the whole output range into two channel buffers.
    pub fn render_all(&mut self) -> (Vec<f32>, Vec<f32>) {
        let len = self.output_range.len();
        let mut left = vec![0.; len];
        let mut right = vec![0.; len];
        let mut offset = 0;
        while offset < len {
            let n = MIX_BLOCK.min(len - offset);
            let start = self.output_range.start + offset;
            self.render(
                start,
                &mut left[offset..offset + n],
                &mut right[offset..offset + n],
            );
            offset += n;
        }
        (left, right)
    }

    /// The tracks audible at a timeline sample with their position in the file and level.
    pub fn active_tracks_at(&self, sample: usize) -> Vec<ActiveTrack> {
        let rate = self.sample_rate as f64;
        self.tracks
            .iter()
            .filter(|t| t.range.contains(&sample))
            .map(|t| {
                let position = t.source_start + (sample - t.range.start) as f64 * t.ratio;
                let source_rate = t.ratio * rate / f64::from(t.mix.rate);
                let gain = t.envelope(sample, rate, &t.duck_under);
                ActiveTrack {
                    file: t.file.clone(),
                    file_seconds: position / source_rate,
                    gain_db: if gain > 0. {
                        20. * gain.log10() + t.normalize_db
                    } else {
                        f32::NEG_INFINITY
                    },
                    voice: t.mix.voice,
                    ducked_db: t
                        .mix
                        .duck
                        .map_or(0., |d| duck_db(&t.duck_under, &d, sample as f64, rate)),
                    rate: t.mix.rate,
                    effects: t.mix.effects.clone(),
                }
            })
            .collect()
    }
}

/// A track playing at some moment, see `AudioMixer::active_tracks_at`.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ActiveTrack {
    pub file: String,
    /// Position inside the file.
    pub file_seconds: f64,
    /// Effective level (gain, `normalize_lufs`, fades and ducking) in dB.
    pub gain_db: f32,
    pub voice: bool,
    /// Current ducking attenuation (0 when not ducked).
    pub ducked_db: f32,
    /// Playback rate of the file.
    pub rate: f32,
    pub effects: Vec<Effect>,
}

fn merge_ranges(mut ranges: Vec<Range<f64>>, gap: f64) -> Vec<Range<f64>> {
    ranges.sort_by(|a, b| a.start.total_cmp(&b.start));
    let mut merged: Vec<Range<f64>> = Vec::with_capacity(ranges.len());
    for range in ranges {
        match merged.last_mut() {
            Some(last) if range.start <= last.end + gap => last.end = last.end.max(range.end),
            _ => merged.push(range),
        }
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioMap, AudioTimestamp::*, AudioTrack, TimeBase};
    use std::borrow::Cow;

    #[derive(Debug)]
    struct Media(HashMap<String, AudioData<'static>>);

    impl<'a> MediaProvider<'a> for Media {
        fn resolve_audio(&'a self, name: &str) -> Option<&'a AudioData<'a>> {
            self.0.get(name)
        }
        fn resolve_image(&'a self, _: &str) -> Option<&'a crate::media::ImageData<'a>> {
            None
        }
        fn resolve_subtitles(&'a self, _: &str) -> Option<&'a crate::media::Subtitles> {
            None
        }
        fn resolve_video(&'a self, _: &str) -> Option<&'a crate::media::VideoMedia> {
            None
        }
        fn populate_font_source(&'a self, _: &mut dyn crate::FontSource) {}
        fn populate_image_source(
            &'a self,
            _: &mut HashMap<String, std::sync::Arc<crate::usvgr::PreloadedImageData>>,
        ) {
        }
    }

    fn audio(samples: Vec<f32>, sample_rate: u32) -> AudioData<'static> {
        AudioData::Preloaded(crate::media::PreloadedAudioData {
            samples: Cow::Owned(samples),
            sample_rate,
            right: None,
        })
    }

    const RATE: usize = 44100;

    fn resolve(map: AudioMap, media: &Media) -> ResolvedAudioMap<AudioTimelineSamples> {
        map.resolve_with_scenes(
            None,
            &TimeBase {
                fps: 30,
                sample_rate: RATE,
            },
            |file| Ok(f64::from(media.0[file].duration_in_seconds())),
        )
        .unwrap()
        .unwrap()
    }

    fn no_master() -> AudioMixOptions {
        AudioMixOptions {
            limiter: None,
            declick: false,
            ..Default::default()
        }
    }

    #[test]
    fn resampler_reads_silence_outside_of_the_file() {
        let resampler = SincResampler::new(0.95);
        let taps = 2 * resampler.half;
        for len in [0, 1, taps / 2, 3 * taps] {
            let samples: Vec<f32> = (0..len).map(|i| (i as f32 * 0.9).sin()).collect();
            // The same samples with enough silence around them for every position below.
            let mut padded = vec![0.; 2 * taps];
            padded.extend(&samples);
            padded.resize(len + 4 * taps, 0.);
            for step in 0..(len + 2 * taps) * 4 {
                let t = f64::from(step as u32) * 0.25 - taps as f64;
                assert_eq!(
                    resampler.at(t).sample(&samples),
                    resampler.at(t + 2. * taps as f64).sample(&padded),
                    "{len} samples at {t}"
                );
            }
        }
    }

    #[test]
    fn non_finite_samples_do_not_mask_other_channels_or_tracks() {
        let stereo = AudioData::Preloaded(crate::media::PreloadedAudioData {
            samples: Cow::Owned(vec![1.25, f32::NAN, f32::INFINITY]),
            right: Some(Cow::Owned(vec![f32::NAN, -1.5, 0.25])),
            sample_rate: RATE as u32,
        });
        let media = Media(HashMap::from([
            ("stereo".into(), stereo),
            ("bed".into(), audio(vec![0.125; 3], RATE as u32)),
        ]));
        let map = resolve(
            AudioMap::from([("stereo", Second(0.)..Eof), ("bed", Second(0.)..Eof)]),
            &media,
        );
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..3, 3, no_master());
        let (left, right) = mixer.render_all();
        assert_eq!(left, [1.375, 0.125, 0.125]);
        assert_eq!(right, [0.125, -1.375, 0.375]);
    }

    #[test]
    fn non_finite_samples_are_silent_before_resampling_and_filtering() {
        let mix = |sample| {
            let mut samples = vec![0.25; 64];
            samples[12] = sample;
            let media = Media(HashMap::from([("tone".into(), audio(samples, 48000))]));
            let map = resolve(
                AudioMap::from([AudioTrack::new("tone", Second(0.)..Eof).highpass(80.)]),
                &media,
            );
            AudioMixer::new(Some(&map), Some(&media), RATE, 0..64, 64, no_master()).render_all()
        };
        let expected = mix(0.);
        assert_eq!(mix(f32::NAN), expected);
        assert_eq!(mix(f32::INFINITY), expected);
    }

    #[test]
    fn short_sounds_start_at_their_exact_sample() {
        // A click of 1000 samples at 0.51s: not frame aligned and in the middle of a 1024
        // sample encoder block. The old mixer dropped its beginning.
        let media = Media(HashMap::from([(
            "click".into(),
            audio(vec![0.5; 1000], RATE as u32),
        )]));
        let map = resolve(AudioMap::from([("click", Second(0.51)..Eof)]), &media);
        let start = (0.51 * RATE as f64).round() as usize;
        assert_eq!(map.tracks()[0].range.start.as_usize(), start);

        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, right) = mixer.render_all();
        assert_eq!(left[start - 1], 0.);
        assert_eq!(left[start], 0.5);
        assert_eq!(right[start + 999], 0.5);
        assert_eq!(left[start + 1000], 0.);
        assert_eq!(left.iter().filter(|s| **s != 0.).count(), 1000);
    }

    #[test]
    fn limiter_without_release_recovers_on_the_next_sample() {
        let options = LimiterOptions {
            ceiling_db: -6.,
            lookahead_ms: 0.,
            release_ms: 0.,
        };
        let mut limiter = Limiter::new(options, RATE);
        assert!((limiter.process(0., 1.).1 - db_to_gain(-6.)).abs() < 1e-6);
        assert_eq!(limiter.process(0.25, 0.).0, 0.25);
    }

    #[test]
    fn overlapping_tracks_sum_linearly_and_the_limiter_catches_peaks() {
        let media = Media(HashMap::from([
            ("a".into(), audio(vec![0.6; RATE], RATE as u32)),
            ("b".into(), audio(vec![0.3; RATE], RATE as u32)),
        ]));
        let map = resolve(
            AudioMap::from([("a", Second(0.)..Eof), ("b", Second(0.)..Eof)]),
            &media,
        );

        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, _) = mixer.render_all();
        assert!((left[100] - 0.9).abs() < 1e-6, "{}", left[100]);

        let loud = Media(HashMap::from([
            ("a".into(), audio(vec![0.9; RATE], RATE as u32)),
            ("b".into(), audio(vec![0.9; RATE], RATE as u32)),
        ]));
        let mut limited = AudioMixer::new(
            Some(&map),
            Some(&loud),
            RATE,
            0..RATE,
            RATE,
            AudioMixOptions::default(),
        );
        let (left, _) = limited.render_all();
        let ceiling = db_to_gain(-1.);
        assert!(left.iter().all(|s| s.abs() <= ceiling + 1e-6));
        assert!((left[RATE / 2] - ceiling).abs() < 1e-3);
    }

    #[test]
    fn a_short_fade_replaces_the_declick_only_at_its_own_cut() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(vec![0.5; RATE], RATE as u32),
        )]));
        let len = RATE / 2;
        let render = |fade_out, declick| {
            let track = AudioTrack::new("tone", Second(0.)..Second(0.5))
                .offset(0.25)
                .fade_in(0.001)
                .fade_out(fade_out);
            let map = resolve(AudioMap::from([track]), &media);
            let options = AudioMixOptions {
                declick,
                ..no_master()
            };
            AudioMixer::new(Some(&map), Some(&media), RATE, 0..len, len, options)
                .render_all()
                .0
        };
        assert_eq!(render(0.001, true), render(0.001, false));
        // The cut without a fade is still de-clicked.
        assert_eq!(render(0., true)[len - 1], 0.);
    }

    #[test]
    fn gain_pan_fades_and_offset() {
        let ramp: Vec<f32> = (0..RATE).map(|i| i as f32 / RATE as f32).collect();
        let media = Media(HashMap::from([("ramp".into(), audio(ramp, RATE as u32))]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("ramp", Second(0.)..Second(0.5))
                .offset(0.25)
                .gain_db(-6.0206)
                .pan(1.)]),
            &media,
        );
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, right) = mixer.render_all();

        // Offset: the first output sample is the file at 0.25s, at half the level.
        assert!((right[0] - 0.125).abs() < 1e-3, "{}", right[0]);
        // Hard right: nothing on the left.
        assert!(left.iter().all(|s| s.abs() < 1e-6));
        // Range end: silent after 0.5s.
        assert_eq!(right[RATE / 2 + 1], 0.);

        let media = Media(HashMap::from([(
            "tone".into(),
            audio(vec![1.; RATE], RATE as u32),
        )]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("tone", Second(0.)..Eof)
                .fade_in(0.5)
                .fade_curve(crate::FadeCurve::Linear)]),
            &media,
        );
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, _) = mixer.render_all();
        assert!((left[RATE / 4] - 0.5).abs() < 1e-3);
        assert_eq!(left[RATE - 1], 1.);
    }

    #[test]
    fn ducking_follows_voice_ranges() {
        let media = Media(HashMap::from([
            ("music".into(), audio(vec![0.5; 4 * RATE], RATE as u32)),
            ("voice".into(), audio(vec![0.; RATE], RATE as u32)),
        ]));
        let map = resolve(
            AudioMap::from([
                AudioTrack::new("music", Second(0.)..Eof).duck_under_voice(),
                AudioTrack::new("voice", Second(1.)..Eof).voice(),
                AudioTrack::new("missing", Second(3.2)..Second(4.)).voice(),
            ]),
            &media,
        );
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            0..4 * RATE,
            4 * RATE,
            no_master(),
        );
        let (left, _) = mixer.render_all();

        assert!((left[RATE / 4] - 0.5).abs() < 1e-6, "before the attack");
        let ducked = 0.5 * db_to_gain(-12.);
        assert!(
            (left[RATE + RATE / 2] - ducked).abs() < 1e-4,
            "during the voice"
        );
        assert!(
            left[RATE - RATE / 10] < 0.5 && left[RATE - RATE / 10] > ducked,
            "attack"
        );
        // Voice ends at 2s, hold 0.3s, release 0.8s: back to full level at 3.1s.
        assert!(
            left[2 * RATE + RATE / 2] > ducked && left[2 * RATE + RATE / 2] < 0.5,
            "release"
        );
        assert!((left[3 * RATE + RATE / 5] - 0.5).abs() < 1e-6, "released");
        assert_eq!(mixer.missing_files(), ["missing"]);
    }

    #[test]
    fn tracks_share_only_matching_resampling_tables() {
        let mut tables = HashMap::new();
        let mut resampler = |rate| SincResampler::for_rates(&mut tables, rate, 44100.);
        let first = resampler(48000.);
        assert!(Arc::ptr_eq(&first.table, &resampler(48000.).table));
        // As many taps, but another cutoff.
        let other = resampler(50000.);
        assert_eq!(first.half, other.half);
        assert!(!Arc::ptr_eq(&first.table, &other.table));
    }

    #[test]
    fn resampling_keeps_a_tone_at_its_frequency_and_level() {
        let source_rate = 48000.;
        let tone: Vec<f32> = (0..48000)
            .map(|i| (2. * std::f64::consts::PI * 1000. * f64::from(i) / source_rate).sin() as f32)
            .collect();
        let media = Media(HashMap::from([("tone".into(), audio(tone, 48000))]));
        let map = resolve(AudioMap::from([("tone", Second(0.)..Eof)]), &media);
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, _) = mixer.render_all();

        for i in [1000usize, 20000, 40000] {
            let expected =
                (2. * std::f64::consts::PI * 1000. * i as f64 / RATE as f64).sin() as f32;
            assert!(
                (left[i] - expected).abs() < 2e-3,
                "{i}: {} vs {expected}",
                left[i]
            );
        }
    }

    #[test]
    fn ducking_skips_only_voices_that_have_ended() {
        let len = RATE / 2;
        let media = Media(HashMap::from([
            ("bed".into(), audio(vec![1.; len], RATE as u32)),
            ("voice".into(), audio(vec![0.; len], RATE as u32)),
        ]));
        let voice = |at| AudioTrack::new("voice", Second(at)..Second(at + 0.05)).voice();
        // The release of a voice overlaps the attack of the next one.
        let bed = AudioTrack::new("bed", Second(0.)..Eof).duck(Ducking {
            depth_db: -12.,
            attack: 0.05,
            hold: 0.01,
            release: 0.05,
            merge_gap: 0.,
        });
        let map = resolve(
            AudioMap::from([bed, voice(0.06), voice(0.18), voice(0.4)]),
            &media,
        );
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..len, len, no_master());
        let (left, _) = mixer.render_all();
        for n in (0..len).step_by(100) {
            // `active_tracks_at` looks at every voice.
            let expected = db_to_gain(mixer.active_tracks_at(n)[0].ducked_db);
            assert!((left[n] - expected).abs() < 1e-6, "sample {n}");
        }
    }

    #[test]
    fn maps_resolved_at_another_rate_are_rescaled() {
        let media = Media(HashMap::from([(
            "click".into(),
            audio(vec![0.5; 100], RATE as u32),
        )]));
        // Resolved at 44.1 kHz, mixed at 48 kHz: the click still starts at 0.5s.
        let map = resolve(AudioMap::from([("click", Second(0.5)..Eof)]), &media);
        let mut mixer = AudioMixer::new_rescaled(
            Some(&map),
            RATE,
            Some(&media),
            48000,
            0..48000,
            48000,
            no_master(),
        );
        let (left, _) = mixer.render_all();
        assert_eq!(left[23999], 0.);
        assert!(left[24000] > 0.4);
    }

    #[test]
    fn zero_volume_is_silent() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(vec![0.5; 16], RATE as u32),
        )]));
        let track = AudioTrack::new("tone", Second(0.)..Eof).volume(0.);
        let map = resolve(AudioMap::from([track]), &media);
        let mut mixer = AudioMixer::new(Some(&map), Some(&media), RATE, 0..16, 16, no_master());
        assert_eq!(mixer.render_all(), (vec![0.; 16], vec![0.; 16]));
        assert_eq!(mixer.active_tracks_at(15)[0].gain_db, f32::NEG_INFINITY);
    }

    #[test]
    fn hard_pan_silences_the_opposite_channel_for_mono_and_stereo() {
        let stereo = AudioData::Preloaded(crate::media::PreloadedAudioData {
            samples: Cow::Owned(vec![0.5; 16]),
            sample_rate: RATE as u32,
            right: Some(Cow::Owned(vec![0.25; 16])),
        });
        let media = Media(HashMap::from([
            ("mono".into(), audio(vec![0.5; 16], RATE as u32)),
            ("stereo".into(), stereo),
        ]));
        for (file, right) in [("mono", 0.5), ("stereo", 0.25)] {
            let render = |pan| {
                let track = AudioTrack::new(file, Second(0.)..Eof).pan(pan);
                let map = resolve(AudioMap::from([track]), &media);
                let mut mixer =
                    AudioMixer::new(Some(&map), Some(&media), RATE, 0..16, 16, no_master());
                mixer.render_all()
            };
            assert_eq!(render(-1.), (vec![0.5; 16], vec![0.; 16]));
            assert_eq!(render(1.), (vec![0.; 16], vec![right; 16]));
        }
    }

    #[test]
    fn range_renders_start_in_the_middle_of_a_track() {
        let ramp: Vec<f32> = (0..RATE).map(|i| i as f32 / RATE as f32).collect();
        let media = Media(HashMap::from([("ramp".into(), audio(ramp, RATE as u32))]));
        let map = resolve(AudioMap::from([("ramp", Second(0.)..Eof)]), &media);
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            RATE / 2..RATE,
            RATE,
            no_master(),
        );
        let (left, _) = mixer.render_all();
        assert_eq!(left.len(), RATE / 2);
        assert!((left[0] - 0.5).abs() < 1e-4);
    }

    /// FNV-1a over the bits of both channels.
    fn fingerprint(left: &[f32], right: &[f32]) -> u64 {
        left.iter()
            .chain(right)
            .fold(0xcbf2_9ce4_8422_2325, |hash, s| {
                (hash ^ u64::from(s.to_bits())).wrapping_mul(0x0100_0000_01b3)
            })
    }

    // libm `sin`, `exp` and `powf` can differ in the last bit on other platforms.
    #[test]
    #[cfg_attr(
        not(all(target_os = "linux", target_arch = "x86_64")),
        ignore = "the fingerprint is from x86_64 Linux"
    )]
    fn tracks_without_effects_mix_bit_identical_to_before_effects() {
        // The fingerprint is from the mixer before effects existed. The mix has resampling,
        // a stereo file, an offset, pan, fades, ducking, the limiter and a range render.
        let tone = |frequency: f64, rate: u32, seconds: f64| -> Vec<f32> {
            (0..(seconds * f64::from(rate)) as usize)
                .map(|i| {
                    (0.8 * (std::f64::consts::TAU * frequency * i as f64 / f64::from(rate)).sin())
                        as f32
                })
                .collect()
        };
        let stereo = AudioData::Preloaded(crate::media::PreloadedAudioData {
            samples: Cow::Owned(tone(220., 48000, 3.)),
            sample_rate: 48000,
            right: Some(Cow::Owned(tone(330., 48000, 3.))),
        });
        let media = Media(HashMap::from([
            ("music".into(), stereo),
            (
                "voice".into(),
                audio(tone(440., RATE as u32, 1.5), RATE as u32),
            ),
            ("hit".into(), audio(tone(90., 22050, 0.5), 22050)),
        ]));
        let map = resolve(
            AudioMap::from([
                AudioTrack::new("music", Second(0.)..Eof)
                    .offset(0.3)
                    .gain_db(-3.)
                    .fade_out(0.7)
                    .duck_under_voice(),
                AudioTrack::new("voice", Second(0.6)..Eof).voice().pan(-0.3),
                AudioTrack::new("hit", Second(1.234)..Second(1.6))
                    .fade_in(0.05)
                    .fade_curve(crate::FadeCurve::Exponential),
            ]),
            &media,
        );
        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            RATE / 3..3 * RATE,
            3 * RATE,
            AudioMixOptions::default(),
        );
        let (left, right) = mixer.render_all();
        assert_eq!(fingerprint(&left, &right), 9_847_675_520_623_648_258);
    }

    #[test]
    fn streamed_wav_matches_render_all() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(sine(317., 1.2, RATE, 1.), RATE as u32),
        )]));
        let map = resolve(AudioMap::from([("tone", Second(0.)..Eof)]), &media);
        let mix = || {
            AudioMixer::new(
                Some(&map),
                Some(&media),
                RATE,
                123..123 + 2 * MIX_BLOCK + 17,
                RATE,
                AudioMixOptions::default(),
            )
        };
        let (left, right) = mix().render_all();
        for float in [false, true] {
            let mut output = Vec::new();
            mix().write_wav(&mut output, float).unwrap();
            assert!(output == crate::encode_wav(&left, &right, RATE, float));
        }
    }

    fn sine(frequency: f64, amplitude: f32, rate: usize, seconds: f64) -> Vec<f32> {
        (0..(seconds * rate as f64) as usize)
            .map(|i| {
                amplitude
                    * (std::f64::consts::TAU * frequency * i as f64 / rate as f64).sin() as f32
            })
            .collect()
    }

    #[test]
    fn normalize_lufs_reaches_the_target_after_the_effects_before_it() {
        let low = sine(60., 0.3, RATE, 4.);
        let mixed: Vec<f32> = sine(1000., 0.02, RATE, 4.)
            .iter()
            .zip(&low)
            .map(|(a, b)| a + b)
            .collect();
        let media = Media(HashMap::from([("take".into(), audio(mixed, RATE as u32))]));
        let measure = |track: AudioTrack| {
            let map = resolve(AudioMap::from([track]), &media);
            let mut mixer = AudioMixer::new(
                Some(&map),
                Some(&media),
                RATE,
                0..4 * RATE,
                4 * RATE,
                no_master(),
            );
            let (left, right) = mixer.render_all();
            crate::LoudnessAnalysis::new(&left, &right, RATE).integrated(0..left.len())
        };

        let take = || AudioTrack::new("take", Second(0.)..Eof);
        let lufs = measure(take().highpass(200.).normalize_lufs(-16.));
        assert!((lufs + 16.).abs() < 0.3, "{lufs}");
        let lufs = measure(take().normalize_lufs(-23.).gain_db(-2.));
        assert!((lufs + 25.).abs() < 0.3, "{lufs}");
    }

    #[test]
    fn rate_changes_pitch_and_length_together() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(sine(1000., 0.5, 48000, 0.5), 48000),
        )]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("tone", Second(0.)..Eof).rate(0.5)]),
            &media,
        );
        assert_eq!(map.tracks()[0].range.end.as_usize(), RATE);

        let mut mixer = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            0..2 * RATE,
            2 * RATE,
            no_master(),
        );
        let (left, _) = mixer.render_all();
        let audible = left.iter().rposition(|s| s.abs() > 1e-3).unwrap_or(0);
        assert!(audible.abs_diff(RATE) < RATE / 100, "{audible}");
        // 500 Hz: 1000 sign changes in the second that plays.
        let crossings = left[..RATE]
            .windows(2)
            .filter(|w| (w[0] < 0.) != (w[1] < 0.))
            .count();
        assert!(crossings.abs_diff(1000) <= 2, "{crossings}");
    }

    #[test]
    fn effects_render_the_same_in_a_range_render() {
        let media = Media(HashMap::from([(
            "tone".into(),
            audio(sine(300., 0.8, 48000, 2.), 48000),
        )]));
        let map = resolve(
            AudioMap::from([AudioTrack::new("tone", Second(0.1)..Eof)
                .rate(1.5)
                .compress(crate::Compressor::default())
                .width(1.)
                .pan(0.4)]),
            &media,
        );
        let mut full = AudioMixer::new(Some(&map), Some(&media), RATE, 0..RATE, RATE, no_master());
        let (left, right) = full.render_all();
        assert_ne!(left, right, "width makes the mono file stereo");
        let mut part = AudioMixer::new(
            Some(&map),
            Some(&media),
            RATE,
            RATE / 2..RATE,
            RATE,
            no_master(),
        );
        let (part_left, part_right) = part.render_all();
        assert_eq!(part_left, left[RATE / 2..]);
        assert_eq!(part_right, right[RATE / 2..]);
    }
}
