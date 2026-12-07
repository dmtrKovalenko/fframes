use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::FFramesLogger;
use super::concatenator::AvPacketAutoFree;
use super::encoder::{Encoder, EncoderOutput};
use super::frame_export::{EncoderInput, RgbaFrameConverter, VideoEncoderInfo, VideoFrame};
use super::renderer_error::{RenderEncodingError, RenderEncodingResult};
use super::scheduler::FrameClaim;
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
    #[cfg(test)]
    device: Option<Arc<tests::TestDevice>>,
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
            #[cfg(test)]
            device: None,
        };
        writer.is_hardware_encoder = writer
            .encoder_info()
            .is_ok_and(|encoder| encoder.is_hardware());
        writer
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
        #[cfg(test)]
        if let Some(device) = &self.device {
            device.open()?;
        }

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
            let segment = guard.take().unwrap();
            unsafe {
                segment
                    .encoder
                    .flush_stream(&segment.encoder.video_stream)?;
            }
            // dropping the encoder writes the trailer
            drop(segment);
            #[cfg(test)]
            if let Some(device) = &self.device {
                device.close();
            }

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
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::time::Instant;

    use super::*;
    use crate::media::ffmpeg_sys_fframes::*;
    use crate::renderer::FrameScheduler;
    use crate::renderer::concatenator::open_file_stream;
    use crate::renderer::fframes_logger::make_logger;
    use crate::{EncoderOptions, FFramesLoggerVariant};

    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;
    /// Width, height and frames per second.
    const SIZE: (i32, i32, i32) = (WIDTH as i32, HEIGHT as i32, 24);
    const SEGMENTS: usize = 24;
    const SEGMENT_FRAMES: usize = 4;

    /// A device that has room for `capacity` encoders.
    #[derive(Default)]
    pub(super) struct TestDevice {
        capacity: AtomicUsize,
        sessions: Mutex<usize>,
        most_sessions: AtomicUsize,
        opened: AtomicUsize,
        refused: AtomicUsize,
        /// Encoders that open at the same time refuse one another, like encoders that need
        /// a second session for a moment on a device that has two left.
        opening_alone: AtomicBool,
        opening: AtomicUsize,
        started: AtomicUsize,
    }

    impl TestDevice {
        pub(super) fn open(&self) -> RenderEncodingResult<()> {
            let refused = || {
                self.refused.fetch_add(1, Ordering::SeqCst);
                Err(RenderEncodingError::FFmpegError(
                    -1,
                    "no session left".to_owned(),
                ))
            };

            let mut sessions = self.sessions.lock().unwrap();
            if *sessions >= self.capacity.load(Ordering::SeqCst) {
                return refused();
            }
            *sessions += 1;
            self.most_sessions.fetch_max(*sessions, Ordering::SeqCst);
            drop(sessions);

            if self.opening_alone.load(Ordering::SeqCst) {
                let started = self.started.fetch_add(1, Ordering::SeqCst);
                let others = self.opening.fetch_add(1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(3));
                self.opening.fetch_sub(1, Ordering::SeqCst);
                if others > 0 || self.started.load(Ordering::SeqCst) != started + 1 {
                    *self.sessions.lock().unwrap() -= 1;
                    return refused();
                }
            }
            self.opened.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }

        pub(super) fn close(&self) {
            *self.sessions.lock().unwrap() -= 1;
        }
    }

    /// Who submits the frames.
    #[derive(Clone, Copy)]
    enum Threads {
        /// The thread that claimed the frame, like the CPU backend.
        Claiming(usize),
        /// Other threads behind a queue, like the encoder threads of the Skia pipeline.
        Queue { generators: usize, encoders: usize },
    }

    struct Rendered {
        files: RenderEncodingResult<Vec<PathBuf>>,
        device: Arc<TestDevice>,
        limit: Option<usize>,
        seconds: f32,
    }

    fn directory() -> PathBuf {
        std::env::temp_dir().join(format!("fframes-segments-{}", uuid::Uuid::new_v4()))
    }

    fn options() -> RenderOptions<'static, 'static> {
        RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                codec_params: Some(&[("threads", "1")]),
                gop_size: SEGMENT_FRAMES as i32,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn packets(path: &Path) -> usize {
        unsafe {
            let mut input = std::ptr::null_mut();
            open_file_stream(path, &mut input, AVMediaType::AVMEDIA_TYPE_VIDEO).unwrap();
            let mut packet = AvPacketAutoFree::new();
            let mut count = 0;
            while av_read_frame(input, packet.get()) >= 0 {
                count += 1;
                av_packet_unref(packet.get());
            }
            avformat_close_input(&raw mut input);
            count
        }
    }

    /// Encodes `SEGMENTS` segments on a device with room for `capacity` encoders. The
    /// device has no room at all once `lost_after` encoders were opened.
    fn render(capacity: usize, threads: Threads, lost_after: Option<usize>) -> Rendered {
        render_with(true, false, capacity, threads, lost_after)
    }

    fn render_with(
        hardware: bool,
        opening_alone: bool,
        capacity: usize,
        threads: Threads,
        lost_after: Option<usize>,
    ) -> Rendered {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let directory = directory();
            std::fs::create_dir(&directory).unwrap();
            let logger = make_logger(FFramesLoggerVariant::Silent);
            let options = options();
            let device = Arc::new(TestDevice::default());
            device.capacity.store(capacity, Ordering::SeqCst);
            device.opening_alone.store(opening_alone, Ordering::SeqCst);
            let mut writer = SegmentWriter::new(&directory, "mp4", SIZE, &options, &logger);
            writer.device = Some(device.clone());
            writer.is_hardware_encoder = hardware;

            let workers = match threads {
                Threads::Claiming(workers) => workers,
                Threads::Queue { generators, .. } => generators,
            };
            let scheduler = FrameScheduler::new(SEGMENTS * SEGMENT_FRAMES, workers, SEGMENT_FRAMES);
            let failed = AtomicBool::new(false);
            let rgba = vec![128_u8; WIDTH * HEIGHT * 4];
            let started = Instant::now();

            let submit = |claim: FrameClaim| {
                if lost_after.is_some_and(|after| device.opened.load(Ordering::SeqCst) >= after) {
                    device.capacity.store(0, Ordering::SeqCst);
                }
                let result = writer.submit(claim, &rgba);
                if result.is_err() {
                    failed.store(true, Ordering::Relaxed);
                }
                result
            };
            let start = std::sync::Barrier::new(workers);
            let claims = |worker: usize| {
                let (scheduler, writer, failed) = (&scheduler, &writer, &failed);
                start.wait();
                std::iter::from_fn(move || {
                    let claim = scheduler.claim(worker)?;
                    match writer.ensure_encoder(claim, failed) {
                        Ok(()) => (!failed.load(Ordering::Relaxed)).then_some(Ok(claim)),
                        Err(err) => {
                            failed.store(true, Ordering::Relaxed);
                            Some(Err(err))
                        }
                    }
                })
            };

            let results: Vec<RenderEncodingResult<()>> = std::thread::scope(|scope| {
                let mut handles = Vec::new();
                match threads {
                    Threads::Claiming(workers) => {
                        for worker in 0..workers {
                            let (submit, claims) = (&submit, &claims);
                            handles.push(scope.spawn(move || {
                                claims(worker).try_for_each(|claim| submit(claim?))
                            }));
                        }
                    }
                    Threads::Queue {
                        generators,
                        encoders,
                    } => {
                        let (queue, claimed) = mpsc::sync_channel::<FrameClaim>(8);
                        let claimed = Arc::new(Mutex::new(claimed));
                        for worker in 0..generators {
                            let (queue, claims) = (queue.clone(), &claims);
                            handles.push(scope.spawn(move || {
                                for claim in claims(worker) {
                                    if queue.send(claim?).is_err() {
                                        break;
                                    }
                                }
                                Ok(())
                            }));
                        }
                        for _ in 0..encoders {
                            let (claimed, submit, failed) = (claimed.clone(), &submit, &failed);
                            handles.push(scope.spawn(move || {
                                loop {
                                    let claim = claimed.lock().unwrap().recv();
                                    let Ok(claim) = claim else { return Ok(()) };
                                    if failed.load(Ordering::Relaxed) {
                                        return Ok(());
                                    }
                                    submit(claim)?;
                                }
                            }));
                        }
                    }
                }
                handles
                    .into_iter()
                    .map(|handle| handle.join().unwrap())
                    .collect()
            });

            let seconds = started.elapsed().as_secs_f32();
            let limit = writer.encoders.lock().unwrap().limit;
            let files = results
                .into_iter()
                .collect::<RenderEncodingResult<Vec<()>>>()
                .and_then(|_| writer.finish());
            if let Ok(files) = &files {
                assert_eq!(files.len(), SEGMENTS);
                for file in files {
                    assert_eq!(packets(file), SEGMENT_FRAMES, "{}", file.display());
                }
            }
            std::fs::remove_dir_all(&directory).ok();

            sender
                .send(Rendered {
                    files,
                    device,
                    limit,
                    seconds,
                })
                .ok();
        });

        receiver
            .recv_timeout(Duration::from_secs(120))
            .expect("the render finishes or fails, it does not hang")
    }

    #[test]
    fn segments_above_the_device_limit_wait_for_an_encoder() {
        for threads in [
            Threads::Claiming(8),
            Threads::Queue {
                generators: 8,
                encoders: 3,
            },
        ] {
            for capacity in [1, 2, 3, 7] {
                let rendered = render(capacity, threads, None);
                rendered.files.unwrap();
                assert_eq!(rendered.device.opened.load(Ordering::SeqCst), SEGMENTS);
                assert!(rendered.device.most_sessions.load(Ordering::SeqCst) <= capacity);
                if capacity == 1 {
                    assert!(rendered.device.refused.load(Ordering::SeqCst) > 0);
                }
            }
        }
    }

    #[test]
    fn a_device_with_room_for_every_segment_refuses_nothing() {
        let rendered = render(SEGMENTS, Threads::Claiming(8), None);
        rendered.files.unwrap();
        assert_eq!(rendered.device.refused.load(Ordering::SeqCst), 0);
        assert_eq!(rendered.limit, None);
    }

    #[test]
    fn an_encoder_that_never_opens_fails_the_render() {
        for threads in [
            Threads::Claiming(8),
            Threads::Claiming(1),
            Threads::Queue {
                generators: 8,
                encoders: 3,
            },
        ] {
            let rendered = render(0, threads, None);
            assert!(rendered.files.is_err());
            // nothing ever opened, so there is nothing to wait for
            assert!(rendered.seconds < 1.0, "{}", rendered.seconds);
        }
    }

    #[test]
    fn the_first_encoders_share_the_last_sessions_of_a_device() {
        // The 8 encoders that open first refuse one another. That is not the device
        // refusing the options: the last of them opens once the others wait.
        for _ in 0..5 {
            let rendered = render_with(true, true, SEGMENTS, Threads::Claiming(8), None);
            rendered.files.unwrap();
            assert!(rendered.device.refused.load(Ordering::SeqCst) > 0);
        }
    }

    #[test]
    fn a_segment_file_that_can_not_be_created_fails_the_render() {
        let directory = directory();
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let options = options();
        // the directory does not exist
        let mut writer = SegmentWriter::new(&directory, "mp4", SIZE, &options, &logger);
        writer.is_hardware_encoder = true;
        let stopped = AtomicBool::new(false);
        let open = |segment: usize| {
            let claim = FrameClaim {
                segment,
                frame: segment,
                last_in_segment: false,
            };
            writer.ensure_encoder(claim, &stopped)
        };

        let started = Instant::now();
        std::thread::scope(|scope| {
            let first = scope.spawn(|| open(0));
            let second = open(4);
            for result in [first.join().unwrap(), second] {
                assert!(matches!(result, Err(RenderEncodingError::CantOpenFile(_))));
            }
        });
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn a_device_lost_during_the_render_fails_it() {
        let threads = Threads::Queue {
            generators: 8,
            encoders: 3,
        };
        let rendered = render(4, threads, Some(6));
        assert!(rendered.files.is_err());
        assert!(rendered.device.opened.load(Ordering::SeqCst) < SEGMENTS);
    }

    #[test]
    fn a_software_encoder_that_does_not_open_fails_the_render() {
        let rendered = render_with(false, false, 2, Threads::Claiming(8), None);
        assert!(rendered.files.is_err());
        assert_eq!(rendered.limit, None);
        assert!(rendered.seconds < 1.0, "{}", rendered.seconds);
    }

    #[test]
    fn a_refused_encoder_sets_the_limit_and_finished_segments_raise_it() {
        let mut encoders = Encoders::default();
        assert!(encoders.has_room());

        // 4 are open, the fifth was refused
        encoders
            .sessions
            .extend((0..4).map(|segment| (segment, Session::Open)));
        encoders.refused(4);
        assert_eq!(encoders.limit, Some(4));
        assert!(!encoders.has_room());

        encoders.sessions.remove(&0);
        encoders.finished();
        assert!(encoders.has_room());
        encoders.sessions.insert(4, Session::Open);
        assert!(!encoders.has_room());

        // one more may be tried once 4 segments finished
        for _ in 0..3 {
            encoders.finished();
        }
        assert_eq!(encoders.limit, Some(5));
        assert!(encoders.has_room());

        // refused again with 4 open and two more opening
        encoders.refused(5);
        encoders.refused(4);
        assert_eq!(encoders.limit, Some(4));
        assert_eq!(encoders.finished_within_limit, 0);
    }
}
