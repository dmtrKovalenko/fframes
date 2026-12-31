use core::f32::consts::PI;
use libm::cosf;

/// Applies a Hann window (<https://en.wikipedia.org/wiki/Window_function#Hann_and_Hamming_windows>)
/// to an array of samples.
///
/// ## Return value
/// New vector with Hann window applied to the values.
pub fn hann_window(samples: &[f32]) -> Vec<f32> {
    let mut windowed_samples = Vec::with_capacity(samples.len());
    for i in 0..samples.len() {
        let multiplier = 0.5 * (1.0 - cosf((2.0 * PI * i as f32) / (samples.len() as f32)));

        windowed_samples.push(multiplier * samples[i]);
    }

    windowed_samples
}

/// Applies a Hamming window (<https://en.wikipedia.org/wiki/Window_function#Hann_and_Hamming_windows>)
/// to an array of samples.
///
/// ## Return value
/// New vector with Hamming window applied to the values.
pub fn hamming_window(samples: &[f32]) -> Vec<f32> {
    if samples.len() < 2 {
        return samples.to_vec();
    }

    let mut windowed_samples = Vec::with_capacity(samples.len());
    let samples_len_f32 = samples.len() as f32;
    for (i, sample) in samples.iter().enumerate() {
        let multiplier = 0.54 - 0.46 * cosf(2.0 * PI * i as f32 / (samples_len_f32 - 1.0));
        windowed_samples.push(multiplier * *sample);
    }
    windowed_samples
}

#[derive(Debug, Clone, Copy)]
pub enum WindowFunction {
    Hann,
    Hamming,
}

pub fn apply_window_function(window: WindowFunction, samples: &[f32]) -> Vec<f32> {
    match window {
        WindowFunction::Hann => hann_window(samples),
        WindowFunction::Hamming => hamming_window(samples),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hamming_window_uses_hamming_coefficients() {
        let windowed = hamming_window(&[1.0; 5]);
        let expected = [0.08, 0.54, 1.0, 0.54, 0.08];

        assert_eq!(windowed.len(), expected.len());
        for (actual, expected) in windowed.iter().zip(expected) {
            assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
        }
    }

    #[test]
    fn hamming_window_keeps_short_inputs() {
        assert_eq!(hamming_window(&[]), Vec::<f32>::new());
        assert_eq!(hamming_window(&[0.5]), vec![0.5]);
    }
}
