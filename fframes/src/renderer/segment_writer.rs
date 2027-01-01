use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::FFramesLogger;
use super::concatenator::AvPacketAutoFree;
use super::encoder::{Encoder, EncoderOutput};
use super::frame_export::{EncoderInput, RgbaFrameConverter, VideoEncoderInfo, VideoFrame};
use super::get_thread_count;
use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use super::scheduler::{FrameClaim, FrameScheduler};
use crate::RenderOptions;
use crate::ffmpeg_sys_fframes::AVPixelFormat;

/// How many columns of tiles libvpx splits a VP9 frame into: a power of two up to 64, and
/// every tile is at least 256 pixels wide.
fn vp9_tile_columns(width: i32) -> usize {
    let tiles = (width.max(1) as usize).next_multiple_of(64) / 256;
    1 << tiles.clamp(1, 64).ilog2()
}

fn segment_threads(threads: usize, segments: usize, tile_columns: usize) -> i32 {
    (threads / segments.max(1)).clamp(1, tile_columns) as i32
}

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

impl Segment {
    fn new(encoder: Encoder, first_frame: usize) -> Self {
        Self {
            encoder,
            packet: AvPacketAutoFree::new(),
            next_frame: first_frame,
            end: None,
            pending: BTreeMap::new(),
            converter: None,
        }
    }
}

type SegmentSlot = Arc<Mutex<Option<Segment>>>;

enum SegmentOutput {
    Complete(PathBuf),
    Incomplete { end: usize, packets: i64 },
}

/// Encoder slots held by segments. Software encoders can have a fixed limit.
///
/// A hardware encoder is a session on a device the whole system shares, and the device
/// refuses a session above its limit: `VideoToolbox` on Apple silicon has 32 for all
/// programs together, consumer NVIDIA cards have a handful, depending on the driver. No
/// API tells the limit or how many sessions other programs hold, so the writer finds it
/// out. A hardware encoder that does not open while the same encoder is open for other
/// segments hit the limit: the thread that asked for it in
/// [`SegmentWriter::ensure_encoder`] waits for one of them to finish, and no more encoders
/// are opened at once than were open at that moment. The limit goes up by one again after
/// as many segments finished as it allows at once, because other programs release their
/// sessions too.
/// Whether an admitted segment can start producing frames.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Session {
    /// A thread opens the encoder of the segment.
    Opening,
    /// The segment can produce frames. Software encoders open on first submission.
    Open,
}

#[derive(Default)]
struct Encoders {
    /// The segments holding an encoder slot, by their first frame.
    sessions: HashMap<usize, Session>,
    /// An encoder of this render opened, so its options are valid.
    opened_once: bool,
    /// How many may be open at once, `None` until an encoder did not open.
    limit: Option<usize>,
    /// Segments finished since the limit last changed.
    finished_within_limit: usize,
}

impl Encoders {
    fn has_room(&self, software_limit: Option<usize>) -> bool {
        self.limit
            .or(software_limit)
            .is_none_or(|limit| self.sessions.len() < limit)
    }

    /// The device refused an encoder while `others` were open or opening.
    fn refused(&mut self, others: usize) {
        self.limit = Some(self.limit.map_or(others, |limit| limit.min(others)));
        self.finished_within_limit = 0;
    }

    fn finished(&mut self) {
        if let Some(limit) = &mut self.limit {
            self.finished_within_limit += 1;
            if self.finished_within_limit >= *limit {
                *limit += 1;
                self.finished_within_limit = 0;
            }
        }
    }
}

