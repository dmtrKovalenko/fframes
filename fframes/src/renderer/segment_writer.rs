use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::FFramesLogger;
use super::concatenator::AvPacketAutoFree;
use super::encoder::{Encoder, EncoderOutput};
use super::frame_export::{EncoderInput, RgbaFrameConverter, VideoEncoderInfo, VideoFrame};
use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use super::scheduler::FrameClaim;
use crate::RenderOptions;
use crate::ffmpeg_sys_fframes::AVPixelFormat;

struct Segment {
    encoder: Encoder,
    packet: AvPacketAutoFree,
    next_frame: usize,
    end: Option<usize>,
    /// Frames that arrived before the frames preceding them.
    pending: BTreeMap<usize, VideoFrame>,
    /// Only for frames submitted as RGBA pixels.
    converter: Option<RgbaFrameConverter>,
}

type SegmentSlot = Arc<Mutex<Option<Segment>>>;

enum SegmentOutput {
    Complete(PathBuf),
    Incomplete { end: usize, packets: i64 },
}

/// Encodes the frames handed out by a [`super::FrameScheduler`] into one intermediate
/// file per segment. Frames of a segment may arrive out of order from several threads;
/// they are encoded in order and the file is finalized as soon as its last frame is in.
#[doc(hidden)]
pub struct SegmentWriter<'a, 'o, 'm> {
    directory: &'a Path,
    extension: String,
    width: i32,
    height: i32,
    fps: i32,
    render_options: &'a RenderOptions<'o, 'm>,
    logger: &'a Arc<dyn FFramesLogger>,
    input: EncoderInput,
    open: Mutex<HashMap<usize, SegmentSlot>>,
    finished: Mutex<BTreeMap<usize, SegmentOutput>>,
}

impl<'a, 'o, 'm> SegmentWriter<'a, 'o, 'm> {
    /// A writer whose encoders take the pixel format requested in `render_options`.
    pub fn new(
        directory: &'a Path,
        extension: &str,
        (width, height, fps): (i32, i32, i32),
        render_options: &'a RenderOptions<'o, 'm>,
        logger: &'a Arc<dyn FFramesLogger>,
    ) -> Self {
        Self {
            directory,
            extension: extension.to_owned(),
            width,
            height,
            fps,
            render_options,
            logger,
            input: EncoderInput::for_options(&render_options.video_encoder_options),
            open: Mutex::new(HashMap::new()),
            finished: Mutex::default(),
        }
    }

    /// Opens the encoders for the frames a backend negotiated, see [`Self::encoder_info`].
    pub fn with_encoder_input(mut self, input: EncoderInput) -> Self {
        self.input = input;
        self
    }

