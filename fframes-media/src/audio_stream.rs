//! Audio that stays in its file: [`AudioStream`] knows the exact length of a file without
//! decoding it, and an [`AudioStreamReader`] decodes the part that is read.
//!
//! The length rests on one fact: past the first packets and before the last ones, every
//! packet tells how many samples its decoder returns. So the length is the samples of the
//! first packets and of the last packets, decoded for real (encoder delay, padding, edit
//! lists and garbage after the last frame are theirs), plus the sizes of the packets in
//! between, which are only read. A file that does not fit (trims in the middle, packets
//! without a size or a byte position) is not opened as a stream and is decoded into memory
//! as before.
//!
//! A reader returns the samples a decode of the whole file has at a position, bit for bit,
//! wherever it reads:
//!
//! - PCM, FLAC, ALAC, MP3 and Vorbis decoders forget everything older than a few packets
//!   (`AudioDecoder::restarts_exactly`), so the reader restarts [`PREROLL_PACKETS`] before
//!   the position;
//! - the other decoders carry state from the first packet on (AAC draws its noise bands
//!   from one random sequence), so the reader decodes forward to the position, from the
//!   start of the file when the position is behind it. Reading in order costs the same for
//!   both; [`AudioStreamReader::set_approximate`] restarts these too, for a preview.
use crate::PreloadedAudioData;
use crate::audio_decoder::{AudioDecoder, ChannelMode, HeldPacket, PacketInfo};
use crate::error::Result;
use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Packets decoded and thrown away after a seek. MP3 needs the most: a frame can use up to
/// 511 bytes of the frames before it.
const PREROLL_PACKETS: usize = 16;
/// Packets at the end of the file that the index decodes to learn the length.
const TAIL_PACKETS: usize = 16;
/// The stream is regular once this many packets in a row decoded to the size they state.
const REGULAR_RUN: usize = 4;

/// A packet a reader can restart from.
#[derive(Debug, Clone, Copy)]
struct SeekPoint {
    ts: i64,
    pos: i64,
    /// Position of the first sample of the packet.
    sample: usize,
}

#[derive(Debug)]
struct AudioIndex {
    sample_rate: u32,
    channels: usize,
    samples: usize,
    /// About two per second, in file order.
    points: Vec<SeekPoint>,
    /// See `AudioDecoder::restarts_exactly`.
    restarts_exactly: bool,
    /// The largest packet between the first and the last packets, in samples.
    max_packet_samples: usize,
}

impl AudioIndex {
    /// `None` when the packets of the file do not tell its length.
    fn build(mut decoder: AudioDecoder) -> Result<Option<Self>> {
        let sample_rate = decoder.out_sample_rate();
        let mut scratch = vec![Vec::new(); decoder.out_channels()];
        // The samples of the read packet, and whether all of it decoded. A packet that fails
        // can still return samples (a WAV cut inside a sample), and a full decode keeps them.
        let mut decode = |decoder: &mut AudioDecoder| -> (usize, bool) {
            scratch.iter_mut().for_each(Vec::clear);
            let decoded = decoder.decode_read_packet(&mut scratch).is_ok();
            (scratch[0].len(), decoded)
        };

        // The first packets are decoded until the decoder returns what the packets state.
        let mut position = 0;
        let mut regular_run = 0;
        let mut last_pos;
        loop {
            let Some(info) = decoder.read_packet() else {
                return Ok(None);
            };
            last_pos = info.pos;
            // A full decode ends at a packet that fails: the file is short, decode it.
            let (decoded, true) = decode(&mut decoder) else {
                return Ok(None);
            };
            position += decoded;
            if decoded > 0 && !info.trimmed && info.samples == Some(decoded) {
                regular_run += 1;
                if regular_run == REGULAR_RUN {
                    break;
                }
            } else {
                regular_run = 0;
            }
        }

        // The packets in between are only read. The last ones are kept to decode them.
        let mut points: Vec<SeekPoint> = Vec::new();
        let mut held: VecDeque<(HeldPacket, usize, bool)> = VecDeque::new();
        let mut max_packet_samples = 0;
        let mut regular_packets = 0_usize;
        let mut first_irregular = None;
        while let Some(info) = decoder.read_packet() {
            if info.pos < 0 {
                return Ok(None);
            }
            let regular = !info.trimmed && info.samples.is_some();
            if !regular && first_irregular.is_none() {
                first_irregular = Some(regular_packets);
            }
            let samples = info.samples.unwrap_or(0);
            max_packet_samples = max_packet_samples.max(samples);

            // Several packets can share a position (an Ogg page, a laced Matroska block):
            // the demuxer starts at the first of them.
            let spaced = points
                .last()
                .is_none_or(|point| position - point.sample >= sample_rate as usize / 2);
            if regular && first_irregular.is_none() && info.pos != last_pos && spaced {
                points.push(SeekPoint {
                    ts: info.ts,
                    pos: info.pos,
                    sample: position,
                });
            }
            last_pos = info.pos;

            if held.len() == PREROLL_PACKETS + TAIL_PACKETS {
                held.pop_front();
            }
            held.push_back((decoder.clone_read_packet(), position, regular));
            position += samples;
            regular_packets += 1;
        }

        // Too short to restart anywhere, or trimmed before its last packets.
        if held.len() < PREROLL_PACKETS + TAIL_PACKETS
            || first_irregular.is_some_and(|first| first + TAIL_PACKETS < regular_packets)
        {
            return Ok(None);
        }

        // The last packets are decoded like a full decode decodes them, after a pre-roll.
        // A full decode ends at the first packet that fails and keeps what it returned.
        let tail_start = held[PREROLL_PACKETS].1;
        let mut tail = 0;
        let mut packet = 0;
        let mut failed_at = None;
        decoder.redecode(held.iter().map(|(held, ..)| held), |decoder| {
            if failed_at.is_none() {
                let (decoded, whole) = decode(decoder);
                if packet >= PREROLL_PACKETS {
                    tail += decoded;
                }
                if !whole {
                    failed_at = Some(packet);
                }
            }
            packet += 1;
            Ok(())
        })?;
        // The file ends before the last packets: decode it.
        if failed_at.is_some_and(|packet| packet < PREROLL_PACKETS) {
            return Ok(None);
        }
        scratch.iter_mut().for_each(Vec::clear);
        decoder.drain(&mut scratch)?;
        tail += scratch[0].len();
        // The seek points of the last packets are not needed: a reader gets there from
        // the point before them.
        points.retain(|point| point.sample < tail_start);

        Ok(Some(Self {
            sample_rate,
            channels: decoder.out_channels(),
            samples: tail_start + tail,
            points,
            restarts_exactly: decoder.restarts_exactly(),
            max_packet_samples,
        }))
    }
}

