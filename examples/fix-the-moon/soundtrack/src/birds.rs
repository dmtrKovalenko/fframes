//! The voices of the birds: recorded calls. The pitch of a call is traced, everything that
//! is not near that line (wind, other birds) is left away, and what remains, with its breath
//! and its roughness, can be moved to any pitch and length.

use crate::dsp::{Biquad, Complex, Fft, Rng, SR, filter, hertz, samples, smooth};
use crate::sample::Library;

/// One syllable of a bird.
#[derive(Debug, Clone, Default)]
pub struct Syllable {
    /// Pitch and loudness for every millisecond.
    hertz: Vec<f32>,
    level: Vec<f32>,
    /// The recording as seen from its own pitch: what is left when the pitch stands still.
    voice: Vec<Complex>,
}

/// Samples of the recording for each value of a voice.
const STEP: usize = 8;

/// The recorded syllables. Only winding ones: a level note, however real, sounds like a
/// whistle.
#[derive(Debug)]
pub struct Birds {
    /// Phrases of a third of a second.
    pub songs: Vec<Syllable>,
    /// Quick falls.
    pub falls: Vec<Syllable>,
    /// Phrases of smaller birds.
    pub small: Vec<Syllable>,
}

const LOW: (f32, f32) = (1500.0, 4400.0);

impl Birds {
    pub fn load(lib: &Library) -> Self {
        let trace = |file: &str, parts: &[(f32, f32)], band: (f32, f32)| -> Vec<Syllable> {
            let sound = lib.mono(&format!("game-sounds/opengameart/{file}.mp3"));
            parts
                .iter()
                .map(|&(from, to)| Syllable::trace(&sound, from, to, band))
                .collect()
        };
        Self {
            falls: trace(
                "bird-1",
                &[(0.62, 0.74), (1.015, 1.15), (1.42, 1.55), (1.88, 2.02)],
                (2800.0, 4500.0),
            ),
            songs: trace(
                "forest-1",
                &[
                    (0.0, 0.34),
                    (0.64, 0.95),
                    (1.72, 2.0),
                    (2.2, 2.5),
                    (2.76, 3.02),
                    (4.76, 5.02),
                    (6.38, 6.74),
                    (9.5, 9.96),
                ],
                LOW,
            ),
            small: Self::robin(
                lib,
                &[(1.13, 1.86, 4400.0, 7000.0), (0.68, 1.12, 3000.0, 5200.0)],
            ),
        }
    }
}

impl Birds {
    /// The question of the first bird: a short note, and a longer one that climbs to `high`.
    pub fn question(&self, high: f32, seconds: f32, rng: &mut Rng) -> [Vec<f32>; 2] {
        const LOW: f32 = 105.0;
        let (one, two) = (&self.songs[0], &self.small[0]);
        let start = hertz(LOW - 1.0);
        let climb = hertz(high) / start;
        [
            one.at_note(LOW, 0.13 / one.seconds(), 0.5, rng),
            two.sing(seconds / two.seconds(), 0.5, rng, |hz, place| {
                start * climb.powf(smooth(0.1, 0.95, place)) * (hz / two.center()).powf(0.3)
            }),
        ]
    }

    fn robin(lib: &Library, parts: &[(f32, f32, f32, f32)]) -> Vec<Syllable> {
        let sound = lib.mono("earshot/chirp-robin.mp3");
        parts
            .iter()
            .map(|&(from, to, low, high)| Syllable::trace(&sound, from, to, (low, high)))
            .collect()
    }
}

