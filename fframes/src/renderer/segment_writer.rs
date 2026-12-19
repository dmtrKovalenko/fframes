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

/// Only a directory created for this render is removed, including on early returns.
#[doc(hidden)]
pub struct SegmentDirectory {
    path: PathBuf,
    temporary: bool,
}

impl SegmentDirectory {
    pub fn new(requested: Option<&PathBuf>) -> std::io::Result<Self> {
        let path = requested.cloned().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("fframes-{}", uuid::Uuid::new_v4()))
        });
        // Never take ownership of an existing directory, even on a name collision.
        if requested.is_none() || !path.is_dir() {
            std::fs::create_dir(&path)?;
        }
        Ok(Self {
            path,
            temporary: requested.is_none(),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for SegmentDirectory {
    fn drop(&mut self) {
        if self.temporary {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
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

    /// Probe a hardware input with segment zero, before any workers start. A
    /// successful probe counts towards the device limit and is reused by the
    /// first worker. Pass the same input to [`Self::with_encoder_input`] for
    /// later segments. On failure the caller can negotiate another input.
    pub fn try_open_first(&mut self, input: &EncoderInput) -> RenderEncodingResult<()> {
        self.ensure_session(0, input, &AtomicBool::new(false))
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

        self.ensure_session(claim.segment, &self.input, stopped)
    }

    fn ensure_session(
        &self,
        id: usize,
        input: &EncoderInput,
        stopped: &AtomicBool,
    ) -> RenderEncodingResult<()> {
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
                let opened = self.new_encoder(id, input);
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

    fn new_encoder(&self, id: usize, input: &EncoderInput) -> RenderEncodingResult<Encoder> {
        unsafe {
            Encoder::new_with_input(
                EncoderOutput::IntermediateChunk,
                self.width,
                self.height,
                self.fps,
                &self.segment_path(id),
                self.render_options,
                input,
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
            let encoder = self.new_encoder(claim.segment, &self.input)?;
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
    use super::*;
    use crate::{EncoderOptions, FFramesLoggerVariant, fframes_logger::make_logger};

    #[test]
    fn only_automatic_directories_are_removed() {
        let scratch = SegmentDirectory::new(None).unwrap();
        let dir = scratch.path().to_owned();
        let supplied = dir.join("keep");
        let explicit = SegmentDirectory::new(Some(&supplied)).unwrap();
        let file = explicit.path().join("segment.mp4");
        std::fs::write(&file, b"data").unwrap();
        drop(explicit);
        assert!(file.exists());
        drop(scratch);
        assert!(!dir.exists());
    }

    #[test]
    fn probe_tracks_only_successful_sessions_and_first_worker_reuses_it() {
        let scratch = SegmentDirectory::new(None).unwrap();
        let chunks = scratch.path().join("chunks");
        let options = RenderOptions {
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("mpeg4"),
                ..Default::default()
            },
            ..Default::default()
        };
        let logger = make_logger(FFramesLoggerVariant::Silent);
        let mut writer = SegmentWriter::new(&chunks, "mp4", (64, 64, 30), &options, &logger);
        // Exercise the device session bookkeeping on machines without a GPU.
        writer.is_hardware_encoder = true;
        let invalid = EncoderInput::software(crate::AVPixelFormat::AV_PIX_FMT_NONE);
        assert!(writer.try_open_first(&invalid).is_err());
        let input = EncoderInput::requested(&writer.encoder_info().unwrap()).unwrap();
        assert!(matches!(
            writer.try_open_first(&input),
            Err(RenderEncodingError::CantOpenFile(_))
        ));
        assert!(writer.encoders.get_mut().unwrap().sessions.is_empty());
        assert!(writer.open.get_mut().unwrap().is_empty());

        std::fs::create_dir(&chunks).unwrap();
        writer.try_open_first(&input).unwrap();
        let sessions = writer.encoders.get_mut().unwrap();
        assert!(sessions.opened_once);
        assert!(sessions.sessions.get(&0) == Some(&Session::Open));
        let writer = writer.with_encoder_input(input);
        let stopped = AtomicBool::new(false);
        for frame in [1, 0] {
            let claim = FrameClaim {
                segment: 0,
                frame,
                last_in_segment: frame == 1,
            };
            writer.ensure_encoder(claim, &stopped).unwrap();
            writer.submit(claim, &[0; 64 * 64 * 4]).unwrap();
        }
        assert!(writer.encoders.lock().unwrap().sessions.is_empty());
        let files = writer.finish().unwrap();
        assert_eq!(files.len(), 1);
        assert!(files[0].metadata().unwrap().len() > 0);
    }
}
