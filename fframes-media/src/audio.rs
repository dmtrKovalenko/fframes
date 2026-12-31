use std::borrow::Cow;

#[derive(Clone, Debug)]
pub struct PreloadedAudioData<'a> {
    /// The only channel of a mono file or the left channel of a stereo file.
    pub samples: Cow<'a, [f32]>,
    pub sample_rate: u32,
    /// The right channel of a stereo file, same length as `samples`.
    pub right: Option<Cow<'a, [f32]>>,
}

impl PreloadedAudioData<'_> {
    pub fn is_stereo(&self) -> bool {
        self.right.is_some()
    }

    /// `(left, right)`; for mono files both are the same channel.
    pub fn channels(&self) -> (&[f32], &[f32]) {
        let left = self.samples.as_ref();
        (left, self.right.as_deref().unwrap_or(left))
    }

    pub fn duration_in_seconds(&self) -> f32 {
        self.samples.len() as f32 / self.sample_rate as f32
    }

    pub fn duration_in_frames(&self, fps: usize) -> usize {
        self.samples.len() * fps / self.sample_rate as usize
    }

    pub fn get_range(&self, range: std::ops::Range<usize>) -> Option<&[f32]> {
        self.samples.get(range)
    }

    fn frame_start(&self, frame: usize, fps: u128) -> Option<usize> {
        // The product can exceed usize even when the quotient fits, especially on wasm32.
        let ticks = frame as u128 * u128::from(self.sample_rate);
        usize::try_from(ticks.checked_div(fps)?).ok()
    }

    fn frame_range(&self, length: usize, frame: usize, fps: i64) -> Option<std::ops::Range<usize>> {
        let start = self.frame_start(frame, u128::try_from(fps).ok()?)?;
        Some(start..start.checked_add(length)?)
    }

    /// Samples of the left (or only) channel from the start of `frame` to the end
    /// of the file. Returns `None` past the end or for a zero frame rate.
    pub fn samples_from_frame(&self, frame: usize, fps: usize) -> Option<&[f32]> {
        self.samples.get(self.frame_start(frame, fps as u128)?..)
    }

    /// Exactly `length` samples from the start of `frame`, or `None` if any are missing.
    pub fn get_frame_data(&self, length: usize, frame: usize, fps: i64) -> Option<&[f32]> {
        self.samples.get(self.frame_range(length, frame, fps)?)
    }

    /// Like `get_frame_data` but averages both channels of stereo files.
    pub fn get_frame_data_mono(
        &self,
        length: usize,
        frame: usize,
        fps: i64,
    ) -> Option<Cow<'_, [f32]>> {
        let range = self.frame_range(length, frame, fps)?;
        let left = self.samples.get(range.clone())?;
        match self.right.as_deref() {
            Some(right) => Some(Cow::Owned(
                left.iter()
                    .zip(right.get(range)?)
                    .map(|(l, r)| (l + r) * 0.5)
                    .collect(),
            )),
            None => Some(Cow::Borrowed(left)),
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn decode_raw_file(
        sample_rate: Option<u32>,
        filename: &std::path::PathBuf,
    ) -> crate::error::Result<Self> {
        use crate::audio_decoder::AudioDecoder;

        let mut decoder = AudioDecoder::new(filename, sample_rate)?;
        let (sample_rate, samples) = decoder.decode_all_samples()?;

        Ok(PreloadedAudioData {
            samples: Cow::Owned(samples),
            sample_rate,
            right: None,
        })
    }

    /// Decodes a file keeping stereo: mono files stay mono, stereo files keep both channels
    /// and files with more channels are downmixed to stereo.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn decode_raw_file_stereo(
        sample_rate: Option<u32>,
        filename: &std::path::PathBuf,
    ) -> crate::error::Result<Self> {
        use crate::audio_decoder::{AudioDecoder, ChannelMode};

        let mut decoder =
            AudioDecoder::new_with_channels(filename, sample_rate, ChannelMode::KeepStereo)?;
        let (sample_rate, mut channels) = decoder.decode_all_channels()?;
        let right = (channels.len() > 1).then(|| Cow::Owned(channels.pop().unwrap_or_default()));
        let samples = channels.pop().unwrap_or_default();

        Ok(PreloadedAudioData {
            samples: Cow::Owned(samples),
            sample_rate,
            right,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_reads_require_the_entire_range() {
        let audio = PreloadedAudioData {
            samples: Cow::Borrowed(&[1., 2., 3., 4.]),
            sample_rate: 2,
            right: Some(Cow::Borrowed(&[5., 6., 7., 8.])),
        };

        assert_eq!(audio.get_frame_data(2, 1, 1).unwrap(), [3., 4.]);
        assert_eq!(&*audio.get_frame_data_mono(2, 1, 1).unwrap(), &[5., 6.]);
        assert_eq!(audio.samples_from_frame(1, 1).unwrap(), [3., 4.]);
        assert_eq!(audio.samples_from_frame(2, 1), Some(&[][..]));
        assert_eq!(audio.samples_from_frame(3, 1), None);
        for (length, frame, fps) in [
            (3, 1, 1),
            (usize::MAX, 1, 1),
            (1, usize::MAX, 1),
            (1, 0, 0),
            (1, 0, -1),
        ] {
            assert!(audio.get_frame_data(length, frame, fps).is_none());
            assert!(audio.get_frame_data_mono(length, frame, fps).is_none());
        }

        // The product overflows usize even though the sample index is just 2.
        let half = usize::MAX / 2;
        assert_eq!(
            audio.get_frame_data(2, half + 1, half as i64).unwrap(),
            [3., 4.]
        );
    }
}