/// An audio file, or the audio of a video file, that is decoded while it is read.
///
/// Opening reads the packets of the file once without decoding them: the length is exact,
/// the same number of samples `PreloadedAudioData::decode_raw_file_stereo` returns. Samples
/// are read through [`AudioStream::reader`]; every reader has its own decoder, so readers on
/// different threads do not wait for each other.
#[derive(Debug, Clone)]
pub struct AudioStream {
    path: PathBuf,
    index: Arc<AudioIndex>,
    /// See `AudioStream::decoded`.
    decoded: Arc<OnceLock<Option<PreloadedAudioData<'static>>>>,
}

impl AudioStream {
    /// Files shorter than this are not worth a decoder per reader: decode them once.
    pub const MIN_SECONDS: f64 = 30.;

    /// Opens `path` as a stream. `Ok(None)` for a file that has to be decoded as a whole
    /// instead: one shorter than `min_seconds` by its container, or one whose packets do
    /// not tell its length.
    pub fn open(path: impl Into<PathBuf>, min_seconds: f64) -> Result<Option<Self>> {
        let path = path.into();
        let decoder = AudioDecoder::new_with_channels(&path, None, ChannelMode::KeepStereo)?;
        if is_short(&decoder, min_seconds) {
            return Ok(None);
        }
        Ok(AudioIndex::build(decoder)?.map(|index| Self::new(path, index)))
    }

    /// Opens `path` as a stream, or decodes it when `open` would return `None`.
    pub fn open_or_decode(path: impl Into<PathBuf>, min_seconds: f64) -> Result<OpenedAudio> {
        let path = path.into();
        let mut decoder = AudioDecoder::new_with_channels(&path, None, ChannelMode::KeepStereo)?;
        if is_short(&decoder, min_seconds) {
            return decoder.decode_all_preloaded().map(OpenedAudio::Decoded);
        }
        Ok(match AudioIndex::build(decoder)? {
            Some(index) => OpenedAudio::Stream(Self::new(path, index)),
            None => OpenedAudio::Decoded(PreloadedAudioData::decode_raw_file_stereo(None, &path)?),
        })
    }

