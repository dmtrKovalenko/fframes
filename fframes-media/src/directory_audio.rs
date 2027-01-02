use std::{
    borrow::Cow,
    fs::File,
    io::{self, Read, Seek, Write},
    path::PathBuf,
    sync::OnceLock,
};

use memmap2::Mmap;

use crate::{
    PreloadedAudioData,
    audio_decoder::{AudioDecoder, ChannelMode},
    error::Result,
};

// Keep short clips in their original vectors. After 4 MiB per channel,
// write subsequent samples in blocks of 256 KiB per channel.
const IN_MEMORY_SAMPLES: usize = 1 << 20;
const BLOCK_SAMPLES: usize = 1 << 16;

/// Backing for a single `MediaDirectory` entry. A provider borrows the directory
/// for its entire lifetime, including any clones of the provider.
#[derive(Default)]
pub struct DirectoryAudio(OnceLock<Vec<Mmap>>);

impl DirectoryAudio {
    pub fn decode(&self, path: &PathBuf) -> Result<PreloadedAudioData<'_>> {
        // Re-preparing a directory must read the file again. An earlier
        // provider may still borrow the first snapshot, so never overwrite
        // it or accumulate old versions until the directory is dropped.
        if self.0.get().is_some() {
            return PreloadedAudioData::decode_raw_file_stereo(None, path);
        }

        let mut decoder = AudioDecoder::new_with_channels(path, None, ChannelMode::KeepStereo)?;
        let mut spool = Spool::default();
        let (rate, channels) = decoder.decode_channels_with(|channels| spool.push(channels))?;
        drop(decoder);

        match self.finish(spool, rate, channels) {
            Ok(audio) => Ok(audio),
            Err(error) => {
                // Even the committed prefix cannot be trusted. The writer and
                // its buffers have been dropped before retrying from scratch.
                crate::log::warn!("Cannot recover temporary audio, decoding again: {error}");
                PreloadedAudioData::decode_raw_file_stereo(None, path)
            }
        }
    }

    fn finish(
        &self,
        mut spool: Spool,
        rate: u32,
        mut channels: Vec<Vec<f32>>,
    ) -> io::Result<PreloadedAudioData<'_>> {
        if let Some(maps) = spool.map(&mut channels)?
            && self.0.set(maps).is_ok()
        {
            let maps = self.0.get().unwrap();
            return Ok(PreloadedAudioData {
                samples: channel(&maps[0]),
                right: maps.get(1).map(channel),
                sample_rate: rate,
            });
        }

        // A failed write, a failed mapping, or another thread preparing the
        // same directory must not drop audio, even inside a video container.
        spool.restore(&mut channels)?;
        Ok(PreloadedAudioData::from_channels(rate, channels))
    }
}

fn channel(map: &Mmap) -> Cow<'_, [f32]> {
    Cow::Borrowed(bytemuck::cast_slice(map))
}

#[derive(Default)]
struct Spool {
    files: Vec<File>,
    // Only count samples successfully written to *every* channel. A write
    // error may leave a partial block in one or both files.
    committed: usize,
    failed: bool,
}

impl Spool {
    fn push(&mut self, channels: &mut [Vec<f32>]) {
        let limit = if self.files.is_empty() {
            IN_MEMORY_SAMPLES
        } else {
            BLOCK_SAMPLES
        };
        if !self.failed
            && channels[0].len() >= limit
            && let Err(error) = self.write(channels)
        {
            crate::log::warn!("Cannot store temporary audio, using memory instead: {error}");
            self.failed = true;
            // Release the files promptly, especially if the temporary volume is
            // full. On a read failure the tail stays intact for a final retry.
            let _ = self.restore(channels);
        }
    }

    fn write(&mut self, channels: &mut [Vec<f32>]) -> io::Result<()> {
        if self.files.is_empty() {
            self.files = (0..channels.len())
                .map(|_| tempfile::tempfile())
                .collect::<io::Result<_>>()?;
        }
        for (file, channel) in self.files.iter_mut().zip(channels.iter()) {
            // Write silence too. Sparse holes on tmpfs may need allocation
            // when the map is read, too late for the in-memory fallback.
            file.write_all(bytemuck::cast_slice(channel))?;
        }
        let first = self.committed == 0;
        self.committed += channels[0].len();
        for channel in channels {
            if first {
                *channel = Vec::new();
            } else {
                channel.clear();
            }
        }
        Ok(())
    }

