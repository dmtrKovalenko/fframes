use crate::{TimeBase, audio_window_functions, media};
use std::{convert::TryInto, ops::Range};

#[derive(Clone, Debug)]
pub enum AudioData<'a> {
    Preloaded(media::PreloadedAudioData<'a>),
    /// A file that is decoded the first time something reads its samples or its length.
    #[cfg(not(target_arch = "wasm32"))]
    Deferred(DeferredAudioData),
}

/// An audio file (or the audio track of a video file) of a `MediaDirectory`. It is opened
/// when the directory is processed and decoded once, on the first read from any thread.
/// Commands that only draw frames do not pay for audio they never read.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Debug)]
pub struct DeferredAudioData {
    path: std::path::PathBuf,
    probe: media::AudioProbe,
    decoded: std::sync::OnceLock<Result<media::PreloadedAudioData<'static>, String>>,
    warned: std::sync::OnceLock<()>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DeferredAudioData {
    /// Opens the file without decoding it. Fails when it has no audio that can be decoded.
    pub fn open(path: impl Into<std::path::PathBuf>) -> Result<Self, media::FFramesMediaError> {
        let path = path.into();
        let probe = media::PreloadedAudioData::probe_raw_file_stereo(&path)?;
        Ok(Self {
            path,
            probe,
            decoded: std::sync::OnceLock::new(),
            warned: std::sync::OnceLock::new(),
        })
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    /// Whether something has read the samples (or the length of compressed audio) yet.
    pub fn is_decoded(&self) -> bool {
        matches!(self.decoded.get(), Some(Ok(_)))
    }

    /// The decoded file. The first call decodes it; calls from other threads wait for it.
    pub fn decoded(&self) -> crate::error::Result<&media::PreloadedAudioData<'static>> {
        self.decoded
            .get_or_init(|| {
                media::PreloadedAudioData::decode_raw_file_stereo(None, &self.path)
                    .inspect(|data| {
                        debug_assert!(
                            self.probe
                                .samples
                                .is_none_or(|samples| samples == data.samples.len()),
                            "{}: counted {:?} samples, decoded {}",
                            self.path.display(),
                            self.probe.samples,
                            data.samples.len()
                        );
                    })
                    .map_err(|error| format!("{}: {error:?}", self.path.display()))
            })
            .as_ref()
            .map_err(|error| {
                crate::error::FFramesError::MediaError(
                    media::FFramesMediaError::AudioDecodingError(error.clone()),
                )
            })
    }

    /// Samples per channel and the sample rate. Compressed audio is decoded for it: its
    /// packets do not tell the exact number of samples their decoder returns.
    fn length(&self) -> crate::error::Result<(usize, u32)> {
        match (self.decoded.get(), self.probe.samples) {
            (None, Some(samples)) => Ok((samples, self.probe.sample_rate)),
            _ => self
                .decoded()
                .map(|data| (data.samples.len(), data.sample_rate)),
        }
    }

    /// For the readers that have no way to return an error: says it once.
    fn decoded_or_warn(&self) -> Option<&media::PreloadedAudioData<'static>> {
        self.decoded()
            .inspect_err(|error| {
                self.warned.get_or_init(|| eprintln!("fframes: {error}"));
            })
            .ok()
    }
}

