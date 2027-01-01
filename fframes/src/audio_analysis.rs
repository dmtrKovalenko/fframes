//! Measuring a mix: loudness (ITU-R BS.1770 / EBU R128), true peak, clipping and silence.
//! Use them to check a render's sound without listening to it.
//!
//! K-weighting follows libebur128's analog-prototype formulas (exact at 48 kHz, valid for any
//! rate), gating follows BS.1770 (-70 LUFS absolute, -10 LU relative, 400 ms blocks with 75%
//! overlap) and true peak uses the 4x polyphase interpolator of BS.1770 Annex 2.
use serde::Serialize;
use std::ops::Range;

/// Biquad in transposed direct form II, f64 state.
#[derive(Clone, Copy)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Biquad {
    /// A filter from the coefficients of `H(z) = (b0 + b1/z + b2/z^2) / (a0 + a1/z + a2/z^2)`.
    pub(crate) fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self {
            b: b.map(|b| b / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [0.; 2],
        }
    }

    pub(crate) fn process(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The two K-weighting stages for a sample rate (libebur128 `ebur128_init_filter`).
fn k_weighting(sample_rate: f64) -> [Biquad; 2] {
    let shelf = {
        let f0 = 1_681.974_450_955_533;
        let g = 3.999_843_853_973_347;
        let q = 0.707_175_236_955_419_6;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let vh = 10f64.powf(g / 20.);
        let vb = vh.powf(0.499_666_774_154_541_6);
        let a0 = 1. + k / q + k * k;
        Biquad {
            b: [
                (vh + vb * k / q + k * k) / a0,
                2. * (k * k - vh) / a0,
                (vh - vb * k / q + k * k) / a0,
            ],
            a: [2. * (k * k - 1.) / a0, (1. - k / q + k * k) / a0],
            z: [0.; 2],
        }
    };
    let high_pass = {
        let f0 = 38.135_470_876_024_44;
        let q = 0.500_327_037_323_877_3;
        let k = (std::f64::consts::PI * f0 / sample_rate).tan();
        let a0 = 1. + k / q + k * k;
        Biquad {
            b: [1., -2., 1.],
            a: [2. * (k * k - 1.) / a0, (1. - k / q + k * k) / a0],
            z: [0.; 2],
        }
    };
    [shelf, high_pass]
}

/// BS.1770 Annex 2: 4x oversampling interpolator, 4 phases of 12 taps.
const TRUE_PEAK_PHASES: [[f64; 12]; 4] = [
    [
        0.001_708_984_375_0,
        0.010_986_328_125_0,
        -0.019_653_320_312_5,
        0.033_203_125_000_0,
        -0.059_448_242_187_5,
        0.137_329_101_562_5,
        0.972_167_968_750_0,
        -0.102_294_921_875_0,
        0.047_607_421_875_0,
        -0.026_611_328_125_0,
        0.014_892_578_125_0,
        -0.008_300_781_250_0,
    ],
    [
        -0.029_174_804_687_5,
        0.029_296_875_000_0,
        -0.051_757_812_500_0,
        0.089_111_328_125_0,
        -0.166_503_906_250_0,
        0.465_087_890_625_0,
        0.779_785_156_250_0,
        -0.200_317_382_812_5,
        0.101_562_500_000_0,
        -0.058_227_539_062_5,
        0.033_081_054_687_5,
        -0.018_920_898_437_5,
    ],
    [
        -0.018_920_898_437_5,
        0.033_081_054_687_5,
        -0.058_227_539_062_5,
        0.101_562_500_000_0,
        -0.200_317_382_812_5,
        0.779_785_156_250_0,
        0.465_087_890_625_0,
        -0.166_503_906_250_0,
        0.089_111_328_125_0,
        -0.051_757_812_500_0,
        0.029_296_875_000_0,
        -0.029_174_804_687_5,
    ],
    [
        -0.008_300_781_250_0,
        0.014_892_578_125_0,
        -0.026_611_328_125_0,
        0.047_607_421_875_0,
        -0.102_294_921_875_0,
        0.972_167_968_750_0,
        0.137_329_101_562_5,
        -0.059_448_242_187_5,
        0.033_203_125_000_0,
        -0.019_653_320_312_5,
        0.010_986_328_125_0,
        0.001_708_984_375_0,
    ],
];

/// Samples `true_peak` skips at once when they are too quiet to raise the peak.
const TRUE_PEAK_BLOCK: usize = 64;

fn true_peak(channel: &[f32]) -> f64 {
    let mut peak: f64 = channel.iter().fold(0., |m, s| m.max(f64::from(s.abs())));
    // The filter lags its input: its tail has the peaks between the last samples.
    let tail = TRUE_PEAK_PHASES[0].len() - 1;
    // No interpolated value is above the largest sample under the filter times this gain.
    let max_gain = TRUE_PEAK_PHASES
        .iter()
        .map(|phase| phase.iter().map(|c| c.abs()).sum::<f64>())
        .fold(0., f64::max)
        * (1. + 1e-9); // the rounding of the sums below

    let outputs = channel.len() + tail;
    for start in (0..outputs).step_by(TRUE_PEAK_BLOCK) {
        let block = start..(start + TRUE_PEAK_BLOCK).min(outputs);
        let inputs = &channel[start.saturating_sub(tail)..block.end.min(channel.len())];
        let loudest = inputs.iter().fold(0f32, |m, s| m.max(s.abs()));
        if f64::from(loudest) * max_gain <= peak {
            continue;
        }
        for n in block {
            // The newest sample first. Silence before the first (the index wraps) and after
            // the last sample.
            let window: [f64; 12] = std::array::from_fn(|k| {
                channel.get(n.wrapping_sub(k)).map_or(0., |s| f64::from(*s))
            });
            for phase in &TRUE_PEAK_PHASES {
                let acc: f64 = phase.iter().zip(&window).map(|(c, s)| c * s).sum();
                peak = peak.max(acc.abs());
            }
        }
    }
    peak
}

fn to_db(linear: f64) -> f64 {
    if linear > 0. {
        20. * linear.log10()
    } else {
        f64::NEG_INFINITY
    }
}

fn energy_to_lufs(mean_square: f64) -> f64 {
    if mean_square > 0. {
        -0.691 + 10. * mean_square.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// Loudness values are `-inf` for digital silence; JSON gets `null` for them.
fn finite(value: f64) -> Option<f64> {
    value.is_finite().then_some((value * 100.).round() / 100.)
}

/// Per 100 ms energies of a K-weighted stereo signal, the base of every loudness value.
pub struct LoudnessAnalysis {
    sample_rate: usize,
    hop: usize,
    /// Sum over channels of the squared K-weighted samples in each 100 ms hop.
    hops: Vec<f64>,
}

impl LoudnessAnalysis {
    pub fn new(left: &[f32], right: &[f32], sample_rate: usize) -> Self {
        let hop = (sample_rate / 10).max(1);
        let mut hops = vec![0.; left.len() / hop];
        for channel in [left, right] {
            let [mut shelf, mut high_pass] = k_weighting(sample_rate as f64);
            for (i, sample) in channel.iter().enumerate().take(hops.len() * hop) {
                let y = high_pass.process(shelf.process(f64::from(*sample)));
                hops[i / hop] += y * y;
            }
        }
        Self {
            sample_rate,
            hop,
            hops,
        }
    }

    fn hop_range(&self, samples: Range<usize>) -> Range<usize> {
        (samples.start / self.hop).min(self.hops.len())
            ..(samples.end / self.hop).min(self.hops.len())
    }

    /// Mean square of windows of `hops_per_window` hops starting at every hop of `range`.
    fn windows(&self, range: Range<usize>, hops_per_window: usize) -> Vec<f64> {
        if range.len() < hops_per_window {
            return Vec::new();
        }
        (range.start..=range.end - hops_per_window)
            .map(|i| {
                self.hops[i..i + hops_per_window].iter().sum::<f64>()
                    / (hops_per_window * self.hop) as f64
            })
            .collect()
    }

    /// Integrated (gated) loudness of a part of the signal in LUFS.
    /// The range is rounded down to 100 ms hops.
    pub fn integrated(&self, samples: Range<usize>) -> f64 {
        let blocks = self.windows(self.hop_range(samples), 4);
        let absolute = 10f64.powf((-70. + 0.691) / 10.);
        let gated: Vec<f64> = blocks.into_iter().filter(|z| *z >= absolute).collect();
        if gated.is_empty() {
            return f64::NEG_INFINITY;
        }
        let relative = gated.iter().sum::<f64>() / gated.len() as f64 * 0.1;
        let kept: Vec<&f64> = gated.iter().filter(|z| **z >= relative).collect();
        energy_to_lufs(kept.iter().copied().sum::<f64>() / kept.len() as f64)
    }

    /// Momentary (400 ms) loudness every 100 ms.
    pub fn momentary(&self) -> Vec<f64> {
        self.windows(0..self.hops.len(), 4)
            .into_iter()
            .map(energy_to_lufs)
            .collect()
    }

    /// Short-term (3 s) loudness every 100 ms.
    pub fn short_term(&self) -> Vec<f64> {
        self.windows(0..self.hops.len(), 30)
            .into_iter()
            .map(energy_to_lufs)
            .collect()
    }

    /// Loudness range (EBU Tech 3342) in LU.
    pub fn loudness_range(&self) -> Option<f64> {
        let short_term: Vec<f64> = self
            .windows(0..self.hops.len(), 30)
            .into_iter()
            .filter(|z| *z >= 10f64.powf((-70. + 0.691) / 10.))
            .collect();
        if short_term.is_empty() {
            return None;
        }
        let relative = short_term.iter().sum::<f64>() / short_term.len() as f64 * 0.01;
        let mut kept: Vec<f64> = short_term
            .into_iter()
            .filter(|z| *z >= relative)
            .map(energy_to_lufs)
            .collect();
        kept.sort_by(f64::total_cmp);
        let n = kept.len();
        let low = kept[((n - 1) as f64 * 0.10).round() as usize];
        let high = kept[((n - 1) as f64 * 0.95).round() as usize];
        Some(high - low)
    }

    /// Ranges (seconds) of at least `min_seconds` where the momentary loudness is below
    /// `threshold_lufs`.
    pub fn quiet_ranges(&self, threshold_lufs: f64, min_seconds: f64) -> Vec<Range<f64>> {
        let seconds = |samples: usize| samples as f64 / self.sample_rate as f64;
        let mut ranges = Vec::new();
        let mut start = None;
        let momentary = self.momentary();
        for (i, loudness) in momentary.iter().chain([&f64::INFINITY]).enumerate() {
            match (start, *loudness < threshold_lufs) {
                (None, true) => start = Some(i),
                (Some(s), false) => {
                    // A momentary block covers 4 hops: the quiet part ends where the block
                    // that hears the sound begins plus its length.
                    let first = s * self.hop;
                    let end = (i + 3) * self.hop;
                    // Subtracting rounded timestamps can drop a gap exactly at the minimum.
                    if seconds(end - first) >= min_seconds {
                        ranges.push(seconds(first)..seconds(end));
                    }
                    start = None;
                }
                _ => {}
            }
        }
        ranges
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SectionLoudness {
    pub name: String,
    pub start_seconds: f64,
    pub end_seconds: f64,
    /// Integrated loudness in LUFS, `null` for silence or less than one 400 ms block.
    pub integrated_lufs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
}

/// Everything `fframes audio analyze` reports.
#[derive(Debug, Clone, Serialize)]
pub struct AudioReport {
    pub duration_seconds: f64,
    pub sample_rate: usize,
    pub integrated_lufs: Option<f64>,
    pub loudness_range_lu: Option<f64>,
    pub max_momentary_lufs: Option<f64>,
    pub max_short_term_lufs: Option<f64>,
    pub sample_peak_dbfs: Option<f64>,
    pub true_peak_dbtp: Option<f64>,
    /// Samples beyond full scale (either channel), they distort once encoded.
    pub clipped_samples: usize,
    /// Parts quieter than -60 LUFS for at least a second.
    pub silent_ranges: Vec<[f64; 2]>,
    /// Loudness per scene or other named part.
    pub sections: Vec<SectionLoudness>,
}

/// Analyzes a stereo mix. `sections` are named sample ranges (usually the scenes).
/// A section is measured on its own, the sound around it does not count.
pub fn analyze_audio(
    left: &[f32],
    right: &[f32],
    sample_rate: usize,
    sections: &[(String, Range<usize>)],
) -> AudioReport {
    let loudness = LoudnessAnalysis::new(left, right, sample_rate);
    let sample_peak = f64::from(left.iter().chain(right).fold(0f32, |m, s| m.max(s.abs())));
    let peak_db =
        |left: &[f32], right: &[f32]| finite(to_db(true_peak(left).max(true_peak(right))));
    let max = |values: Vec<f64>| values.into_iter().fold(f64::NEG_INFINITY, f64::max);

    AudioReport {
        duration_seconds: left.len() as f64 / sample_rate as f64,
        sample_rate,
        integrated_lufs: finite(loudness.integrated(0..left.len())),
        loudness_range_lu: loudness.loudness_range().and_then(finite),
        max_momentary_lufs: finite(max(loudness.momentary())),
        max_short_term_lufs: finite(max(loudness.short_term())),
        sample_peak_dbfs: finite(to_db(sample_peak)),
        true_peak_dbtp: peak_db(left, right),
        clipped_samples: left.iter().chain(right).filter(|s| s.abs() > 1.).count(),
        silent_ranges: loudness
            .quiet_ranges(-60., 1.)
            .into_iter()
            .map(|r| {
                [
                    (r.start * 100.).round() / 100.,
                    (r.end * 100.).round() / 100.,
                ]
            })
            .collect(),
        sections: sections
            .iter()
            .map(|(name, range)| {
                let end = range.end.min(left.len());
                let start = range.start.min(end);
                let (left, right) = (&left[start..end], &right[start..end]);
                let loudness = LoudnessAnalysis::new(left, right, sample_rate);
                SectionLoudness {
                    name: name.clone(),
                    start_seconds: range.start as f64 / sample_rate as f64,
                    end_seconds: range.end as f64 / sample_rate as f64,
                    integrated_lufs: finite(loudness.integrated(0..left.len())),
                    true_peak_dbtp: peak_db(left, right),
                }
            })
            .collect(),
    }
}

/// Encodes stereo samples as a WAV file: 16-bit PCM with TPDF dither (plays everywhere) or
/// 32-bit float (keeps levels above full scale). `AudioMixer::write_wav` writes a mix without
/// holding it in memory.
pub fn encode_wav(left: &[f32], right: &[f32], sample_rate: usize, float: bool) -> Vec<u8> {
    let frames = left.len().min(right.len());
    let mut out = wav_header(frames, sample_rate, float);
    WavEncoder::new(float).encode(left, right, &mut out);
    out
}

/// Header of a stereo WAV file. Files beyond the 32-bit sizes of RIFF are RF64 (EBU Tech
/// 3306): the `ds64` chunk has the sizes and the 32-bit fields are all ones.
pub(crate) fn wav_header(frames: usize, sample_rate: usize, float: bool) -> Vec<u8> {
    let channels: u16 = 2;
    let bytes_per_sample: u16 = if float { 4 } else { 2 };
    let data_len = frames as u64 * u64::from(channels * bytes_per_sample);
    let mut out = Vec::with_capacity(94);

    let fmt_len: u32 = if float { 18 } else { 16 };
    let fact_len: u32 = if float { 12 } else { 0 };
    let riff_len = u64::from(4 + (8 + fmt_len) + fact_len + 8) + data_len;
    let rf64 = riff_len > u64::from(u32::MAX);
    let size = |size: u64| (if rf64 { u32::MAX } else { size as u32 }).to_le_bytes();
    out.extend_from_slice(if rf64 { b"RF64" } else { b"RIFF" });
    out.extend_from_slice(&size(riff_len));
    out.extend_from_slice(b"WAVE");
    if rf64 {
        let ds64_len: u32 = 28;
        out.extend_from_slice(b"ds64");
        out.extend_from_slice(&ds64_len.to_le_bytes());
        out.extend_from_slice(&(riff_len + 8 + u64::from(ds64_len)).to_le_bytes());
        out.extend_from_slice(&data_len.to_le_bytes());
        out.extend_from_slice(&(frames as u64).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
    }
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&fmt_len.to_le_bytes());
    out.extend_from_slice(&(if float { 3u16 } else { 1u16 }).to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&(sample_rate as u32).to_le_bytes());
    out.extend_from_slice(
        &(sample_rate as u32 * u32::from(channels) * u32::from(bytes_per_sample)).to_le_bytes(),
    );
    out.extend_from_slice(&(channels * bytes_per_sample).to_le_bytes());
    out.extend_from_slice(&(bytes_per_sample * 8).to_le_bytes());
    if float {
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(b"fact");
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&size(frames as u64));
    }
    out.extend_from_slice(b"data");
    out.extend_from_slice(&size(data_len));
    out
}

/// Encodes the samples of a WAV file block by block, the dither continues across blocks.
pub(crate) struct WavEncoder {
    float: bool,
    dither: u32,
}

impl WavEncoder {
    pub(crate) fn new(float: bool) -> Self {
        Self {
            float,
            dither: 0x9E37_79B9,
        }
    }

    pub(crate) fn encode(&mut self, left: &[f32], right: &[f32], out: &mut Vec<u8>) {
        out.reserve(left.len().min(right.len()) * if self.float { 8 } else { 4 });

        // Deterministic TPDF dither: two uniform values from a xorshift generator.
        let state = &mut self.dither;
        let mut uniform = || {
            *state ^= *state << 13;
            *state ^= *state >> 17;
            *state ^= *state << 5;
            *state as f32 / u32::MAX as f32
        };

        for (&left, &right) in left.iter().zip(right) {
            for sample in [left, right] {
                if self.float {
                    out.extend_from_slice(&sample.to_le_bytes());
                } else {
                    let dither = uniform() - uniform();
                    let value = (sample * 32767. + dither).round().clamp(-32768., 32767.) as i16;
                    out.extend_from_slice(&value.to_le_bytes());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(frequency: f64, amplitude: f32, seconds: f64, rate: usize) -> Vec<f32> {
        (0..(seconds * rate as f64) as usize)
            .map(|i| {
                amplitude
                    * (2. * std::f64::consts::PI * frequency * i as f64 / rate as f64).sin() as f32
            })
            .collect()
    }

    #[test]
    fn k_weighting_matches_the_spec_at_48k() {
        let [shelf, high_pass] = k_weighting(48000.);
        let close = |a: f64, b: f64| (a - b).abs() < 1e-12;
        assert!(close(shelf.b[0], 1.535_124_859_586_97));
        assert!(close(shelf.b[1], -2.691_696_189_406_38));
        assert!(close(shelf.b[2], 1.198_392_810_852_85));
        assert!(close(shelf.a[0], -1.690_659_293_182_41));
        assert!(close(shelf.a[1], 0.732_480_774_215_85));
        assert!(close(high_pass.a[0], -1.990_047_454_833_98));
        assert!(close(high_pass.a[1], 0.990_072_250_366_21));
    }

    #[test]
    fn full_scale_997hz_sine_in_one_channel_reads_minus_3_lufs() {
        // BS.1770: a 0 dBFS 997 Hz sine in one front channel measures -3.01 LKFS.
        let rate = 48000;
        let left = sine(997., 1., 5., rate);
        let right = vec![0.; left.len()];
        let report = analyze_audio(&left, &right, rate, &[]);
        let lufs = report.integrated_lufs.unwrap();
        assert!((lufs + 3.01).abs() < 0.05, "{lufs}");
        assert!(report.true_peak_dbtp.unwrap().abs() < 0.1);
        assert_eq!(report.clipped_samples, 0);
    }

    #[test]
    fn true_peak_includes_the_last_samples() {
        // Phase 1 gives (0.465088 + 0.779785) * 0.85 between the two samples.
        let mut channel = [0.; 16];
        channel[14..].fill(0.85);
        assert!((to_db(true_peak(&channel)) - 0.49).abs() < 0.01);
    }

    #[test]
    fn true_peak_skips_only_blocks_that_cannot_raise_it() {
        fn every_sample(channel: &[f32]) -> f64 {
            let mut peak: f64 = channel.iter().fold(0., |m, s| m.max(f64::from(s.abs())));
            for n in 0..channel.len() + 11 {
                for phase in &TRUE_PEAK_PHASES {
                    let sum: f64 = (0..12)
                        .filter_map(|k| Some((phase[k], *channel.get(n.checked_sub(k)?)?)))
                        .map(|(c, s)| c * f64::from(s))
                        .sum();
                    peak = peak.max(sum.abs());
                }
            }
            peak
        }

        // The loudest part lies at the start, across two blocks, inside one and at the end.
        for (loud, len) in [(0, 200), (60, 200), (100, 200), (195, 200), (0, 5), (0, 0)] {
            let channel: Vec<f32> = (0..len)
                .map(|i| {
                    let level = if (loud..loud + 8).contains(&i) {
                        0.9
                    } else {
                        0.5
                    };
                    level * (i as f32 * 2.3).sin()
                })
                .collect();
            assert_eq!(true_peak(&channel), every_sample(&channel), "{loud} {len}");
        }

        // The quiet blocks are skipped, except the one that starts with the end of this peak.
        let mut edge = vec![0.; 200];
        edge[62..64].fill(0.85);
        assert_eq!(true_peak(&edge), every_sample(&edge));

        let mut broken = sine(997., 0.5, 0.01, 48000);
        broken[100] = f32::NAN;
        assert_eq!(true_peak(&broken), every_sample(&broken));
    }

    #[test]
    fn stereo_minus_23() {
        // EBU Tech 3341 test 1: stereo 1 kHz sine at -23 dBFS reads -23 LUFS.
        let rate = 48000;
        let tone = sine(1000., 10f32.powf(-23. / 20.), 20., rate);
        let report = analyze_audio(&tone, &tone, rate, &[]);
        let lufs = report.integrated_lufs.unwrap();
        assert!((lufs + 23.).abs() < 0.1, "{lufs}");
    }

    #[test]
    fn quiet_ranges_include_the_minimum_duration_at_any_position() {
        let mut analysis = LoudnessAnalysis {
            sample_rate: 44100,
            hop: 4410,
            hops: vec![1.; 60],
        };
        for gap in [10..20, 22..31, 33..43] {
            analysis.hops[gap].fill(0.);
        }
        // 4.3 - 3.3 is below 1.0 in floating point.
        assert_eq!(analysis.quiet_ranges(-60., 1.), [1.0..2.0, 3.3..4.3]);
    }

    #[test]
    fn silence_and_sections() {
        let rate = 44100;
        let mut left = vec![0.; rate * 3];
        left.extend(sine(440., 0.5, 3., rate));
        let report = analyze_audio(
            &left,
            &left,
            rate,
            &[
                ("quiet".into(), 0..rate * 3),
                ("tone".into(), rate * 3..rate * 6),
            ],
        );
        assert_eq!(report.silent_ranges.len(), 1);
        assert!(report.silent_ranges[0][0] < 0.1 && report.silent_ranges[0][1] > 2.9);
        assert_eq!(report.sections[0].integrated_lufs, None);
        assert!(report.sections[1].integrated_lufs.is_some());
    }

    #[test]
    fn sections_do_not_hear_the_sound_around_them() {
        let rate = 48000;
        let frame = rate / 30;
        let mut mix = sine(997., 0.5, 2. / 30., rate);
        mix.resize(24 * frame, 0.);
        mix.extend(sine(997., 0.5, 2. / 30., rate));
        mix.resize(26 * frame, 0.);

        // 400 ms scenes that start between the 100 ms hops of the mix.
        let sections = [
            ("silent".into(), 2 * frame..14 * frame),
            ("tone at the end".into(), 14 * frame..26 * frame),
        ];
        let report = analyze_audio(&mix, &mix, rate, &sections);
        assert_eq!(report.sections[0].integrated_lufs, None);
        assert!(report.sections[1].integrated_lufs.is_some());
    }

    #[test]
    fn wav_headers() {
        let pcm = encode_wav(&[0.5, -0.5], &[0., 1.], 44100, false);
        assert_eq!(&pcm[0..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(pcm[4..8].try_into().unwrap()) as usize,
            pcm.len() - 8
        );
        assert_eq!(pcm.len(), 44 + 8);

        let float = encode_wav(&[0.5], &[0.25], 48000, true);
        assert_eq!(float.len(), 58 + 8);
        assert_eq!(u16::from_le_bytes(float[20..22].try_into().unwrap()), 3);
        assert_eq!(&float[58..62], &0.5f32.to_le_bytes());
    }

    #[test]
    fn wav_headers_switch_to_rf64_beyond_4_gib() {
        // The largest float file whose RIFF size still fits, and one more frame.
        let frames = (u32::MAX as usize - 50) / 8;
        let small = wav_header(frames, 48000, true);
        assert_eq!(&small[..4], b"RIFF");
        assert_eq!(small[4..8], (frames as u32 * 8 + 50).to_le_bytes());

        let frames = frames as u64 + 1;
        let large = wav_header(frames as usize, 48000, true);
        assert_eq!(&large[..16], b"RF64\xff\xff\xff\xffWAVEds64");
        assert_eq!(
            large[20..28],
            (large.len() as u64 - 8 + frames * 8).to_le_bytes()
        );
        assert_eq!(large[28..36], (frames * 8).to_le_bytes());
        assert_eq!(large[36..44], frames.to_le_bytes());
        assert!(large.ends_with(b"data\xff\xff\xff\xff"));
    }
}