    fn map(&mut self, channels: &mut [Vec<f32>]) -> io::Result<Option<Vec<Mmap>>> {
        if self.files.is_empty() || self.failed || self.write(channels).is_err() {
            return Ok(None);
        }
        // A delayed writeback failure makes the contents of the entire file
        // suspect. Retry from the original input instead of reading it back.
        for file in &self.files {
            file.sync_data()?;
        }
        Ok(self
            .files
            .iter()
            .map(|file| {
                // SAFETY: each backing file is a private temporary file. We
                // never write again and close our writers before returning
                // the read-only slices. The user's input is never mapped.
                unsafe { Mmap::map(file) }.ok()
            })
            .collect())
    }

    fn restore(&mut self, channels: &mut [Vec<f32>]) -> io::Result<()> {
        if self.committed != 0 {
            let mut restored = Vec::with_capacity(channels.len());
            for (file, tail) in self.files.iter_mut().zip(channels.iter()) {
                file.rewind()?;
                let mut samples = vec![0.; self.committed + tail.len()];
                let (prefix, suffix) = samples.split_at_mut(self.committed);
                file.read_exact(bytemuck::cast_slice_mut(prefix))?;
                suffix.copy_from_slice(tail);
                restored.push(samples);
            }
            channels.swap_with_slice(&mut restored);
        }
        self.files.clear();
        self.committed = 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_silence_and_partial_tail_cross_the_spill_boundary() {
        let mut spool = Spool::default();
        let mut channels = [vec![0.; IN_MEMORY_SAMPLES - 1]];
        spool.push(&mut channels);
        assert!(spool.files.is_empty());
        channels[0].push(0.);
        spool.push(&mut channels);
        assert_eq!(channels[0].len(), 0);

        let tail = [-0., 0.25, f32::from_bits(0x7fc0_1234)];
        channels[0].extend(tail);
        let maps = spool.map(&mut channels).unwrap().unwrap();
        assert_eq!(maps.len(), 1);
        let mono = channel(&maps[0]);
        let (silence, actual) = mono.split_at(IN_MEMORY_SAMPLES);
        assert!(silence.iter().all(|sample| sample.to_bits() == 0));
        assert_eq!(
            bytemuck::cast_slice::<_, u32>(actual),
            tail.map(f32::to_bits)
        );
    }

    #[test]
    fn competing_preparations_keep_their_own_samples() {
        let entry = DirectoryAudio::default();
        let prepare = |sample| {
            let mut spool = Spool::default();
            let mut channels = vec![vec![sample]];
            spool.write(&mut channels).unwrap();
            channels[0].push(-sample);
            entry.finish(spool, 48_000, channels).unwrap()
        };
        // Both preparations began before the entry had a backing file.
        let first = prepare(0.25);
        let second = prepare(0.75);
        assert!(matches!(first.samples, Cow::Borrowed(_)));
        assert!(matches!(second.samples, Cow::Owned(_)));
        assert_eq!(&*first.samples, &[0.25, -0.25]);
        assert_eq!(&*second.samples, &[0.75, -0.75]);
    }

    #[test]
    fn failed_right_write_restores_both_channels_exactly_once() {
        // The left write succeeds, but the right file only allows reading.
        let mut left = tempfile::tempfile().unwrap();
        left.write_all(&0.5_f32.to_ne_bytes()).unwrap();
        let mut right = tempfile::NamedTempFile::new().unwrap();
        right.write_all(&(-0.5_f32).to_ne_bytes()).unwrap();
        let mut spool = Spool {
            files: vec![left, File::open(right.path()).unwrap()],
            committed: 1,
            failed: false,
        };
        let mut channels = [vec![0.25; BLOCK_SAMPLES], vec![-0.25; BLOCK_SAMPLES]];
        spool.push(&mut channels);
        assert!(spool.files.is_empty());
        channels[0].push(-0.);
        channels[1].push(0.);
        spool.push(&mut channels);
        assert!(spool.map(&mut channels).unwrap().is_none());
        spool.restore(&mut channels).unwrap();
        for (channel, sign) in channels.iter().zip([1_f32, -1.]) {
            assert_eq!(channel.len(), BLOCK_SAMPLES + 2);
            assert_eq!(channel[0].to_bits(), (sign * 0.5).to_bits());
            assert!(
                channel[1..=BLOCK_SAMPLES]
                    .iter()
                    .all(|sample| sample.to_bits() == (sign * 0.25).to_bits())
            );
            assert_eq!(channel[BLOCK_SAMPLES + 1].to_bits(), (sign * -0.).to_bits());
        }
    }
}