impl Syllable {
    fn trace(x: &[f32], from: f32, to: f32, band: (f32, f32)) -> Self {
        const WINDOW: usize = 480;
        const HOP: usize = 48;
        let fft = Fft::new(2048);
        let start = samples(from);
        let frames = samples(to - from) / HOP;
        let bin = SR / fft.len() as f32;
        let (lo, hi) = ((band.0 / bin) as usize, (band.1 / bin) as usize);
        let spectra: Vec<Vec<f32>> = (0..frames)
            .map(|f| {
                let at = (start + f * HOP).saturating_sub(WINDOW / 2);
                let mut frame = vec![Complex::default(); fft.len()];
                for (i, v) in frame.iter_mut().take(WINDOW).enumerate() {
                    let w = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos();
                    v.re = x.get(at + i).copied().unwrap_or(0.0) * w;
                }
                fft.forward(&mut frame);
                frame[..=hi + 1].iter().map(|c| c.abs()).collect()
            })
            .collect();
        let best = |s: &[f32], lo: usize, hi: usize| {
            (lo..=hi)
                .max_by(|&a, &b| s[a].total_cmp(&s[b]))
                .unwrap_or(lo)
        };
        let mut hertz = vec![0.0; frames];
        let mut level = vec![0.0; frames];
        let peaks: Vec<f32> = spectra.iter().map(|s| s[best(s, lo, hi)]).collect();
        let Some(loudest) = (0..frames).max_by(|&a, &b| peaks[a].total_cmp(&peaks[b])) else {
            return Self::default();
        };
        // Follow the line from its loudest point in both directions.
        let mut follow = |order: &mut dyn Iterator<Item = usize>| {
            let mut last = best(&spectra[loudest], lo, hi);
            for f in order {
                let reach = 7;
                let s = &spectra[f];
                let k = best(
                    s,
                    last.saturating_sub(reach).max(lo),
                    (last + reach).min(hi),
                );
                let (a, b, c) = (
                    s[k - 1].max(1e-9).ln(),
                    s[k].max(1e-9).ln(),
                    s[k + 1].max(1e-9).ln(),
                );
                let offset = 0.5 * (a - c) / (a - 2.0 * b + c).min(-1e-6);
                hertz[f] = (k as f32 + offset.clamp(-0.5, 0.5)) * bin;
                level[f] = s[k];
                last = k;
            }
        };
        follow(&mut (loudest..frames));
        follow(&mut (0..loudest).rev());
        let top = level.iter().fold(1e-9_f32, |a, b| a.max(*b));
        for v in &mut level {
            *v = ((*v / top - 0.03) / 0.97).max(0.0);
        }
        // Smooth, and still as quick as a bird.
        let soften = |x: &[f32], reach: usize| -> Vec<f32> {
            (0..x.len())
                .map(|i| {
                    let part = &x[i.saturating_sub(reach)..(i + reach + 1).min(x.len())];
                    part.iter().sum::<f32>() / part.len() as f32
                })
                .collect()
        };
        let (hertz, level) = (soften(&hertz, 2), soften(&level, 2));
        let voice = Self::unwind(
            &x[start.min(x.len())..(start + frames * HOP).min(x.len())],
            &hertz,
            &level,
        );
        Self {
            hertz,
            level,
            voice,
        }
    }

    /// Turns the recording back by its own pitch, so that only its colour is left.
    fn unwind(x: &[f32], hertz: &[f32], level: &[f32]) -> Vec<Complex> {
        // How far the voice may stray from the traced line.
        const WIDTH: f32 = 420.0;
        let mut phase = 0.0_f64;
        let (mut re, mut im) = (Vec::with_capacity(x.len()), Vec::with_capacity(x.len()));
        for (i, v) in x.iter().enumerate() {
            let ms = i as f32 / 48.0;
            phase += std::f64::consts::TAU * f64::from(between(hertz, ms) / SR);
            let gate = smooth(0.01, 0.07, between(level, ms));
            re.push(2.0 * v * gate * phase.cos() as f32);
            im.push(-2.0 * v * gate * phase.sin() as f32);
        }
        for part in [&mut re, &mut im] {
            // Forwards and backwards, so that nothing is late.
            for _ in 0..2 {
                filter(part, &[Biquad::lowpass(WIDTH, 0.6)]);
                part.reverse();
            }
        }
        let mut voice: Vec<Complex> = re
            .iter()
            .zip(&im)
            .step_by(STEP)
            .map(|(re, im)| Complex { re: *re, im: *im })
            .collect();
        let top = voice.iter().map(|c| c.abs()).fold(1e-9_f32, f32::max);
        for c in &mut voice {
            *c = Complex {
                re: c.re / top,
                im: c.im / top,
            };
        }
        voice
    }

