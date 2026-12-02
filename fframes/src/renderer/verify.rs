//! Checks a rendered file by decoding it: every packet of every stream goes through its
//! decoder, and the result is compared with the timeline the file was rendered from.
//!
//! ```ignore
//! let report = fframes::verify_file("out.mp4", &VerifyExpectation { frames: 900, fps: 30, audio: true })?;
//! println!("{report}");
//! ```
use std::{
    fmt,
    path::{Path, PathBuf},
    time::Instant,
};

use serde::Serialize;

use super::concatenator::{AvPacketAutoFree, open_file_stream};
use super::encoder::{FFMPEG_AVERROR, av_error_to_string};
use crate::ffmpeg_sys_fframes::*;

/// What a file has to contain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct VerifyExpectation {
    /// The number of video frames: the length of the rendered range.
    pub frames: usize,
    /// The frame rate the video was rendered at (`RenderOptions::override_fps` included).
    pub fps: usize,
    /// The timeline has audio, so the audio stream has to cover the whole duration.
    /// Without audio in the timeline the audio stream of the file is empty; it is decoded
    /// but its length is not checked.
    pub audio: bool,
}

impl VerifyExpectation {
    /// The duration of the video in seconds.
    pub fn seconds(&self) -> f64 {
        self.frames as f64 / self.fps.max(1) as f64
    }

    /// The length of one video frame in seconds.
    pub fn frame_seconds(&self) -> f64 {
        1. / self.fps.max(1) as f64
    }
}

/// What was decoded from one stream of the file.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VerifiedStream {
    pub index: usize,
    /// `video`, `audio`, or what libav calls another kind of stream.
    pub kind: String,
    /// The libav name of the codec, e.g. `h264` or `opus`.
    pub codec: String,
    /// `false` when the stream was not decoded: the linked libav has no decoder for it,
    /// or it is neither video nor audio. See [`VerifyReport::warnings`].
    pub checked: bool,
    pub packets: u64,
    /// Decoded frames. For audio these are the frames of the codec.
    pub frames: u64,
    /// Decoded audio samples per channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub samples: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The time of the first decoded frame.
    pub start_seconds: f64,
    /// Where the last decoded frame ends: its time plus its length (one frame of the
    /// expected frame rate for video, its samples for audio).
    pub end_seconds: f64,
}

/// The outcome of [`verify_file`] for a file that is good.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VerifyReport {
    pub path: PathBuf,
    pub file_size: u64,
    pub expected: VerifyExpectation,
    pub expected_seconds: f64,
    pub streams: Vec<VerifiedStream>,
    /// Streams that could not be checked.
    pub warnings: Vec<String>,
    /// How long the check took.
    pub elapsed_seconds: f64,
}

/// Why a file is not what was rendered.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VerifyFailure {
    /// The file can not be opened or has no video stream.
    Open { reason: String },
    /// Reading the next packet from the file failed.
    Read { seconds: f64, reason: String },
    /// A decoder rejected a packet or marked a frame as damaged. `seconds` is the
    /// timestamp of the packet that was sent when the decoder reported it. A video decoder
    /// with frame threads reports up to one frame per thread late.
    Decode {
        stream: usize,
        codec: String,
        seconds: f64,
        reason: String,
    },
    /// A video frame is not later than the frame before it.
    NonIncreasingPts {
        stream: usize,
        codec: String,
        /// The number of the frame in decoding output order, from 0.
        frame: u64,
        seconds: f64,
        previous_seconds: f64,
    },
    FrameCount {
        stream: usize,
        codec: String,
        expected: u64,
        decoded: u64,
    },
    /// A stream starts or ends at another time than the timeline.
    Duration {
        stream: usize,
        /// `video` or `audio`.
        stream_kind: String,
        codec: String,
        /// `start` or `end`.
        edge: String,
        seconds: f64,
        expected_seconds: f64,
        /// How much earlier than expected is accepted.
        tolerance_before: f64,
        /// How much later than expected is accepted.
        tolerance_after: f64,
    },
    /// The timeline has audio and the file has no audio stream.
    MissingAudio,
}

