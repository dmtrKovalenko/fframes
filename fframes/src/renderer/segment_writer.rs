use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::Duration;

use super::FFramesLogger;
use super::concatenator::AvPacketAutoFree;
use super::encoder::{Encoder, EncoderOutput};
use super::frame_export::{EncoderInput, RgbaFrameConverter, VideoEncoderInfo, VideoFrame};
use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use super::scheduler::{FrameClaim, FrameScheduler};
use crate::RenderOptions;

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

/// Only pipelined backends can have outstanding encoding after the last draw.
struct SegmentProgress<'a> {
    logger: &'a dyn FFramesLogger,
    frames_left: AtomicUsize,
    total: usize,
    // Serializes the handoff and completion callbacks, independently of encoder locks.
    counts: Mutex<SegmentCounts>,
}

#[derive(Default)]
struct SegmentCounts {
    drawing_done: bool,
    completed: usize,
}

impl SegmentProgress<'_> {
    fn drawn(&self) {
        // Several renderers can draw out of order. The highest frame index may
        // arrive first. Only the final draw needs to synchronize with encoders.
        if self.frames_left.fetch_sub(1, Ordering::Relaxed) == 1 {
            let mut counts = self.counts.lock().unwrap();
            counts.drawing_done = true;
            self.logger.log_segment(counts.completed, self.total);
        }
    }

    fn completed(&self) {
        let mut counts = self.counts.lock().unwrap();
        counts.completed += 1;
        if counts.drawing_done {
            self.logger.log_segment(counts.completed, self.total);
        }
    }
}

impl Drop for SegmentProgress<'_> {
    fn drop(&mut self) {
        // A logger can panic while holding the lock after the handoff.
        let counts = self
            .counts
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if counts.drawing_done {
            self.logger.finish_segment_encoding();
        }
    }
}

/// The hardware encoders of a render that are open at once.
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
/// What a segment does with its session of the device.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Session {
    /// A thread opens the encoder of the segment.
    Opening,
    /// The segment has its encoder.
    Open,
}

#[derive(Default)]
struct Encoders {
    /// The segments that take a session of the device, by their first frame.
    sessions: HashMap<usize, Session>,
    /// An encoder of this render opened, so its options are valid.
    opened_once: bool,
    /// How many may be open at once, `None` until an encoder did not open.
    limit: Option<usize>,
    /// Segments finished since the limit last changed.
    finished_within_limit: usize,
}