    pub fn seconds(&self) -> f32 {
        self.level.len() as f32 / 1000.0
    }

    /// The pitch where the syllable is loudest.
    pub fn center(&self) -> f32 {
        let (sum, weight) = self
            .hertz
            .iter()
            .zip(&self.level)
            .fold((0.0, 0.0), |(s, w), (h, l)| (s + h * l, w + l));
        if weight > 0.0 { sum / weight } else { 2300.0 }
    }

    /// Sings the syllable. `voice` maps the traced pitch and the place in the syllable (0 to
    /// 1) to the pitch that is sung. A `bright` voice has more overtones when it is loud.
    pub fn sing(
        &self,
        stretch: f32,
        bright: f32,
        rng: &mut Rng,
        voice: impl Fn(f32, f32) -> f32,
    ) -> Vec<f32> {
        let n = samples(self.seconds() * stretch);
        let mut phase = f64::from(rng.unit());
        let mut out: Vec<f32> = (0..n)
            .map(|i| {
                let place = i as f32 / n as f32;
                let hz = voice(
                    between(&self.hertz, place * (self.hertz.len().max(1) - 1) as f32),
                    place,
                );
                phase += std::f64::consts::TAU * f64::from(hz.clamp(300.0, 12_000.0) / SR);
                let at = place * (self.voice.len().max(1) - 1) as f32;
                let (k, t) = (at as usize, at.fract());
                let get = |k: usize| self.voice.get(k).copied().unwrap_or_default();
                let (a, b) = (get(k), get(k + 1));
                let c = Complex {
                    re: a.re + (b.re - a.re) * t,
                    im: a.im + (b.im - a.im) * t,
                };
                let (sin, cos) = phase.sin_cos();
                let tone = c.mul(Complex {
                    re: cos as f32,
                    im: sin as f32,
                });
                // The square of a tone is its octave.
                let octave = tone.mul(tone);
                0.7 * tone.re + 0.22 * bright * octave.re
            })
            .collect();
        crate::dsp::fade(&mut out, 0.002, 0.006);
        out
    }

    /// The syllable moved so that its centre is a note.
    pub fn at_note(&self, midi: f32, stretch: f32, bright: f32, rng: &mut Rng) -> Vec<f32> {
        let ratio = hertz(midi) / self.center();
        self.sing(stretch, bright, rng, |hz, _| hz * ratio)
    }

    /// A note of the tune, sung like a bird sings: it winds its way in, and rests on the
    /// note for the second half.
    pub fn as_tune(&self, midi: f32, seconds: f32, wild: f32, rng: &mut Rng) -> Vec<f32> {
        let (goal, center) = (hertz(midi), self.center());
        self.sing(seconds / self.seconds(), 0.6, rng, |hz, place| {
            let free = wild * smooth(0.62, 0.3, place) + 0.12;
            let flutter = 1.0
                + 0.006
                    * (std::f32::consts::TAU * 24.0 * place * seconds).sin()
                    * smooth(0.4, 0.9, place);
            goal * (hz / center).powf(free) * flutter
        })
    }
}

/// Reads a line of values between its points.
fn between(x: &[f32], place: f32) -> f32 {
    let (k, t) = (place as usize, place.fract());
    let at = |k: usize| x.get(k).or(x.last()).copied().unwrap_or(0.0);
    at(k) + (at(k + 1) - at(k)) * t
}