impl fmt::Display for VerifyFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Open { reason } => write!(f, "the file can not be opened: {reason}"),
            Self::Read { seconds, reason } => {
                write!(f, "reading the file failed after {seconds:.3}s: {reason}")
            }
            Self::Decode {
                stream,
                codec,
                seconds,
                reason,
            } => write!(
                f,
                "stream {stream} ({codec}) does not decode at {seconds:.3}s: {reason}"
            ),
            Self::NonIncreasingPts {
                stream,
                codec,
                frame,
                seconds,
                previous_seconds,
            } => write!(
                f,
                "stream {stream} ({codec}): frame {frame} is at {seconds:.3}s, not after the \
                 frame before it at {previous_seconds:.3}s"
            ),
            Self::FrameCount {
                stream,
                codec,
                expected,
                decoded,
            } => write!(
                f,
                "stream {stream} ({codec}) has {decoded} frames, the timeline has {expected}"
            ),
            Self::Duration {
                stream,
                stream_kind,
                codec,
                edge,
                seconds,
                expected_seconds,
                tolerance_before,
                tolerance_after,
            } => write!(
                f,
                "stream {stream} ({codec}): the {stream_kind} {edge}s at {seconds:.3}s, the \
                 timeline at {expected_seconds:.3}s (accepted: {:.3}s..{:.3}s)",
                expected_seconds - tolerance_before,
                expected_seconds + tolerance_after
            ),
            Self::MissingAudio => {
                write!(f, "the timeline has audio and the file has no audio stream")
            }
        }
    }
}

/// A file that failed [`verify_file`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct VerifyError {
    pub path: PathBuf,
    pub failure: Box<VerifyFailure>,
    /// What was decoded, when the file decoded to its end and the result differs from
    /// the timeline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub report: Option<Box<VerifyReport>>,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path.display(), self.failure)
    }
}

impl std::error::Error for VerifyError {}

impl fmt::Display for VerifyReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{} {} bytes, expected {} frames at {} fps ({:.3}s)",
            self.path.display(),
            self.file_size,
            self.expected.frames,
            self.expected.fps,
            self.expected_seconds
        )?;
        for stream in &self.streams {
            write!(
                f,
                "  stream {} {} {}: ",
                stream.index, stream.kind, stream.codec
            )?;
            if !stream.checked {
                writeln!(f, "not checked")?;
                continue;
            }
            match (stream.samples, stream.sample_rate) {
                (Some(samples), Some(rate)) => write!(f, "{samples} samples at {rate} Hz, ")?,
                _ => write!(
                    f,
                    "{} frames {}x{}, ",
                    stream.frames,
                    stream.width.unwrap_or(0),
                    stream.height.unwrap_or(0)
                )?,
            }
            writeln!(
                f,
                "{:.3}s..{:.3}s",
                stream.start_seconds, stream.end_seconds
            )?;
        }
        for warning in &self.warnings {
            writeln!(f, "  warning: {warning}")?;
        }
        write!(
            f,
            "  decoded in {:.2}s ({:.0}x real time)",
            self.elapsed_seconds,
            self.expected_seconds / self.elapsed_seconds.max(1e-9)
        )
    }
}

/// What a container that does not signal the padding of its audio codec may add to the
/// end of the audio, in frames of the codec: the samples the encoder starts with (AAC:
/// 1024, up to 2112 with other encoders) and the last frame filled up with silence.
/// Opus in `WebM` and AAC in mp4 written by libav signal both and decode to the exact
/// length; this is for the other pairs (ADTS, MPEG-TS, mp3).
const AUDIO_PADDING_FRAMES: f64 = 4.;

struct Input(*mut AVFormatContext);

impl Drop for Input {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { avformat_close_input(&raw mut self.0) };
        }
    }
}

struct Decoder(*mut AVCodecContext);

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { avcodec_free_context(&raw mut self.0) };
    }
}

struct DecodedFrame(*mut AVFrame);

impl Drop for DecodedFrame {
    fn drop(&mut self) {
        unsafe { av_frame_free(&raw mut self.0) };
    }
}

struct StreamCheck {
    report: VerifiedStream,
    decoder: Option<Decoder>,
    time_base: AVRational,
    media_type: AVMediaType,
    /// The largest number of samples in a decoded audio frame.
    frame_samples: i32,
    first_pts: Option<i64>,
    last_pts: Option<i64>,
    /// Audio: the end of the frame that ends last, in the time base of the stream.
    end_pts: Option<i64>,
    /// The timestamp of the packet that was sent to the decoder last, in seconds.
    packet_seconds: f64,
}