    fn new(path: PathBuf, index: AudioIndex) -> Self {
        Self {
            path,
            index: Arc::new(index),
            decoded: Arc::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn sample_rate(&self) -> u32 {
        self.index.sample_rate
    }

    /// Samples per channel.
    pub fn samples(&self) -> usize {
        self.index.samples
    }

    pub fn is_stereo(&self) -> bool {
        self.index.channels == 2
    }

    /// Whether a reader gets to any position by restarting a few packets before it. A
    /// reader of the other codecs (AAC, Opus, MP2) decodes forward only: to a position
    /// behind it, it decodes from the start of the file again.
    pub fn restarts_exactly(&self) -> bool {
        self.index.restarts_exactly
    }

    /// A decoder of this file with a window of samples around what was read last.
    pub fn reader(&self) -> Result<AudioStreamReader> {
        Ok(AudioStreamReader {
            decoder: self.open_decoder()?,
            stream: self.clone(),
            window: vec![Vec::new(); self.index.channels],
            window_start: 0,
            cursor: 0,
            preroll: 0,
            pending: None,
            ended: false,
            approximate: false,
            scratch: vec![Vec::new(); self.index.channels],
        })
    }

    /// The whole file in memory, for code that needs every sample at once. The first call
    /// decodes it and the stream keeps it from then on, so prefer a reader. `None` when the
    /// file no longer decodes.
    pub fn decoded(&self) -> Option<&PreloadedAudioData<'static>> {
        self.decoded
            .get_or_init(|| PreloadedAudioData::decode_raw_file_stereo(None, &self.path).ok())
            .as_ref()
    }

    /// The whole file when `decoded` was called before: reading it is cheaper than
    /// decoding the file again.
    pub fn in_memory(&self) -> Option<&PreloadedAudioData<'static>> {
        self.decoded.get()?.as_ref()
    }

    fn open_decoder(&self) -> Result<AudioDecoder> {
        AudioDecoder::new_with_channels(&self.path, None, ChannelMode::KeepStereo)
    }
}

fn is_short(decoder: &AudioDecoder, min_seconds: f64) -> bool {
    decoder
        .container_seconds()
        .is_some_and(|seconds| seconds < min_seconds)
}

/// What [`AudioStream::open_or_decode`] made of a file.
#[derive(Debug)]
pub enum OpenedAudio {
    Stream(AudioStream),
    Decoded(PreloadedAudioData<'static>),
}

/// Samples of an [`AudioStream`], from `start` on.
#[derive(Debug, Clone, Copy)]
pub struct AudioWindow<'a> {
    /// Position in the file of the first sample.
    pub start: usize,
    /// The only channel of a mono file or the left channel of a stereo file.
    pub left: &'a [f32],
    /// The right channel of a stereo file.
    pub right: Option<&'a [f32]>,
}

/// One decoder of an [`AudioStream`]. It keeps the samples around the last read, so reads
/// that move forward through the file, or a little back, decode every packet once. A read
/// somewhere else seeks.
pub struct AudioStreamReader {
    stream: AudioStream,
    decoder: AudioDecoder,
    /// Decoded samples, one buffer per channel, from `window_start` on.
    window: Vec<Vec<f32>>,
    window_start: usize,
    /// Position of the first sample of the next packet.
    cursor: usize,
    /// Packets to decode and drop before samples are kept again.
    preroll: usize,
    /// A packet the seek read to find its place, not decoded yet.
    pending: Option<PacketInfo>,
    ended: bool,
    approximate: bool,
    scratch: Vec<Vec<f32>>,
}

impl std::fmt::Debug for AudioStreamReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AudioStreamReader")
            .field("path", &self.stream.path)
            .field("window", &(self.window_start..self.window_end()))
            .finish_non_exhaustive()
    }
}

impl AudioStreamReader {
    pub fn stream(&self) -> &AudioStream {
        &self.stream
    }

    /// Restarts near a position for every codec. After a seek the samples of a codec that
    /// does not restart exactly are then close to the file's, not equal: for a preview,
    /// where a seek has to be fast.
    pub fn set_approximate(&mut self, approximate: bool) {
        self.approximate = approximate;
    }

    fn restarts(&self) -> bool {
        self.approximate || self.stream.index.restarts_exactly
    }

    fn window_end(&self) -> usize {
        self.window_start + self.window[0].len()
    }

    /// The samples of `range`, cut at the end of the file. They are the samples a decode of
    /// the whole file has at these positions. A part that fails to decode is silent.
    pub fn read(&mut self, range: Range<usize>) -> AudioWindow<'_> {
        let samples = self.stream.index.samples;
        let range = range.start.min(samples)..range.end.min(samples);

        // Decoding on is cheaper than a seek while the read is less than a second ahead,
        // and the only way forward for a decoder that cannot restart.
        let ahead = if self.restarts() {
            self.stream.index.sample_rate as usize
        } else {
            usize::MAX
        };
        if range.start < self.window_start || range.start > self.window_end().saturating_add(ahead)
        {
            self.seek(range.start);
        }

