//! Recorded samples: decoded once through ffmpeg, kept as 48 kHz stereo.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};

use crate::dsp::{self, Biquad, SR, samples};

/// Two channels of the same length.
#[derive(Debug, Clone, Default)]
pub struct Stereo {
    pub l: Vec<f32>,
    pub r: Vec<f32>,
    /// Seconds from the start to the moment that belongs on the cue.
    pub lead: f32,
}

impl Stereo {
    pub fn silence(n: usize) -> Self {
        Self { l: vec![0.0; n], r: vec![0.0; n], lead: 0.0 }
    }

    pub fn mono(x: Vec<f32>) -> Self {
        Self { r: x.clone(), l: x, lead: 0.0 }
    }

    pub fn len(&self) -> usize {
        self.l.len()
    }

    pub fn seconds(&self) -> f32 {
        self.len() as f32 / SR
    }

    pub fn mid(&self) -> Vec<f32> {
        self.l.iter().zip(&self.r).map(|(l, r)| 0.5 * (l + r)).collect()
    }

    /// The part between two times. Past the end there is silence.
    pub fn cut(&self, from: f32, to: f32) -> Self {
        let part = |x: &[f32]| {
            let a = samples(from).min(x.len());
            let mut out = x[a..samples(to).clamp(a, x.len())].to_vec();
            out.resize(samples(to - from), 0.0);
            out
        };
        Self { l: part(&self.l), r: part(&self.r), lead: (self.lead - from).max(0.0) }
    }

    /// Starts just before the first loud moment and puts that moment on the cue.
    pub fn trimmed(&self) -> Self {
        let from = (self.onset() - 0.004).max(0.0);
        let mut out = self.cut(from, self.seconds()).fade(0.003, 0.01);
        out.lead = self.onset() - from;
        out
    }

    pub fn lead(mut self, seconds: f32) -> Self {
        self.lead = seconds;
        self
    }

    pub fn each(mut self, change: impl Fn(&mut Vec<f32>)) -> Self {
        change(&mut self.l);
        change(&mut self.r);
        self
    }

    pub fn filter(self, filters: &[Biquad]) -> Self {
        self.each(|x| dsp::filter(x, filters))
    }

    pub fn repitch(mut self, ratio: f32) -> Self {
        self.lead /= ratio;
        self.each(|x| *x = dsp::repitch(x, ratio))
    }

    pub fn fade(self, rise: f32, fall: f32) -> Self {
        self.each(|x| dsp::fade(x, rise, fall))
    }

    pub fn gain(self, gain: f32) -> Self {
        self.each(|x| dsp::scale(x, gain))
    }

    /// Backwards. What was the attack is now the end, and that belongs on the cue.
    pub fn reversed(mut self) -> Self {
        self.lead = self.seconds() - self.lead;
        self.each(|x| x.reverse())
    }

    pub fn peak(&self) -> f32 {
        dsp::peak(&self.l).max(dsp::peak(&self.r))
    }

    /// The loudest 50 ms.
    pub fn loudness(&self) -> f32 {
        let hop = samples(0.05);
        let top = |x: &[f32]| dsp::envelope(x, hop).into_iter().fold(0.0, f32::max);
        top(&self.l).max(top(&self.r))
    }

    /// Scales the highest peak to `db` below full scale.
    pub fn peak_at(self, db: f32) -> Self {
        let gain = dsp::db(db) / self.peak().max(1e-6);
        self.gain(gain)
    }

    /// Scales the loudest 50 ms to `db`.
    pub fn loud_at(self, db: f32) -> Self {
        let gain = dsp::db(db) / self.loudness().max(1e-6);
        self.gain(gain)
    }

    /// The first moment that reaches a part of the peak: where the ear hears it start.
    pub fn onset(&self) -> f32 {
        onset(&self.mid(), 0.25)
    }

    /// Multiplies with a gain that depends on the time in seconds.
    pub fn shape(self, gain: impl Fn(f32) -> f32) -> Self {
        self.each(|x| {
            for (i, v) in x.iter_mut().enumerate() {
                *v *= gain(i as f32 / SR);
            }
        })
    }
}

