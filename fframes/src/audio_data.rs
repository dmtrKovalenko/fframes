use crate::{TimeBase, audio_window_functions, media};
use std::ops::Range;

#[derive(Clone, Debug)]
pub enum AudioData<'a> {
    Preloaded(media::PreloadedAudioData<'a>),
    Lazy,
}

impl AudioData<'_> {
    pub fn duration_in_seconds(&self) -> f32 {
        match self {
            AudioData::Lazy => 0.,
            AudioData::Preloaded(data) => data.duration_in_seconds(),
        }
    }

    pub fn duration_in_frames(&self, tb: &TimeBase) -> usize {
        match self {
            AudioData::Lazy => 0,
            AudioData::Preloaded(data) => data.duration_in_frames(tb.fps),
        }
    }

    pub fn duration_in_samples(&self) -> usize {
        match self {
            AudioData::Lazy => 0,
            AudioData::Preloaded(data) => data.samples.len(),
        }
    }

    pub fn sample_rate(&self) -> u32 {
        match self {
            AudioData::Lazy => 0,
            AudioData::Preloaded(data) => data.sample_rate,
        }
    }

    pub fn get_range(&self, range: Range<usize>) -> Option<&[f32]> {
        match self {
            AudioData::Preloaded(data) => data.get_range(range),
            AudioData::Lazy => None,
        }
    }

    pub fn get_frame_data(&self, length: usize, frame: usize, fps: i64) -> &[f32] {
        match self {
            AudioData::Preloaded(data) => data.get_frame_data(length, frame, fps).unwrap_or(&[]),
            AudioData::Lazy => &[],
        }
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
    /// Number of samples per FFT. Silence follows the end of the file.
    pub sample_size: SampleSize,
    /// Set to zero to use only the current frame's spectrum.
    pub smooth_level: usize,
    pub window: Option<audio_window_functions::WindowFunction>,
}

fn fft_buffer<const N: usize>(
    samples: &[f32],
    window: Option<audio_window_functions::WindowFunction>,
) -> [f32; N] {
    let mut buffer = [0.; N];
    let count = samples.len().min(N);
    buffer[..count].copy_from_slice(&samples[..count]);

    if let Some(window) = window {
        let coefficients = audio_window_functions::window_coefficients::<N>(window);
        for (sample, coefficient) in buffer.iter_mut().zip(coefficients) {
            *sample *= coefficient;
        }
    }
    buffer
}

fn apply_fft_to_frame(
    sample_size: &SampleSize,
    window: Option<audio_window_functions::WindowFunction>,
    samples: &[f32],
) -> Vec<microfft::Complex32> {
    use microfft::real;

    match sample_size {
        SampleSize::S2 => real::rfft_2(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S4 => real::rfft_4(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S8 => real::rfft_8(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S16 => real::rfft_16(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S32 => real::rfft_32(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S64 => real::rfft_64(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S128 => real::rfft_128(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S256 => real::rfft_256(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S512 => real::rfft_512(&mut fft_buffer(samples, window)).to_vec(),
        SampleSize::S1024 => real::rfft_1024(&mut fft_buffer(samples, window)).to_vec(),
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
    let samples = match audio {
        AudioData::Preloaded(data) => data.samples_from_frame(frame, fps as i64).unwrap_or(&[]),
        AudioData::Lazy => &[],
    };
    let mut spectrum = apply_fft_to_frame(sample_size, *window, samples);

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
    fn zero_smoothing_uses_only_the_current_scene_frame() {
        // Four samples per frame: silence, one cycle, then a constant signal.
        let audio = AudioData::Preloaded(media::PreloadedAudioData {
            samples: vec![0., 0., 0., 0., 0., 1., 0., -1., 1., 1., 1., 1.].into(),
            sample_rate: 120,
            right: None,
        });
        let spectrum = |index, smooth_level| {
            crate::Frame::new(index, 100 + index, 30).visualize_audio_frame(VisualizeFrameInput {
                audio: &audio,
                sample_size: SampleSize::S4,
                smooth_level,
                window: None,
            })
        };

        assert_eq!(spectrum(0, 0), [0., 0.]);
        assert_eq!(spectrum(1, 0), [0., 2.]);
        assert_eq!(spectrum(2, 0), [4., 0.]);
        assert_eq!(spectrum(3, 0), [0., 0.]);
        // Level one still averages the previous frame with the current one.
        assert_eq!(spectrum(3, 1), [2., 0.]);
    }

    #[test]
    fn test_prettify_spectrum() {
        assert_eq!(
            center_spectrum_low_frequencies([1., 2., 3., 4., 5., 6., 7., 8.].as_slice()),
            vec![7., 5., 3., 1., 2., 4., 6., 8.]
        );
    }

    #[test]
    fn spectrum_pads_the_last_samples_with_silence() {
        let audio = AudioData::Preloaded(media::PreloadedAudioData {
            samples: vec![1.; 2000].into(),
            sample_rate: 48_000,
            right: None,
        });
        // The DC bin counts the ones in the window. At 48 fps a frame is 1000 samples.
        let dc = |frame| {
            let input = VisualizeFrameInput {
                audio: &audio,
                sample_size: SampleSize::S1024,
                smooth_level: 1,
                window: None,
            };
            get_visualization(frame, 48, &input)[0]
        };
        assert_eq!([dc(0), dc(1), dc(2), dc(3)], [1024., 1000., 0., 0.]);
    }
}