    /// The video encoder the segments will be encoded with, to negotiate its input
    /// (`FFramesRenderBackend::negotiate_encoder_input`).
    pub fn encoder_info(&self) -> RenderEncodingResult<VideoEncoderInfo<'a>> {
        VideoEncoderInfo::for_output(
            &self.segment_path(0),
            (self.width, self.height, self.fps),
            &self.render_options.video_encoder_options,
        )
    }

    /// What every frame given to [`Self::submit_frame`] has to be.
    pub fn encoder_input(&self) -> &EncoderInput {
        &self.input
    }

    fn segment_path(&self, segment: usize) -> PathBuf {
        self.directory
            .join(format!("{segment:010}.{}", self.extension))
    }

    /// Encodes a claimed frame.
    pub fn submit_frame(&self, claim: FrameClaim, frame: VideoFrame) -> RenderEncodingResult<()> {
        self.submit_with(claim, |_| Ok(frame))
    }

    /// Encodes the premultiplied RGBA pixels of a claimed frame, converting them on the CPU.
    pub fn submit(&self, claim: FrameClaim, rgba: &[u8]) -> RenderEncodingResult<()> {
        self.submit_with(claim, |segment| self.convert(segment, rgba))
    }

    /// Like [`Self::submit`] for callers that recycle their buffers. Returns the buffers
    /// that are not needed anymore.
    pub fn submit_owned(
        &self,
        claim: FrameClaim,
        rgba: Vec<u8>,
    ) -> RenderEncodingResult<Vec<Vec<u8>>> {
        self.submit(claim, &rgba)?;
        Ok(vec![rgba])
    }

    fn convert(&self, segment: &mut Segment, rgba: &[u8]) -> RenderEncodingResult<VideoFrame> {
        if segment.converter.is_none() {
            segment.converter = Some(RgbaFrameConverter::for_input(
                &self.input,
                self.width,
                self.height,
            )?);
        }

        segment
            .converter
            .as_mut()
            .expect("the converter was just created")
            .convert(rgba)
    }

    fn submit_with(
        &self,
        claim: FrameClaim,
        frame: impl FnOnce(&mut Segment) -> RenderEncodingResult<VideoFrame>,
    ) -> RenderEncodingResult<()> {
        let slot = self
            .open
            .lock()
            .unwrap()
            .entry(claim.segment)
            .or_default()
            .clone();

        let mut guard = slot.lock().unwrap();
        if guard.is_none() {
            let encoder = unsafe {
                Encoder::new_with_input(
                    EncoderOutput::IntermediateChunk,
                    self.width,
                    self.height,
                    self.fps,
                    &self.segment_path(claim.segment),
                    self.render_options,
                    &self.input,
                    self.logger,
                )?
            };
            *guard = Some(Segment {
                encoder,
                packet: AvPacketAutoFree::new(),
                next_frame: claim.segment,
                end: None,
                pending: BTreeMap::new(),
                converter: None,
            });
        }

        let segment = guard.as_mut().unwrap();
        if claim.last_in_segment {
            segment.end = Some(claim.frame + 1);
        }

        let frame = frame(segment)?;
        if claim.frame == segment.next_frame {
            Self::encode(segment, claim.frame, &frame)?;
            // the encoder holds its own reference for as long as it needs the pixels
            drop(frame);
            while let Some(frame) = segment.pending.remove(&segment.next_frame) {
                Self::encode(segment, segment.next_frame, &frame)?;
            }
        } else {
            segment.pending.insert(claim.frame, frame);
        }

        if segment.end == Some(segment.next_frame) {
            let segment = guard.take().unwrap();
            let end = segment.next_frame;
            let stream = &segment.encoder.video_stream;
            // VideoToolbox can report success and return no packet for a frame.
            // A segment only muxes video, so nb_frames counts the packets written
            // after flushing the encoder. Read it before the encoder frees the stream.
            let packets = unsafe {
                segment.encoder.flush_stream(stream)?;
                (*stream.st).nb_frames
            };
            // dropping the encoder writes the trailer
            drop(segment);

            self.open.lock().unwrap().remove(&claim.segment);
            self.record_output(claim.segment..end, packets);
        }

        Ok(())
    }

    fn record_output(&self, frames: Range<usize>, packets: i64) {
        let output = if self.input.pixel_format == AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX
            && packets != frames.len() as i64
        {
            SegmentOutput::Incomplete {
                end: frames.end,
                packets,
            }
        } else {
            SegmentOutput::Complete(self.segment_path(frames.start))
        };
        self.finished.lock().unwrap().insert(frames.start, output);
    }

    /// Once all workers have stopped, these segments can be rendered again.
    /// Repeating the original claims replaces the entire segment and its status.
    pub fn incomplete_segments(&self) -> Vec<Range<usize>> {
        self.finished
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(&start, output)| match output {
                SegmentOutput::Incomplete { end, .. } => Some(start..*end),
                SegmentOutput::Complete(_) => None,
            })
            .collect()
    }

    fn encode(segment: &mut Segment, index: usize, frame: &VideoFrame) -> RenderEncodingResult<()> {
        unsafe {
            // frame indexes are used as pts, av_packet_rescale_ts converts them into the
            // stream time base
            segment
                .encoder
                .send_video_frame(frame, index as i64, segment.packet.get())?;
        }
        segment.next_frame = index + 1;
        Ok(())
    }

    /// The finished segment files in timeline order.
    pub fn finish(self) -> RenderEncodingResult<Vec<PathBuf>> {
        if !self.open.lock().unwrap().is_empty() {
            return Err(RenderEncodingError::Internal(
                "some video segments did not receive all of their frames".to_owned(),
            ));
        }

        self.finished
            .into_inner()
            .unwrap()
            .into_iter()
            .map(|(start, output)| match output {
                SegmentOutput::Complete(path) => Ok(path),
                SegmentOutput::Incomplete { end, packets } => {
                    Err(RenderEncodingError::CantEncodeFrame {
                        error: format!(
                            "VideoToolbox wrote {packets} packets for frames {start}..{end}"
                        ),
                        pts: Some(start as i64),
                    })
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FFramesLoggerVariant;
    use crate::renderer::fframes_logger::make_logger;

    #[test]
    fn short_hardware_segments_must_be_replaced_before_joining() {
        let options = RenderOptions::default();
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let make_writer = || {
            let mut writer = SegmentWriter::new(
                Path::new("segments"),
                "mp4",
                (1920, 1080, 60),
                &options,
                &logger,
            );
            writer.input.pixel_format = AVPixelFormat::AV_PIX_FMT_VIDEOTOOLBOX;
            writer.record_output(48..72, 24);
            writer.record_output(0..24, 24);
            writer.record_output(24..48, 23);
            writer
        };
        let writer = make_writer();
        assert!(matches!(
            writer.finish(),
            Err(RenderEncodingError::CantEncodeFrame { pts: Some(24), .. })
        ));

        let writer = make_writer();
        let retry = writer.incomplete_segments();
        assert_eq!(retry.len(), 1);
        assert_eq!(retry[0], 24..48);
        writer.record_output(retry[0].clone(), 24);
        let expected = [0, 24, 48].map(|start| writer.segment_path(start));
        assert_eq!(writer.finish().unwrap(), expected);
    }
}
