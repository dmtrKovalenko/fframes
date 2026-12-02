//! Checks a rendered file by decoding it.
use std::path::Path;

use super::concatenator::{AvPacketAutoFree, open_file_stream};
use super::encoder::{FFMPEG_AVERROR, av_error_to_string};
use crate::ffmpeg_sys_fframes::*;

struct Input(*mut AVFormatContext);

impl Drop for Input {
    fn drop(&mut self) {
        unsafe { avformat_close_input(&raw mut self.0) };
    }
}

struct DecodedFrame(*mut AVFrame);

impl Drop for DecodedFrame {
    fn drop(&mut self) {
        unsafe { av_frame_free(&raw mut self.0) };
    }
}

struct Decoder {
    context: *mut AVCodecContext,
    index: usize,
    codec: String,
    time_base: AVRational,
    video: bool,
    frames: usize,
    last_pts: Option<i64>,
    /// The time of the packet that was sent last.
    packet_pts: i64,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { avcodec_free_context(&raw mut self.context) };
    }
}

impl Decoder {
    /// `None` for a stream that is not video or audio or that libav has no decoder for.
    unsafe fn open(index: usize, stream: *mut AVStream) -> Result<Option<Self>, String> {
        unsafe {
            let parameters = (*stream).codecpar;
            let video = (*parameters).codec_type == AVMediaType::AVMEDIA_TYPE_VIDEO;
            let codec = avcodec_find_decoder((*parameters).codec_id);
            if codec.is_null()
                || !(video || (*parameters).codec_type == AVMediaType::AVMEDIA_TYPE_AUDIO)
            {
                return Ok(None);
            }
            let decoder = Self {
                context: avcodec_alloc_context3(codec),
                index,
                codec: std::ffi::CStr::from_ptr(avcodec_get_name((*parameters).codec_id))
                    .to_string_lossy()
                    .into_owned(),
                time_base: (*stream).time_base,
                video,
                frames: 0,
                last_pts: None,
                packet_pts: 0,
            };
            if decoder.context.is_null() {
                return Err(decoder.error(0, "the decoder can not be allocated"));
            }
            let mut status = avcodec_parameters_to_context(decoder.context, parameters);
            if status >= 0 {
                (*decoder.context).pkt_timebase = (*stream).time_base;
                // One thread per core where the decoder has threads.
                (*decoder.context).thread_count = 0;
                // A damaged packet is an error. The default is to hide it and go on.
                (*decoder.context).err_recognition |= AV_EF_EXPLODE | AV_EF_CRCCHECK;
                status = avcodec_open2(decoder.context, codec, std::ptr::null_mut());
            }
            if status < 0 {
                return Err(decoder.error(0, &av_error_to_string(status)));
            }
            Ok(Some(decoder))
        }
    }

    fn seconds(&self, pts: i64) -> f64 {
        pts as f64 * f64::from(self.time_base.num) / f64::from(self.time_base.den.max(1))
    }

    fn error(&self, pts: i64, reason: &str) -> String {
        format!(
            "stream {} ({}) does not decode at {:.3}s: {reason}",
            self.index,
            self.codec,
            self.seconds(pts)
        )
    }

    /// Sends a packet (null to flush) and takes every frame the decoder has ready.
    unsafe fn decode(
        &mut self,
        packet: *const AVPacket,
        frame: *mut AVFrame,
    ) -> Result<(), String> {
        unsafe {
            if let Some(packet) = packet.as_ref() {
                if packet.pts != AV_NOPTS_VALUE {
                    self.packet_pts = packet.pts;
                }
                if packet.flags & AV_PKT_FLAG_CORRUPT != 0 {
                    return Err(self.error(self.packet_pts, "the packet is damaged in the file"));
                }
            }
            // At the flush a decoder answers EOF when it was flushed before.
            let status = avcodec_send_packet(self.context, packet);
            if status < 0 && status != AVERROR_EOF {
                return Err(self.error(self.packet_pts, &av_error_to_string(status)));
            }
            loop {
                let status = avcodec_receive_frame(self.context, frame);
                if status == FFMPEG_AVERROR(EAGAIN) || status == AVERROR_EOF {
                    return Ok(());
                }
                if status < 0 {
                    return Err(self.error(self.packet_pts, &av_error_to_string(status)));
                }
                let pts = (*frame).best_effort_timestamp;
                let damaged =
                    (*frame).flags & AV_FRAME_FLAG_CORRUPT != 0 || (*frame).decode_error_flags != 0;
                av_frame_unref(frame);
                if damaged {
                    return Err(self.error(self.packet_pts, "the decoded frame is damaged"));
                }
                if self.video && pts != AV_NOPTS_VALUE {
                    if let Some(previous) = self.last_pts.filter(|previous| pts <= *previous) {
                        return Err(format!(
                            "stream {} ({}): frame {} is at {:.3}s, not after the frame before it \
                             at {:.3}s",
                            self.index,
                            self.codec,
                            self.frames,
                            self.seconds(pts),
                            self.seconds(previous)
                        ));
                    }
                    self.last_pts = Some(pts);
                }
                self.frames += 1;
            }
        }
    }
}

/// Decodes every video and audio stream of `path` to its end. Returns one line about what
/// was decoded, or the first problem: a packet a decoder rejects or a frame it marks as
/// damaged (with the stream, the codec and the time of the packet), a video frame whose
/// timestamp is not after the one before it, or another number of video frames than
/// `expected_frames`.
pub fn verify_file(path: impl AsRef<Path>, expected_frames: usize) -> Result<String, String> {
    unsafe {
        let mut input = Input(std::ptr::null_mut());
        let video = open_file_stream(path.as_ref(), &mut input.0, AVMediaType::AVMEDIA_TYPE_VIDEO)
            .map_err(|error| error.to_string())?;
        let streams =
            std::slice::from_raw_parts((*input.0).streams, (*input.0).nb_streams as usize);
        let mut decoders = Vec::new();
        for (index, stream) in streams.iter().enumerate() {
            decoders.push(Decoder::open(index, *stream)?);
        }

        let frame = DecodedFrame(av_frame_alloc());
        let mut packet = AvPacketAutoFree::new();
        loop {
            let status = av_read_frame(input.0, packet.get());
            if status == AVERROR_EOF {
                break;
            }
            if status < 0 {
                return Err(format!(
                    "reading the file failed: {}",
                    av_error_to_string(status)
                ));
            }
            let result = match decoders.get_mut((*packet.get()).stream_index as usize) {
                Some(Some(decoder)) => decoder.decode(packet.get(), frame.0),
                _ => Ok(()),
            };
            av_packet_unref(packet.get());
            result?;
        }
        for decoder in decoders.iter_mut().flatten() {
            decoder.decode(std::ptr::null(), frame.0)?;
        }

        let frames = decoders[(*video).index as usize]
            .as_ref()
            .map_or(0, |decoder| decoder.frames);
        if frames != expected_frames {
            return Err(format!(
                "the file has {frames} video frames, the timeline has {expected_frames}"
            ));
        }
        Ok(format!(
            "{frames} video frames, {} of {} streams decoded to the end",
            decoders.iter().flatten().count(),
            decoders.len()
        ))
    }
}