impl<'a> AudioData<'a> {
    /// The decoded samples. A deferred file is decoded by the first call; `None` when that
    /// fails (`try_preloaded` returns the error).
    pub fn preloaded(&self) -> Option<&media::PreloadedAudioData<'a>> {
        match self {
            AudioData::Preloaded(data) => Some(data),
            #[cfg(not(target_arch = "wasm32"))]
            AudioData::Deferred(deferred) => deferred.decoded_or_warn(),
        }
    }

    /// Like `preloaded` with the reason a deferred file could not be decoded.
    pub fn try_preloaded(&self) -> crate::error::Result<&media::PreloadedAudioData<'a>> {
        match self {
            AudioData::Preloaded(data) => Ok(data),
            #[cfg(not(target_arch = "wasm32"))]
            AudioData::Deferred(deferred) => deferred.decoded(),
        }
    }

    /// Samples per channel and the sample rate, decoding a deferred file only when its
    /// length is not known without it.
    pub fn try_length(&self) -> crate::error::Result<(usize, u32)> {
        match self {
            AudioData::Preloaded(data) => Ok((data.samples.len(), data.sample_rate)),
            #[cfg(not(target_arch = "wasm32"))]
            AudioData::Deferred(deferred) => deferred.length(),
        }
    }

    /// Whether `try_length` has to decode the file first.
    pub(crate) fn length_needs_decoding(&self) -> bool {
        match self {
            AudioData::Preloaded(_) => false,
            #[cfg(not(target_arch = "wasm32"))]
            AudioData::Deferred(deferred) => {
                !deferred.is_decoded() && deferred.probe.samples.is_none()
            }
        }
    }

    /// Decodes the deferred files among `audio` on several threads and returns the first
    /// error. Call it before reading many files one after another (the mixer does).
    pub fn decode_all<'data>(
        audio: impl IntoIterator<Item = &'data AudioData<'data>>,
    ) -> crate::error::Result<()> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            use rayon::prelude::*;

            let pending: Vec<&DeferredAudioData> = audio
                .into_iter()
                .filter_map(|audio| match audio {
                    // A file that failed before is kept: its error is the result.
                    AudioData::Deferred(deferred) if !deferred.is_decoded() => Some(deferred),
                    _ => None,
                })
                .collect();
            pending
                .par_iter()
                .try_for_each(|deferred| deferred.decoded().map(|_| ()))
        }
        #[cfg(target_arch = "wasm32")]
        {
            let _ = audio;
            Ok(())
        }
    }

    fn length(&self) -> (usize, u32) {
        match self {
            AudioData::Preloaded(data) => (data.samples.len(), data.sample_rate),
            #[cfg(not(target_arch = "wasm32"))]
            AudioData::Deferred(deferred) => deferred
                .length()
                .inspect_err(|error| {
                    deferred
                        .warned
                        .get_or_init(|| eprintln!("fframes: {error}"));
                })
                .unwrap_or((0, 0)),
        }
    }

    pub fn duration_in_seconds(&self) -> f32 {
        let (samples, sample_rate) = self.length();
        if sample_rate == 0 {
            return 0.;
        }
        samples as f32 / sample_rate as f32
    }

    pub fn duration_in_frames(&self, tb: &TimeBase) -> usize {
        let (samples, sample_rate) = self.length();
        if sample_rate == 0 {
            return 0;
        }
        samples * tb.fps / sample_rate as usize
    }

    pub fn duration_in_samples(&self) -> usize {
        self.length().0
    }

    pub fn sample_rate(&self) -> u32 {
        self.length().1
    }

    pub fn get_range(&self, range: Range<usize>) -> Option<&[f32]> {
        self.preloaded()?.get_range(range)
    }

    pub fn get_frame_data(&self, length: usize, frame: usize, fps: i64) -> &[f32] {
        self.preloaded()
            .and_then(|data| data.get_frame_data(length, frame, fps))
            .unwrap_or(&[])
    }
}

#[derive(Debug)]
pub enum SampleSize {
    S2,
    S4,
    S8,
    S16,
    S32,
    S64,
    S128,
    S256,
    S512,
    S1024,
}

#[derive(Debug)]
pub struct VisualizeFrameInput<'a> {
    pub audio: &'a AudioData<'a>,
    pub sample_size: SampleSize,
    pub smooth_level: usize,
    pub window: Option<audio_window_functions::WindowFunction>,
}

