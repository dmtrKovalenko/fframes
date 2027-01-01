use core::f32::consts::PI;
use libm::cosf;
use std::sync::OnceLock;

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
/// New vector with Hann window applied to the values.
pub fn hamming_window(samples: &[f32]) -> Vec<f32> {
    let mut windowed_samples = Vec::with_capacity(samples.len());
    let samples_len_f32 = samples.len() as f32;
    for (i, sample) in samples.iter().enumerate() {
        let multiplier = 0.54 - (0.46 * (2.0 * PI * i as f32 / cosf(samples_len_f32 - 1.0)));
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

/// The coefficients of `window` for `N` samples, a power of two up to 1024 (the FFT sizes).
/// Each table is computed once: a spectrum is windowed several times per video frame.
pub(crate) fn window_coefficients<const N: usize>(window: WindowFunction) -> &'static [f32] {
    const SIZES: usize = 11;
    static HANN: [OnceLock<Vec<f32>>; SIZES] = [const { OnceLock::new() }; SIZES];
    static HAMMING: [OnceLock<Vec<f32>>; SIZES] = [const { OnceLock::new() }; SIZES];

    const { assert!(N.is_power_of_two() && N.ilog2() < SIZES as u32) };
    let tables = match window {
        WindowFunction::Hann => &HANN,
        WindowFunction::Hamming => &HAMMING,
    };
    tables[N.ilog2() as usize].get_or_init(|| apply_window_function(window, &[1.; N]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coefficient_tables_match_the_window_functions() {
        fn check<const N: usize>() {
            let samples: [f32; N] = std::array::from_fn(|i| (i as f32 * 0.7).sin());
            for window in [WindowFunction::Hann, WindowFunction::Hamming] {
                let expected = apply_window_function(window, &samples);
                let actual: Vec<f32> = window_coefficients::<N>(window)
                    .iter()
                    .zip(samples)
                    .map(|(coefficient, sample)| coefficient * sample)
                    .collect();
                assert_eq!(actual, expected, "{window:?} {N}");
            }
        }
        check::<2>();
        check::<256>();
        check::<1024>();
    }
}