/// The pauses before a hardware encoder that did not open is tried again. The device may
/// release a session some time after its encoder is closed (`VideoToolbox` took up to
/// 30 ms when measured), and until then refuses the next one at its limit.
const ENCODER_RETRY_PAUSES_MS: [u64; 8] = [10, 20, 40, 80, 160, 320, 640, 1280];
/// The tries of a segment that can wait for another segment to finish instead.
const ENCODER_RETRIES_BEFORE_WAITING: usize = 3;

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
    /// The encoder is a session on a shared device, see [`Encoders`].
    is_hardware_encoder: bool,
    /// The tile columns of VP9, which encode in parallel. 1 for other encoders.
    tile_columns: usize,
    /// Segments that encode at once and all segments, see [`Self::with_scheduler`].
    segments: Option<(usize, usize)>,
    software_limit: Option<usize>,
    open: Mutex<HashMap<usize, SegmentSlot>>,
    finished: Mutex<BTreeMap<usize, SegmentOutput>>,
    encoders: Mutex<Encoders>,
    encoder_released: Condvar,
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
        let mut writer = Self {
            directory,
            extension: extension.to_owned(),
            width,
            height,
            fps,
            render_options,
            logger,
            input: EncoderInput::for_options(&render_options.video_encoder_options),
            is_hardware_encoder: false,
            tile_columns: 1,
            segments: None,
            software_limit: None,
            open: Mutex::new(HashMap::new()),
            finished: Mutex::default(),
            encoders: Mutex::new(Encoders::default()),
            encoder_released: Condvar::new(),
        };
        if let Ok(encoder) = writer.encoder_info() {
            writer.is_hardware_encoder = encoder.is_hardware();
            if encoder.name() == "libvpx-vp9" {
                writer.tile_columns = vp9_tile_columns(width);
            }
        }
        writer
    }

    /// Lets the segments of `scheduler` share the threads of the machine.
    #[must_use]
    pub fn with_scheduler(mut self, scheduler: &FrameScheduler) -> Self {
        self.segments = Some((scheduler.initial_runs(), scheduler.segments()));
        // Skip the per-frame lock when every segment fits simultaneously.
        self.software_limit = self
            .software_limit
            .filter(|&limit| limit < scheduler.segments());
        self
    }

    /// The threads for the encoder of the next segment. Many segments keep every core busy
    /// with one thread each. A short video, or the last segments of a long one, leave cores
    /// idle that VP9 can use for its tiles. Threads do not change what it encodes.
    fn encoder_threads(&self) -> i32 {
        let Some((at_once, total)) = self.segments.filter(|_| self.tile_columns > 1) else {
            return 1;
        };
        let left = total.saturating_sub(self.finished.lock().unwrap().len());
        segment_threads(get_thread_count(), at_once.min(left), self.tile_columns)
    }

    /// Reserve one slot per software segment before generating its frames. All
    /// generators must call [`Self::ensure_encoder`] before each frame and their
    /// count must not exceed `limit`, so at least one admitted segment can drain.
    /// Hardware encoders use their own session limit.
    #[must_use]
    pub fn with_software_encoder_limit(mut self, limit: usize) -> Self {
        if !self.is_hardware_encoder {
            self.software_limit = Some(limit.max(1));
        }
        self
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

    /// The encoder is a session on a hardware device (`VideoEncoderInfo::is_hardware`).
    pub fn is_hardware_encoder(&self) -> bool {
        self.is_hardware_encoder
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

    /// Admit this segment before generating a frame. Hardware encoders open here.
    /// For software encoding a reservation covers queued frames through the end
    /// of the segment's flush, even if its generator starts another segment.
    ///
    /// While the device has no session left (see [`Encoders`]) it blocks until another
    /// segment finished or `stopped` is set, so a segment without an encoder has no frames
    /// that wait in memory. It returns the error of an encoder that was refused with
    /// nothing to wait for. Software encoders open with their first frame, and so do the
    /// encoders of a backend that does not call this.
    pub fn ensure_encoder(
        &self,
        claim: FrameClaim,
        stopped: &AtomicBool,
    ) -> RenderEncodingResult<()> {
        if !self.is_hardware_encoder && self.software_limit.is_none() {
            return Ok(());
        }

        let id = claim.segment;
        let mut encoders = self.encoders.lock().unwrap();
        'room: loop {
            loop {
                if stopped.load(Ordering::Relaxed) {
                    return Ok(());
                }
                match encoders.sessions.get(&id) {
                    Some(Session::Open) => return Ok(()),
                    None if encoders.has_room(self.software_limit) => break,
                    // no room, or another thread opens the encoder of this segment
                    _ => {}
                }
                // `stopped` is set without a notification
                encoders = self
                    .encoder_released
                    .wait_timeout(encoders, Duration::from_millis(20))
                    .unwrap()
                    .0;
            }
            if !self.is_hardware_encoder {
                encoders.sessions.insert(id, Session::Open);
                return Ok(());
            }
            encoders.sessions.insert(id, Session::Opening);

            let mut retries = 0;
            loop {
                let alone = encoders.sessions.len() == 1;
                drop(encoders);
                let opened = self.new_encoder(id);
                let err = match opened {
                    Ok(encoder) => {
                        self.slot(id)
                            .lock()
                            .unwrap()
                            .get_or_insert_with(|| Segment::new(encoder, id));

                        let mut encoders = self.encoders.lock().unwrap();
                        encoders.sessions.insert(id, Session::Open);
                        encoders.opened_once = true;
                        self.encoder_released.notify_all();
                        return Ok(());
                    }
                    Err(err) => err,
                };

                encoders = self.encoders.lock().unwrap();
                let others = encoders.sessions.len() - 1;
                // only the encoder itself can be refused a session
                let refused = matches!(err, RenderEncodingError::FFmpegError(..));
                if refused && others > 0 && retries >= ENCODER_RETRIES_BEFORE_WAITING {
                    encoders.sessions.remove(&id);
                    encoders.refused(others);
                    continue 'room;
                }
                // With no other encoder of this render there is nothing to wait for but the
                // device. Before any encoder opened, the options may be what it refuses: an
                // encoder that did not open while no other one was opening tells. One that
                // started together with others may have lost the last sessions to them.
                let pause = if !refused {
                    None
                } else if others > 0 || encoders.opened_once {
                    ENCODER_RETRY_PAUSES_MS.get(retries).copied()
                } else {
                    (!alone).then_some(0)
                };
                let Some(pause) = pause else {
                    encoders.sessions.remove(&id);
                    self.encoder_released.notify_all();
                    return Err(err);
                };
                drop(encoders);

                std::thread::sleep(Duration::from_millis(pause));
                retries += 1;
                encoders = self.encoders.lock().unwrap();
            }
        }
    }

    fn slot(&self, id: usize) -> SegmentSlot {
        self.open.lock().unwrap().entry(id).or_default().clone()
    }

    fn new_encoder(&self, id: usize) -> RenderEncodingResult<Encoder> {
        unsafe {
            Encoder::open(
                EncoderOutput::IntermediateChunk,
                (
                    self.width,
                    self.height,
                    super::stream::EncoderRate::Integer(self.fps),
                ),
                &self.segment_path(id),
                self.render_options,
                &self.input,
                self.encoder_threads(),
                self.logger,
            )
        }
    }

    fn submit_with(
        &self,
        claim: FrameClaim,
        frame: impl FnOnce(&mut Segment) -> RenderEncodingResult<VideoFrame>,
    ) -> RenderEncodingResult<()> {
        let slot = self.slot(claim.segment);

        let mut guard = slot.lock().unwrap();
        if guard.is_none() {
            // a hardware encoder is open by now, see `ensure_encoder`
            let encoder = self.new_encoder(claim.segment)?;
            *guard = Some(Segment::new(encoder, claim.segment));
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

            let mut encoders = self.encoders.lock().unwrap();
            if encoders.sessions.remove(&claim.segment).is_some() {
                encoders.finished();
                self.encoder_released.notify_all();
            }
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
        // A software segment can hold a reservation before its first frame arrives.
        if !self.open.into_inner().unwrap().is_empty()
            || !self.encoders.into_inner().unwrap().sessions.is_empty()
        {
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
    fn vp9_segments_share_the_threads_of_the_machine() {
        assert_eq!(
            [426, 640, 1280, 1920, 3840].map(vp9_tile_columns),
            [1, 2, 4, 4, 8]
        );
        assert_eq!(segment_threads(16, 16, 4), 1);
        assert_eq!(segment_threads(16, 5, 4), 3);
        assert_eq!(segment_threads(16, 1, 4), 4);
    }

    #[test]
    fn software_reservations_only_apply_when_the_segments_exceed_the_limit() {
        let options = RenderOptions {
            video_encoder_options: crate::EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                ..Default::default()
            },
            ..Default::default()
        };
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let writer = |frames| {
            SegmentWriter::new(Path::new("."), "mp4", (32, 32, 24), &options, &logger)
                .with_software_encoder_limit(2)
                .with_scheduler(&FrameScheduler::new(frames, 2, 24))
        };
        assert_eq!(writer(48).software_limit, None);
        let over = writer(72);
        assert_eq!(over.software_limit, Some(2));
        let first = FrameClaim {
            segment: 0,
            frame: 0,
            last_in_segment: false,
        };
        over.ensure_encoder(first, &AtomicBool::new(false)).unwrap();
        assert!(
            over.finish().is_err(),
            "a reserved segment was never submitted"
        );
    }

    #[test]
    fn software_slot_is_held_until_the_last_missing_frame_arrives() {
        let dir = std::env::temp_dir().join(format!("fframes-slots-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let options = RenderOptions {
            video_encoder_options: crate::EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                ..Default::default()
            },
            ..Default::default()
        };
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let writer = SegmentWriter::new(&dir, "mp4", (32, 32, 24), &options, &logger)
            .with_software_encoder_limit(1);
        let stopped = AtomicBool::new(false);
        let pixels = vec![255; 32 * 32 * 4];
        let claim = |segment, frame, last_in_segment| FrameClaim {
            segment,
            frame,
            last_in_segment,
        };
        let first = claim(0, 0, false);
        let last = claim(0, 1, true);
        let next = claim(2, 2, true);
        writer.ensure_encoder(first, &stopped).unwrap();
        writer.ensure_encoder(last, &stopped).unwrap();
        writer.submit(last, &pixels).unwrap();

        // The last frame arrived first. The next segment must wait until the
        // missing frame arrives and the encoder has flushed.
        let started = std::sync::Barrier::new(2);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                started.wait();
                writer.ensure_encoder(next, &stopped).unwrap();
                tx.send(()).unwrap();
            });
            started.wait();
            let held = rx.recv_timeout(Duration::from_millis(50)).is_err();
            let submitted = writer.submit(first, &pixels);
            let admitted = rx.recv_timeout(Duration::from_secs(5));
            // Let a stranded worker exit even when an assertion fails.
            stopped.store(true, Ordering::Relaxed);
            assert!(held);
            submitted.unwrap();
            admitted.unwrap();
        });
        writer.submit(next, &pixels).unwrap();
        assert!(writer.encoders.lock().unwrap().sessions.is_empty());
        assert_eq!(writer.finish().unwrap().len(), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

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