        // Keep as much behind the read as it is long: the next one often overlaps it.
        let keep_from = range
            .start
            .saturating_sub(range.len().max(self.stream.index.max_packet_samples));
        while self.window_end() < range.end && !self.ended {
            self.drop_before(keep_from, 1 << 16);
            self.decode_next();
        }
        self.drop_before(keep_from, 1 << 16);

        // A file that decodes shorter than its index (damaged after it was opened).
        if self.window_end() < range.end {
            let missing = range.end - self.window_end();
            for channel in &mut self.window {
                channel.resize(channel.len() + missing, 0.);
            }
        }

        let from = range.start.max(self.window_start) - self.window_start;
        let to = range.end.max(self.window_start) - self.window_start;
        AudioWindow {
            start: range.start,
            left: &self.window[0][from..to],
            right: self.window.get(1).map(|right| &right[from..to]),
        }
    }

    /// Forgets the samples before `position` once more than `slack` of them piled up.
    fn drop_before(&mut self, position: usize, slack: usize) {
        let excess = position
            .saturating_sub(self.window_start)
            .min(self.window[0].len());
        if excess > slack || excess == self.window[0].len() {
            for channel in &mut self.window {
                channel.drain(..excess);
            }
            self.window_start += excess;
        }
    }

    fn decode_next(&mut self) {
        let Some(info) = self.pending.take().or_else(|| self.decoder.read_packet()) else {
            if !self.ended {
                self.ended = true;
                if self.preroll == 0 {
                    // Nothing follows: an error here loses no more than the decoder held.
                    let _ = self.decoder.drain(&mut self.window);
                }
            }
            return;
        };

        if self.preroll > 0 {
            // The decoder is still filling its history: the samples are not the file's yet.
            self.preroll -= 1;
            self.scratch.iter_mut().for_each(Vec::clear);
            let _ = self.decoder.decode_read_packet(&mut self.scratch);
            self.cursor += info.samples.unwrap_or(0);
            if self.preroll == 0 {
                self.window.iter_mut().for_each(Vec::clear);
                self.window_start = self.cursor;
            }
            return;
        }

        let before = self.window[0].len();
        if self.decoder.decode_read_packet(&mut self.window).is_err() {
            // Keep the timeline: a damaged packet is as long as it states, and silent.
            let length = before + info.samples.unwrap_or(0);
            for channel in &mut self.window {
                channel.resize(length, 0.);
            }
        }
        self.cursor = self.window_end();
    }

    /// Places the decoder so that the samples from `target` on can be decoded.
    fn seek(&mut self, target: usize) {
        let index = Arc::clone(&self.stream.index);
        // Leave room for the pre-roll between the point and the target.
        let margin = (PREROLL_PACKETS + 1) * index.max_packet_samples;
        let usable = index
            .points
            .partition_point(|point| point.sample + margin <= target);

        // A demuxer can land after the point it was asked for (MP3 without a seek table
        // guesses the byte): step back, further each time.
        let mut step = 1;
        let mut candidate = usable.checked_sub(1).filter(|_| self.restarts());
        while let Some(at) = candidate {
            let point = index.points[at];
            if self.decoder.seek(point.ts) && self.find(point) {
                self.window.iter_mut().for_each(Vec::clear);
                self.window_start = point.sample;
                self.cursor = point.sample;
                self.ended = false;
                self.skip_until(target.saturating_sub(margin));
                self.preroll = PREROLL_PACKETS;
                return;
            }
            candidate = at.checked_sub(step);
            step *= 2;
        }

        self.pending = None;
        self.window.iter_mut().for_each(Vec::clear);
        self.preroll = 0;
        // From the first packet: the decoder trims the encoder delay itself.
        if let Ok(decoder) = self.stream.open_decoder() {
            self.decoder = decoder;
            self.window_start = 0;
            self.cursor = 0;
            self.ended = false;
        } else {
            // The file is gone: the old decoder is somewhere else in it, so the read is
            // silent.
            self.window_start = target;
            self.cursor = target;
            self.ended = true;
        }
    }

    /// Reads on until the packet of `point` is the pending one. False when the demuxer is
    /// already past it.
    fn find(&mut self, point: SeekPoint) -> bool {
        self.pending = None;
        while let Some(info) = self.decoder.read_packet() {
            if info.pos == point.pos {
                self.pending = Some(info);
                return true;
            }
            if info.pos > point.pos {
                return false;
            }
        }
        false
    }

    /// Reads packets without decoding them while they end at or before `position`.
    fn skip_until(&mut self, position: usize) {
        while let Some(info) = self.pending {
            let end = self.cursor + info.samples.unwrap_or(0);
            if end > position {
                break;
            }
            self.cursor = end;
            self.pending = self.decoder.read_packet();
        }
        self.window_start = self.cursor;
    }
}