/// The first moment with `part` of the peak level, in seconds.
pub fn onset(x: &[f32], part: f32) -> f32 {
    let limit = dsp::peak(x) * part;
    x.iter().position(|v| v.abs() >= limit).unwrap_or(0) as f32 / SR
}

/// The sample folder. A sample that can not be read is silent and is reported at the end.
#[derive(Debug)]
pub struct Library {
    root: PathBuf,
    cache: Mutex<HashMap<String, Arc<Stereo>>>,
    problems: Mutex<Vec<String>>,
}

impl Library {
    pub fn new(root: PathBuf) -> Self {
        Self { root, cache: Mutex::default(), problems: Mutex::default() }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    pub fn report(&self, problem: String) {
        self.problems.lock().unwrap_or_else(PoisonError::into_inner).push(problem);
    }

    pub fn problems(&self) -> Vec<String> {
        self.problems.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn cached(&self, key: &str, load: impl FnOnce() -> Option<Stereo>) -> Arc<Stereo> {
        if let Some(clip) = self.cache.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
            return Arc::clone(clip);
        }
        let clip = Arc::new(load().unwrap_or_default());
        let mut cache = self.cache.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(cache.entry(key.to_owned()).or_insert(clip))
    }

    /// A sample as it was recorded.
    pub fn raw(&self, name: &str) -> Arc<Stereo> {
        self.cached(name, || {
            let decoded = decode(&self.path(name));
            if decoded.is_none() {
                self.report(format!("can not read the sample {name}"));
            }
            decoded
        })
    }

    /// A sample to work on: a copy without its offset from zero.
    pub fn get(&self, name: &str) -> Stereo {
        self.raw(name).as_ref().clone().filter(&[Biquad::highpass(18.0, 0.7)])
    }

    pub fn mono(&self, name: &str) -> Vec<f32> {
        self.get(name).mid()
    }

    /// A short sound: cut to its attack, with its highest peak at full scale.
    pub fn hit(&self, name: &str) -> Stereo {
        self.get(name).trimmed().peak_at(0.0)
    }

    /// Sound that is packed as base64 in a JavaScript file, and the text around it.
    pub fn packed(&self, name: &str) -> (Arc<Stereo>, String) {
        let text = std::fs::read_to_string(self.path(name)).unwrap_or_default();
        let start = text.find("\"data\"").and_then(|i| Some(i + 7 + text[i + 7..].find('"')? + 1));
        let Some((start, end)) = start.and_then(|a| Some((a, a + text[a..].find('"')?))) else {
            self.report(format!("no sound in {name}"));
            return (Arc::default(), String::new());
        };
        let clip = self.cached(name, || {
            let file = scratch(&format!("{:016x}.mp3", fingerprint(&(name, end))));
            std::fs::write(&file, base64(&text[start..end])).ok()?;
            decode(&file)
        });
        (clip, text[end..].to_owned())
    }
}

/// A file in the temporary folder of this program.
pub fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join("fix-the-moon-soundtrack");
    let _ = std::fs::create_dir_all(&folder);
    folder.join(name)
}

pub fn fingerprint(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

fn base64(text: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut bits, mut count) = (0_u32, 0);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        bits = bits << 6 | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
        }
    }
    out
}

/// Decodes any audio file. The result is kept in the temporary folder.
pub fn decode(path: &Path) -> Option<Stereo> {
    let info = std::fs::metadata(path).ok()?;
    let key = fingerprint(&(path, info.len(), info.modified().ok()));
    let kept = scratch(&format!("{key:016x}.f32"));
    let bytes = if let Ok(bytes) = std::fs::read(&kept) {
        bytes
    } else {
        let run = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(["-ac", "2", "-ar", "48000", "-f", "f32le", "-"])
            .output()
            .ok()?;
        if !run.status.success() || run.stdout.is_empty() {
            return None;
        }
        let _ = std::fs::write(&kept, &run.stdout);
        run.stdout
    };
    let mut clip = Stereo::default();
    for frame in bytes.chunks_exact(8) {
        clip.l.push(f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]));
        clip.r.push(f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]));
    }
    Some(clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_text_becomes_bytes() {
        assert_eq!(base64("bW9vbg=="), b"moon");
        assert_eq!(base64("bW9vbnM="), b"moons");
    }
}