fn name(pointer: *const std::ffi::c_char) -> String {
    if pointer.is_null() {
        "unknown".to_owned()
    } else {
        unsafe { std::ffi::CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    }
}

fn seconds(timestamp: i64, time_base: AVRational) -> f64 {
    timestamp as f64 * f64::from(time_base.num) / f64::from(time_base.den.max(1))
}

impl StreamCheck {
    unsafe fn new(index: usize, stream: *mut AVStream, warnings: &mut Vec<String>) -> Self {
        unsafe {
            let parameters = (*stream).codecpar;
            let media_type = (*parameters).codec_type;
            let codec = name(avcodec_get_name((*parameters).codec_id));
            let kind = name(av_get_media_type_string(media_type));
            let is_video = media_type == AVMediaType::AVMEDIA_TYPE_VIDEO;
            let is_audio = media_type == AVMediaType::AVMEDIA_TYPE_AUDIO;

            let decoder = if is_video || is_audio {
                match Self::open_decoder(stream) {
                    Ok(decoder) => Some(decoder),
                    Err(reason) => {
                        warnings.push(format!(
                            "stream {index} ({kind}, {codec}) was not checked: {reason}"
                        ));
                        None
                    }
                }
            } else {
                warnings.push(format!(
                    "stream {index} ({kind}, {codec}) was not checked: only video and audio \
                     streams are decoded"
                ));
                None
            };

            Self {
                report: VerifiedStream {
                    index,
                    kind,
                    codec,
                    checked: decoder.is_some(),
                    packets: 0,
                    frames: 0,
                    samples: is_audio.then_some(0),
                    sample_rate: is_audio.then_some((*parameters).sample_rate as u32),
                    width: is_video.then_some((*parameters).width as u32),
                    height: is_video.then_some((*parameters).height as u32),
                    start_seconds: 0.,
                    end_seconds: 0.,
                },
                decoder,
                time_base: (*stream).time_base,
                media_type,
                frame_samples: 0,
                first_pts: None,
                last_pts: None,
                end_pts: None,
                packet_seconds: 0.,
            }
        }
    }

    /// A software decoder for the stream. `Err` when libav has none or it does not open.
    unsafe fn open_decoder(stream: *mut AVStream) -> Result<Decoder, String> {
        unsafe {
            let parameters = (*stream).codecpar;
            let codec = avcodec_find_decoder((*parameters).codec_id);
            if codec.is_null() {
                return Err("the linked libav has no decoder for it".to_owned());
            }
            let context = avcodec_alloc_context3(codec);
            if context.is_null() {
                return Err("the decoder can not be allocated".to_owned());
            }
            let decoder = Decoder(context);

            let status = avcodec_parameters_to_context(context, parameters);
            if status < 0 {
                return Err(av_error_to_string(status));
            }
            // Needed to trim the samples a codec starts and ends with (Opus pre-skip, AAC
            // priming) the way a player does.
            (*context).pkt_timebase = (*stream).time_base;
            // One thread per core where the decoder has threads.
            (*context).thread_count = 0;
            // A damaged packet is an error. The default is to hide it and go on.
            (*context).err_recognition |= AV_EF_EXPLODE | AV_EF_CRCCHECK;

            let status = avcodec_open2(context, codec, std::ptr::null_mut());
            if status < 0 {
                return Err(format!(
                    "its decoder does not open: {}",
                    av_error_to_string(status)
                ));
            }
            Ok(decoder)
        }
    }

    fn decode_failure(&self, reason: String) -> VerifyFailure {
        VerifyFailure::Decode {
            stream: self.report.index,
            codec: self.report.codec.clone(),
            seconds: self.packet_seconds,
            reason,
        }
    }

    /// Sends a packet (null to flush) and takes every frame the decoder has ready.
    unsafe fn decode(
        &mut self,
        packet: *const AVPacket,
        frame: &DecodedFrame,
    ) -> Result<(), VerifyFailure> {
        unsafe {
            let Some(context) = self.decoder.as_ref().map(|decoder| decoder.0) else {
                return Ok(());
            };

            let status = avcodec_send_packet(context, packet);
            // Every frame is taken after every packet, so the decoder always has room.
            // At the flush it answers EOF when it was flushed before.
            if status < 0 && status != AVERROR_EOF {
                return Err(self.decode_failure(av_error_to_string(status)));
            }

            loop {
                let status = avcodec_receive_frame(context, frame.0);
                if status == FFMPEG_AVERROR(EAGAIN) || status == AVERROR_EOF {
                    return Ok(());
                }
                if status < 0 {
                    return Err(self.decode_failure(av_error_to_string(status)));
                }
                let result = self.on_frame(frame.0);
                av_frame_unref(frame.0);
                result?;
            }
        }
    }

    unsafe fn on_frame(&mut self, frame: *const AVFrame) -> Result<(), VerifyFailure> {
        unsafe {
            if (*frame).flags & AV_FRAME_FLAG_CORRUPT != 0 || (*frame).decode_error_flags != 0 {
                return Err(self.decode_failure("the decoded frame is damaged".to_owned()));
            }

            let pts = match (*frame).best_effort_timestamp {
                AV_NOPTS_VALUE => (*frame).pts,
                pts => pts,
            };
            if pts != AV_NOPTS_VALUE {
                if self.media_type == AVMediaType::AVMEDIA_TYPE_VIDEO
                    && let Some(previous) = self.last_pts
                    && pts <= previous
                {
                    return Err(VerifyFailure::NonIncreasingPts {
                        stream: self.report.index,
                        codec: self.report.codec.clone(),
                        frame: self.report.frames,
                        seconds: seconds(pts, self.time_base),
                        previous_seconds: seconds(previous, self.time_base),
                    });
                }
                self.first_pts.get_or_insert(pts);
                self.last_pts = Some(pts);
            }

            self.report.frames += 1;
            if self.media_type == AVMediaType::AVMEDIA_TYPE_AUDIO {
                let samples = (*frame).nb_samples.max(0);
                self.frame_samples = self.frame_samples.max(samples);
                if let Some(total) = self.report.samples.as_mut() {
                    *total += samples as u64;
                }
                if pts != AV_NOPTS_VALUE && (*frame).sample_rate > 0 {
                    let end = pts
                        + av_rescale_q(
                            i64::from(samples),
                            AVRational {
                                num: 1,
                                den: (*frame).sample_rate,
                            },
                            self.time_base,
                        );
                    self.end_pts = Some(self.end_pts.map_or(end, |last| last.max(end)));
                }
            }
            Ok(())
        }
    }

    /// Fills in the times of the report once the stream is decoded.
    fn finish(&mut self, expected: &VerifyExpectation) {
        self.report.start_seconds = self
            .first_pts
            .map_or(0., |pts| seconds(pts, self.time_base));
        self.report.end_seconds = if self.media_type == AVMediaType::AVMEDIA_TYPE_VIDEO {
            self.last_pts.map_or(0., |pts| {
                seconds(pts, self.time_base) + expected.frame_seconds()
            })
        } else {
            self.end_pts.map_or(0., |pts| seconds(pts, self.time_base))
        };
    }
}

/// Decodes every video and audio stream of `path` to its end and compares the result
/// with `expected`. Fails on:
///
/// - the first packet a decoder rejects or frame it marks as damaged;
/// - a video frame whose timestamp is not after the one before it;
/// - another number of decoded video frames than `expected.frames`;
/// - video that starts or ends more than one video frame away from the timeline
///   (0 and `frames / fps`), where a frame ends one frame after its timestamp;
/// - with `expected.audio`: no audio stream, or audio that starts or ends somewhere else.
///   Audio may start and end one video frame early or late. Its end may also be late by
///   four frames of the audio codec (about 93 ms of AAC at 44.1 kHz), because a container
///   that does not signal the padding of the codec plays the samples the encoder starts
///   with and the silence that fills its last frame. The files fframes writes signal it
///   and decode to the exact length.
///
/// A stream that libav has no decoder for is reported as not checked, with a warning; it
/// does not fail the file. Decoding uses the software decoders with one thread per core,
/// several times faster than real time.
pub fn verify_file(
    path: impl AsRef<Path>,
    expected: &VerifyExpectation,
) -> Result<VerifyReport, VerifyError> {
    let path = path.as_ref();
    let started = Instant::now();
    let fail = |failure: VerifyFailure, report: Option<VerifyReport>| VerifyError {
        path: path.to_owned(),
        failure: Box::new(failure),
        report: report.map(Box::new),
    };

    let file_size = std::fs::metadata(path)
        .map_err(|err| {
            fail(
                VerifyFailure::Open {
                    reason: err.to_string(),
                },
                None,
            )
        })?
        .len();

    let mut warnings = Vec::new();
    let checks = unsafe {
        let mut input = Input(std::ptr::null_mut());
        open_file_stream(path, &mut input.0, AVMediaType::AVMEDIA_TYPE_VIDEO).map_err(|err| {
            fail(
                VerifyFailure::Open {
                    reason: err.to_string(),
                },
                None,
            )
        })?;

        let streams =
            std::slice::from_raw_parts((*input.0).streams, (*input.0).nb_streams as usize);
        let mut checks: Vec<StreamCheck> = streams
            .iter()
            .enumerate()
            .map(|(index, stream)| StreamCheck::new(index, *stream, &mut warnings))
            .collect();

        let frame = DecodedFrame(av_frame_alloc());
        let mut packet = AvPacketAutoFree::new();
        let mut read_seconds = 0.;
        loop {
            let status = av_read_frame(input.0, packet.get());
            if status == AVERROR_EOF {
                break;
            }
            if status < 0 {
                return Err(fail(
                    VerifyFailure::Read {
                        seconds: read_seconds,
                        reason: av_error_to_string(status),
                    },
                    None,
                ));
            }

            let raw = packet.get_mut();
            let result = match checks.get_mut(raw.stream_index as usize) {
                Some(check) => {
                    let timestamp = if raw.pts == AV_NOPTS_VALUE {
                        raw.dts
                    } else {
                        raw.pts
                    };
                    if timestamp != AV_NOPTS_VALUE {
                        check.packet_seconds = seconds(timestamp, check.time_base);
                        read_seconds = check.packet_seconds;
                    }
                    check.report.packets += 1;
                    if raw.flags & AV_PKT_FLAG_CORRUPT != 0 {
                        Err(check.decode_failure("the packet is damaged in the file".to_owned()))
                    } else {
                        check.decode(raw, &frame)
                    }
                }
                None => Ok(()),
            };
            av_packet_unref(packet.get());
            result.map_err(|failure| fail(failure, None))?;
        }

        for check in &mut checks {
            check
                .decode(std::ptr::null(), &frame)
                .map_err(|failure| fail(failure, None))?;
            check.finish(expected);
        }
        // the decoders close before the file
        for check in &mut checks {
            check.decoder = None;
        }
        checks
    };

    let report = VerifyReport {
        path: path.to_owned(),
        file_size,
        expected: *expected,
        expected_seconds: expected.seconds(),
        streams: checks.iter().map(|check| check.report.clone()).collect(),
        warnings,
        elapsed_seconds: started.elapsed().as_secs_f64(),
    };

    match compare(&checks, expected) {
        Some(failure) => Err(fail(failure, Some(report))),
        None => Ok(report),
    }
}

/// The first difference between the decoded streams and the timeline.
fn compare(checks: &[StreamCheck], expected: &VerifyExpectation) -> Option<VerifyFailure> {
    let frame = expected.frame_seconds();
    // timestamps are rounded to the time base of the container (1 ms in Matroska)
    let rounding = 0.001;
    let duration = |check: &StreamCheck, edge: &str, seconds: f64, at: f64, after: f64| {
        (seconds < at - frame - rounding || seconds > at + after + rounding).then(|| {
            VerifyFailure::Duration {
                stream: check.report.index,
                stream_kind: check.report.kind.clone(),
                codec: check.report.codec.clone(),
                edge: edge.to_owned(),
                seconds,
                expected_seconds: at,
                tolerance_before: frame,
                tolerance_after: after,
            }
        })
    };

    // The first video stream is the rendered video.
    if let Some(video) = checks
        .iter()
        .find(|check| check.media_type == AVMediaType::AVMEDIA_TYPE_VIDEO && check.report.checked)
    {
        if video.report.frames != expected.frames as u64 {
            return Some(VerifyFailure::FrameCount {
                stream: video.report.index,
                codec: video.report.codec.clone(),
                expected: expected.frames as u64,
                decoded: video.report.frames,
            });
        }
        if let Some(failure) = duration(video, "start", video.report.start_seconds, 0., frame)
            .or_else(|| {
                duration(
                    video,
                    "end",
                    video.report.end_seconds,
                    expected.seconds(),
                    frame,
                )
            })
        {
            return Some(failure);
        }
    }

    if expected.audio {
        let mut audio = checks
            .iter()
            .filter(|check| check.media_type == AVMediaType::AVMEDIA_TYPE_AUDIO);
        let Some(audio) = audio.next() else {
            return Some(VerifyFailure::MissingAudio);
        };
        if audio.report.checked {
            let padding = AUDIO_PADDING_FRAMES * f64::from(audio.frame_samples)
                / f64::from(audio.report.sample_rate.unwrap_or(0).max(1));
            if let Some(failure) = duration(audio, "start", audio.report.start_seconds, 0., frame)
                .or_else(|| {
                    duration(
                        audio,
                        "end",
                        audio.report.end_seconds,
                        expected.seconds(),
                        frame + padding,
                    )
                })
            {
                return Some(failure);
            }
        }
    }

    None
}