#[allow(clippy::unnecessary_lazy_evaluations)]
fn apply_fft_to_frame(
    sample_size: &SampleSize,
    window: &Option<audio_window_functions::WindowFunction>,
    audio_data: &AudioData,
    frame: usize,
    fps: i64,
) -> Vec<microfft::Complex32> {
    let apply_window = |size| -> Vec<f32> {
        let samples_per_frame = audio_data.get_frame_data(size, frame, fps);
        if let Some(window_function) = window {
            audio_window_functions::apply_window_function(*window_function, samples_per_frame)
        } else {
            samples_per_frame.to_vec()
        }
    };

    match sample_size {
        SampleSize::S2 => {
            let mut buffer: [_; 2] = apply_window(2).try_into().unwrap_or_else(|_| [0.0; 2]);
            microfft::real::rfft_2(&mut buffer).to_vec()
        }
        SampleSize::S4 => {
            let mut buffer: [_; 4] = apply_window(4).try_into().unwrap_or_else(|_| [0.0; 4]);
            microfft::real::rfft_4(&mut buffer).to_vec()
        }
        SampleSize::S8 => {
            let mut buffer: [_; 8] = apply_window(8).try_into().unwrap_or_else(|_| [0.0; 8]);
            microfft::real::rfft_8(&mut buffer).to_vec()
        }
        SampleSize::S16 => {
            let mut buffer: [_; 16] = apply_window(16).try_into().unwrap_or_else(|_| [0.0; 16]);
            microfft::real::rfft_16(&mut buffer).to_vec()
        }
        SampleSize::S32 => {
            let mut buffer: [_; 32] = apply_window(32).try_into().unwrap_or_else(|_| [0.0; 32]);

            microfft::real::rfft_32(&mut buffer).to_vec()
        }
        SampleSize::S64 => {
            let mut buffer: [_; 64] = apply_window(64).try_into().unwrap_or_else(|_| [0.0; 64]);
            microfft::real::rfft_64(&mut buffer).to_vec()
        }
        SampleSize::S128 => {
            let mut buffer: [_; 128] = apply_window(128).try_into().unwrap_or_else(|_| [0.0; 128]);

            microfft::real::rfft_128(&mut buffer).to_vec()
        }
        SampleSize::S256 => {
            let mut buffer: [_; 256] = apply_window(256).try_into().unwrap_or_else(|_| [0.0; 256]);
            microfft::real::rfft_256(&mut buffer).to_vec()
        }
        SampleSize::S512 => {
            let mut buffer: [_; 512] = apply_window(512).try_into().unwrap_or_else(|_| [0.0; 512]);
            microfft::real::rfft_512(&mut buffer).to_vec()
        }
        SampleSize::S1024 => {
            let mut buffer: [_; 1024] = apply_window(1024)
                .try_into()
                .unwrap_or_else(|_| [0.0; 1024]);
            microfft::real::rfft_1024(&mut buffer).to_vec()
        }
    }
}

pub fn get_visualization(
    frame: usize,
    fps: usize,
    VisualizeFrameInput {
        sample_size,
        audio,
        window,
        ..
    }: &VisualizeFrameInput,
) -> Vec<f32> {
    // TODO cache the results per frame to avoid same frame calculation when smoothing
    let mut spectrum = apply_fft_to_frame(sample_size, window, audio, frame, fps as i64);

    // since the real-valued coefficient at the Nyquist frequency is packed into the
    // imaginary part of the DC bin, it must be cleared before computing the amplitudes
    spectrum[0].im = 0.0;

    spectrum.iter().map(|x| x.norm()).collect::<Vec<f32>>()
}

/// Prettifies audio spectrum by moving low frequencies (first elements) in the middle and all the other
/// elements to be proportionally positioned to the edges from the middle
///
/// Stranger if you are reading this comment you might be interested in implementation and how
/// to make it more efficient and faster. Here is a great place to help fframes by changing implementation
/// of this function to be in-place and do not allocate.
pub fn center_spectrum_low_frequencies(spectrum: &[f32]) -> Vec<f32> {
    let mut pretty_spectrum = vec![0.0; spectrum.len()];
    let mid = spectrum.len() / 2 - 1;

    for (i, _) in spectrum.iter().enumerate() {
        pretty_spectrum[i] = match i {
            i if i < mid => spectrum[(mid - i) * 2],
            i if i == mid => spectrum[0],
            _ => spectrum[(i - mid) * 2 - 1],
        };
    }

    pretty_spectrum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_prettify_spectrum() {
        assert_eq!(
            center_spectrum_low_frequencies([1., 2., 3., 4., 5., 6., 7., 8.].as_slice()),
            vec![7., 5., 3., 1., 2., 4., 6., 8.]
        );
    }
}