impl Encoders {
    fn has_room(&self) -> bool {
        self.limit.is_none_or(|limit| self.sessions.len() < limit)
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
    open: Mutex<HashMap<usize, SegmentSlot>>,
    finished: Mutex<Vec<(usize, PathBuf)>>,
    encoders: Mutex<Encoders>,
    encoder_released: Condvar,
    progress: Option<SegmentProgress<'a>>,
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
            open: Mutex::new(HashMap::new()),
            finished: Mutex::new(Vec::new()),
            encoders: Mutex::new(Encoders::default()),
            encoder_released: Condvar::new(),
            progress: None,
        };
        writer.is_hardware_encoder = writer
            .encoder_info()
            .is_ok_and(|encoder| encoder.is_hardware());
        writer
    }

    /// Track the tail of a pipeline that draws and encodes on separate threads.
    #[must_use]
    pub fn with_segment_progress(mut self, scheduler: &FrameScheduler) -> Self {
        let (frames, total) = scheduler.totals();
        self.progress = Some(SegmentProgress {
            logger: self.logger.as_ref(),
            frames_left: AtomicUsize::new(frames),
            total,
            counts: Mutex::default(),
        });
        self
    }

    /// Report a drawn frame, before handing it to the encoder.
    pub fn log_frame(&self, index: usize, worker: usize) {
        self.logger.log_frame(index, worker);
        if let Some(progress) = &self.progress {
            progress.drawn();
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

    /// Opens the hardware encoder of the segment of `claim` before its first frame is
    /// produced. The threads that produce frames call it for every claim, before they
    /// render the frame.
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
        if !self.is_hardware_encoder {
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
                    None if encoders.has_room() => break,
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
            Encoder::new_with_input(
                EncoderOutput::IntermediateChunk,
                self.width,
                self.height,
                self.fps,
                &self.segment_path(id),
                self.render_options,
                &self.input,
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
            let mut segment = guard.take().unwrap();
            unsafe {
                segment
                    .encoder
                    .flush_stream(&segment.encoder.video_stream)?;
            }
            segment.encoder.write_trailer()?;
            drop(segment);
            drop(guard);

            self.open.lock().unwrap().remove(&claim.segment);
            self.finished
                .lock()
                .unwrap()
                .push((claim.segment, self.segment_path(claim.segment)));

            let mut encoders = self.encoders.lock().unwrap();
            if encoders.sessions.remove(&claim.segment).is_some() {
                encoders.finished();
                self.encoder_released.notify_all();
            }
            drop(encoders);

            // Never call a user logger while holding a segment or device lock.
            if let Some(progress) = &self.progress {
                progress.completed();
            }
        }

        Ok(())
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

        let mut finished = self.finished.into_inner().unwrap();
        finished.sort_by_key(|(segment, _)| *segment);
        Ok(finished.into_iter().map(|(_, path)| path).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct RecordingLogger {
        segments: Mutex<Vec<(usize, usize)>>,
        cleared: AtomicBool,
        panic_on_segment: bool,
    }

    impl FFramesLogger for RecordingLogger {
        fn success(&self, _: &Path, _: Option<&PathBuf>) {}

        fn log_segment(&self, completed: usize, total: usize) {
            assert!(!self.panic_on_segment, "simulated logger failure");
            self.segments.lock().unwrap().push((completed, total));
        }

        fn finish_segment_encoding(&self) {
            self.cleared.store(true, Ordering::Relaxed);
        }
    }

    #[test]
    fn progress_clears_the_indicator_if_the_logger_panics() {
        let log = RecordingLogger {
            panic_on_segment: true,
            ..Default::default()
        };
        let result = std::panic::catch_unwind(|| {
            let progress = SegmentProgress {
                logger: &log,
                frames_left: AtomicUsize::new(1),
                total: 1,
                counts: Mutex::default(),
            };
            progress.drawn();
        });
        assert!(result.is_err());
        assert!(log.cleared.load(Ordering::Relaxed));
    }

    #[test]
    fn progress_waits_for_every_draw_and_includes_earlier_completions() {
        let log = Arc::new(RecordingLogger::default());
        let logger: Arc<dyn FFramesLogger> = log.clone();
        let options = RenderOptions::default();
        let writer = SegmentWriter::new(Path::new("."), "mp4", (64, 64, 24), &options, &logger)
            .with_segment_progress(&FrameScheduler::new(7, 2, 2));

        for frame in [6, 0, 1, 2, 3, 5] {
            writer.log_frame(frame, 0);
        }
        writer.progress.as_ref().unwrap().completed();
        assert!(log.segments.lock().unwrap().is_empty());
        writer.log_frame(4, 1);
        // The last frame joins the preceding segment.
        assert_eq!(*log.segments.lock().unwrap(), [(1, 3)]);
        // Cancellation drops the writer without claiming the remaining segments.
        drop(writer);
        assert!(log.cleared.load(Ordering::Relaxed));
        assert_eq!(*log.segments.lock().unwrap(), [(1, 3)]);
    }

    #[cfg(feature = "h264")]
    fn encode(
        frames: usize,
        run: impl FnOnce(SegmentWriter, &FrameScheduler),
    ) -> Arc<RecordingLogger> {
        let directory =
            std::env::temp_dir().join(format!("fframes-segments-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let log = Arc::new(RecordingLogger::default());
        let logger: Arc<dyn FFramesLogger> = log.clone();
        let options = RenderOptions {
            video_encoder_options: crate::EncoderOptions {
                preferred_encoder: Some("libx264"),
                codec_params: Some(&[("preset", "slow"), ("threads", "1")]),
                ..Default::default()
            },
            ..Default::default()
        };
        let scheduler = FrameScheduler::new(frames, 1, 1);
        let writer = SegmentWriter::new(&directory, "mp4", (64, 64, 24), &options, &logger)
            .with_segment_progress(&scheduler);
        for index in 0..frames {
            writer.log_frame(index, 0);
        }
        run(writer, &scheduler);
        assert!(log.cleared.load(Ordering::Relaxed));
        std::fs::remove_dir_all(directory).unwrap();
        log
    }

    #[cfg(feature = "h264")]
    #[test]
    fn reports_completed_files_in_completion_order_without_audio() {
        let log = encode(3, |writer, scheduler| {
            let claims: Vec<_> = (0..3).map(|_| scheduler.claim(0).unwrap()).collect();
            for index in [2, 0, 1] {
                writer.submit(claims[index], &[128; 64 * 64 * 4]).unwrap();
            }
            let paths = writer.finish().unwrap();
            assert_eq!(paths.len(), 3);
            assert!(paths.is_sorted());
        });
        assert_eq!(
            *log.segments.lock().unwrap(),
            [(0, 3), (1, 3), (2, 3), (3, 3)]
        );
    }

    #[cfg(feature = "h264")]
    #[test]
    fn one_segment_finishes_once() {
        let log = encode(1, |writer, scheduler| {
            writer
                .submit(scheduler.claim(0).unwrap(), &[128; 64 * 64 * 4])
                .unwrap();
            assert_eq!(writer.finish().unwrap().len(), 1);
        });
        assert_eq!(*log.segments.lock().unwrap(), [(0, 1), (1, 1)]);
    }

    #[cfg(feature = "h264")]
    fn fail_output(encoder: &mut Encoder) {
        use crate::ffmpeg_sys_fframes::EIO;
        use crate::renderer::encoder::FFMPEG_AVERROR;
        // The test owns a file-backed encoder with a header and an open AVIO stream.
        unsafe {
            let io = (*encoder.oc).pb.as_mut().expect("open AVIO stream");
            io.error = FFMPEG_AVERROR(EIO);
        }
    }

    #[cfg(feature = "h264")]
    #[test]
    fn trailer_errors_are_propagated_and_never_retried_on_drop() {
        encode(1, |writer, _| {
            let mut encoder = writer.new_encoder(0).unwrap();
            unsafe { encoder.flush_stream(&encoder.video_stream).unwrap() };
            fail_output(&mut encoder);
            assert!(encoder.write_trailer().is_err());
            assert!(!encoder.header_written);
        });
    }

    #[cfg(feature = "h264")]
    #[test]
    fn a_failed_output_does_not_count_as_a_completed_file() {
        let log = encode(1, |writer, scheduler| {
            let result = writer.submit_with(scheduler.claim(0).unwrap(), |segment| {
                let frame = writer.convert(segment, &[128; 64 * 64 * 4])?;
                // Simulate a failed write on this test's open AVIO stream.
                fail_output(&mut segment.encoder);
                Ok(frame)
            });
            assert!(result.is_err());
            assert!(writer.finish().is_err());
        });
        assert_eq!(*log.segments.lock().unwrap(), [(0, 1)]);
    }
}
