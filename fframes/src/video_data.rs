use crate::{FFramesContext, media::GeneralVideoFileMetadata, media::ImageData};
use fframes_media::VideoMedia;
use fframes_media::video_frame_tick as editor_tick;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
use crate::error::Result;
#[cfg(not(target_arch = "wasm32"))]
use fframes_media::ImageMetadata;
pub use fframes_media::{FrameConvertOptions, PlaybackSpeed, ResizeVideoFrame, VideoColorInfo};
#[cfg(not(target_arch = "wasm32"))]
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, Weak},
};

#[cfg(target_arch = "wasm32")]
use std::cell::Cell;

/// A decoded frame of a video file.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) type SourceFrame<'media> = Arc<crate::media::FFmpegFrameBuf>;
/// A decoded frame of a video file: the editor's frame or the fallback image.
#[cfg(target_arch = "wasm32")]
pub(crate) type SourceFrame<'media> = Arc<WasmEditorVideoFrameFallback<'media>>;

/// Data returned by the video frame resolver callback.
#[cfg(target_arch = "wasm32")]
pub struct VideoFrameData {
    pub url: String,
    /// Data URL fallback for timeline preview rendering (works inside SVG-as-image)
    pub preview_url: Option<String>,
    pub width: u32,
    pub height: u32,
}

/// Function pointer type for resolving video frames from JS.
/// Called synchronously during `render_frame` to get a decoded frame.
/// The last argument tells whether the frame is requested for a timeline
/// preview (which only needs the poster and must not steer the decode queue).
#[cfg(target_arch = "wasm32")]
pub type VideoFrameResolver = fn(&str, i64, bool) -> Option<VideoFrameData>;

/// A browser video registered with the project's media provider.
#[cfg(target_arch = "wasm32")]
#[derive(Clone, Debug)]
pub struct EditorVideoSource {
    /// Original duration in seconds, before rounding to the public f32 metadata.
    pub duration: f64,
    /// Track clock, for example 1,000 ticks per second for a `WebM` movie.
    pub ticks_per_second: Option<f64>,
    /// Resolve a fractional project frame for this browser clip.
    pub resolve: fn(&str, f64, bool) -> Option<VideoFrameData>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static VIDEO_FRAME_RESOLVER: Cell<Option<VideoFrameResolver>> = const { Cell::new(None) };
}

/// Set the video frame resolver callback. Called once during editor setup.
/// The resolver is invoked synchronously from WASM during `render_frame`.
#[cfg(target_arch = "wasm32")]
pub fn set_video_frame_resolver(resolver: VideoFrameResolver) {
    VIDEO_FRAME_RESOLVER.with(|r| r.set(Some(resolver)));
}

pub trait FFramesSyncedVideoFrame<'media> {
    /// Converts the frame to RGBA at its display dimensions.
    /// Native renderers share the pixels between consecutive requests at the same size.
    #[allow(clippy::wrong_self_convention)]
    fn into_image(&self) -> ImageData<'media>;
    /// Converts and scales the frame to RGBA in one pass on native backends.
    /// Use the destination size to avoid allocating and uploading a larger image.
    /// The editor returns the original image and the SVG element controls its size.
    #[allow(clippy::wrong_self_convention)]
    fn into_resized_image(&self, options: &FrameConvertOptions) -> Option<ImageData<'media>>;
    /// Get the height of the frame with non-square pixels stretched to square ones
    fn height(&self) -> u32;
    /// Get the width of the frame with non-square pixels stretched to square ones
    fn width(&self) -> u32;
    /// Source time in seconds. The browser reports the requested position
    /// because it resolves the actual decoded picture after Rust draws the frame.
    fn timestamp_seconds(&self) -> f32;
    /// Source timestamp in track ticks. Browser frames use the requested
    /// source time, in microseconds if the track clock is unknown.
    fn timestamp(&self) -> i64;
    /// The average frames per second of the source, 0 if it is unknown.
    fn stream_fps(&self) -> f32;
    /// Get the duration of the origin video in frames
    fn stream_duration_in_seconds(&self) -> f32;
    /// Color tags of the source, unknown in the editor. Matrix and range are converted. HDR
    /// (`transfer`) and wide gamut (`primaries`) are not, the decoder warns about them.
    fn source_color(&self) -> VideoColorInfo {
        VideoColorInfo::default()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SyncVideoFrameInput<'media> {
    /// Timeline delay in seconds, relative to the scene when called inside a scene.
    /// Source playback starts at frame zero after this delay. Defaults to no delay.
    /// It is not a position in the file: to play a part of a file use [`Clip`](crate::Clip).
    pub start_from: f32,
    /// If `true` the video playback will be looped and will start from the beginning on the end.
    /// Also if `true` the `get_synced_video_frame` API should never return None, only in case of
    /// decoding errors, so in some cases it might be okay to panic if the frame is not available.
    pub looping: bool,
    /// Playback speed of the video: `2.0` plays it twice as fast, `0.5` at half speed.
    /// Every frame shows the source frame at `seconds since start_from * speed`, so the
    /// motion stays even at any speed and frame rate. With `looping` a loop takes
    /// `duration / speed` seconds. The speed is kept to 1/1000 (`PlaybackSpeed`); a value
    /// that is not positive and finite plays at normal speed. Default `1.0`.
    /// The speed is constant: each speed of a file has its own decoder, and the
    /// renderer keeps the 4 used last.
    pub speed: f32,
    /// Optional poster for the web player while its decoder is seeking.
    pub editor_fallback_image: Option<&'media ImageData<'media>>,
}

impl Default for SyncVideoFrameInput<'_> {
    fn default() -> Self {
        Self {
            start_from: 0.0,
            looping: false,
            speed: 1.0,
            editor_fallback_image: None,
        }
    }
}

/// This is used by the editor as a fallback for the static image
#[derive(Debug, Clone)]
pub struct WasmEditorVideoFrameFallback<'media> {
    fallback_image: ImageData<'media>,
    video_metadata: GeneralVideoFileMetadata,
    seconds: f64,
    ticks_per_second: f64,
}

impl<'media> FFramesSyncedVideoFrame<'media> for WasmEditorVideoFrameFallback<'media> {
    fn into_image(&self) -> ImageData<'media> {
        self.fallback_image.clone()
    }

    fn into_resized_image(&self, _options: &FrameConvertOptions) -> Option<ImageData<'media>> {
        Some(self.fallback_image.clone())
    }

    fn height(&self) -> u32 {
        self.video_metadata.height
    }

    fn width(&self) -> u32 {
        self.video_metadata.width
    }

    fn timestamp_seconds(&self) -> f32 {
        self.seconds as f32
    }

    fn timestamp(&self) -> i64 {
        editor_tick(self.seconds, self.ticks_per_second) as i64
    }

    fn stream_fps(&self) -> f32 {
        self.video_metadata.fps
    }

    fn stream_duration_in_seconds(&self) -> f32 {
        self.video_metadata.duration
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn decoded_image<'media>(pixels: Arc<usvgr::PreloadedImageData>) -> ImageData<'media> {
    let metadata = ImageMetadata {
        width: pixels.width,
        height: pixels.height,
    };
    let id = pixels.id.clone();
    ImageData::new_from_raw_data(pixels, id, metadata)
}

/// The image of a frame the decoder kept on the GPU, see
/// [`fframes_media::DecodeMode::GpuFrames`]. `None` for every frame in memory.
#[cfg(all(not(target_arch = "wasm32"), feature = "vulkan"))]
fn gpu_video_image<'media>(
    frame: &crate::media::FFmpegFrameBuf,
    options: Option<&FrameConvertOptions>,
) -> Option<ImageData<'media>> {
    frame.gpu_frame(options).map(fframes_media::gpu_video_image)
}

#[cfg(not(target_arch = "wasm32"))]
impl<'media> FFramesSyncedVideoFrame<'media> for crate::media::FFmpegFrameBuf {
    fn into_image(&self) -> ImageData<'media> {
        #[cfg(feature = "vulkan")]
        if let Some(image) = gpu_video_image(self, None) {
            return image;
        }
        let image_data = unsafe { self.convert_last_decoded_frame_into_svg_image(None) }
            .expect("Failed to convert frame to image");

        decoded_image(image_data)
    }

    fn into_resized_image(&self, options: &FrameConvertOptions) -> Option<ImageData<'media>> {
        // the GPU scales the frame when it draws it
        #[cfg(feature = "vulkan")]
        if let Some(image) = gpu_video_image(self, Some(options)) {
            return Some(image);
        }
        let image_data = unsafe { self.convert_last_decoded_frame_into_svg_image(Some(options)) }
            .map_err(|e| {
                crate::log::warn!("can not convert a video frame to an image: {e:?}");
            })
            .ok()?;

        Some(decoded_image(image_data))
    }

    fn width(&self) -> u32 {
        self.get_stream_width()
    }

    fn height(&self) -> u32 {
        self.get_stream_height()
    }

    fn timestamp_seconds(&self) -> f32 {
        unsafe { self.timestamp_seconds() }
    }

    fn timestamp(&self) -> i64 {
        unsafe { self.get_pts() }
    }

    fn stream_duration_in_seconds(&self) -> f32 {
        unsafe { self.get_stream_duration_in_frames() }
    }

    fn stream_fps(&self) -> f32 {
        self.get_stream_fps()
    }

    fn source_color(&self) -> VideoColorInfo {
        self.get_source_color()
    }
}

#[cfg(not(target_arch = "wasm32"))]
type DecoderCell = Mutex<Option<fframes_media::FFmpegDecoder>>;
#[cfg(not(target_arch = "wasm32"))]
type DecoderSlot = Arc<DecoderCell>;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct DecoderEntry {
    /// The preview job that used the decoder last, see `DecoderPool::finish_frame`.
    last_used: u64,
    /// The order of the last `DecoderPool::slot` call, for `MAX_DECODERS_PER_VIDEO`.
    last_access: u64,
    slot: DecoderSlot,
}

/// Only a reversed clip can opt into keeping decoded frames during export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceKey {
    Forward(u64),
    Reverse { key: u64, frame: usize },
}

/// What a decoder of a file is used for. Each key has its own decoder, so two uses of
/// one file at different positions do not seek the same decoder back and forth.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DecoderKey {
    /// `get_synced_video_frame` at a playback speed.
    Speed(PlaybackSpeed),
    /// `video_frame_at` with this key (one per `Clip`).
    Source(u64),
    Reverse(u64),
}

#[cfg(not(target_arch = "wasm32"))]
impl From<PlaybackSpeed> for DecoderKey {
    fn from(speed: PlaybackSpeed) -> Self {
        Self::Speed(speed)
    }
}

/// Each decoder keeps the file open and its frames in memory. A file used with more
/// keys closes the idle decoder that was used least recently.
#[cfg(not(target_arch = "wasm32"))]
const MAX_DECODERS_PER_VIDEO: usize = 4;

#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct DecoderPool {
    /// The decoders of each file, one per playback speed and one per clip: offsets of
    /// different speeds and clips point to different parts of the file.
    sources: HashMap<PathBuf, Vec<(DecoderKey, DecoderEntry)>>,
    generation: u64,
    accesses: u64,
    reverse_bytes: usize,
    reverse_slots: Vec<(Weak<DecoderCell>, usize)>,
}

#[cfg(not(target_arch = "wasm32"))]
impl DecoderPool {
    /// Only a few software decoders may retain preroll. `FFmpeg` keeps freed
    /// buffers in each codec's own pool, so retire the idle decoder as well
    /// as the frames. Leave this frame's other layers and busy slots alone.
    fn reverse_budget(
        &mut self,
        slot: &DecoderSlot,
        frame: usize,
    ) -> (usize, Option<fframes_media::FFmpegDecoder>) {
        const SLOT_BYTES: usize = 64 * 1024 * 1024;
        if self.reverse_bytes == 0 {
            return (0, None);
        }
        // Favor one useful window for large pictures over two that cannot
        // each fit two frames when a render uses many decoder workers.
        let capacity = (self.reverse_bytes / SLOT_BYTES).clamp(1, 2);
        let slots = &mut self.reverse_slots;
        let current = Arc::downgrade(slot);
        slots.retain(|(s, _)| s.strong_count() != 0 && !s.ptr_eq(&current));
        let mut retired = None;
        if slots.len() == capacity {
            let Some(idle) = slots
                .iter()
                .position(|(s, last)| last.abs_diff(frame) > 1 && s.strong_count() == 1)
            else {
                return (0, None);
            };
            if let Some(old) = slots[idle].0.upgrade() {
                let Ok(mut guard) = old.try_lock() else {
                    return (0, None);
                };
                retired = guard.take();
            }
            slots.remove(idle);
        }
        slots.push((current, frame));
        (self.reverse_bytes.min(SLOT_BYTES), retired)
    }

    fn slot(&mut self, path: &Path, key: impl Into<DecoderKey>) -> DecoderSlot {
        let key = key.into();
        self.accesses += 1;
        let decoders = if let Some(decoders) = self.sources.get_mut(path) {
            decoders
        } else {
            self.sources.entry(path.to_owned()).or_default()
        };
        let index = if let Some(index) = decoders.iter().position(|(k, _)| *k == key) {
            index
        } else {
            if decoders.len() >= MAX_DECODERS_PER_VIDEO
                && let Some(idle) = decoders
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, entry))| Arc::strong_count(&entry.slot) == 1)
                    .min_by_key(|(_, (_, entry))| entry.last_access)
                    .map(|(index, _)| index)
            {
                decoders.remove(idle);
            }
            decoders.push((key, DecoderEntry::default()));
            decoders.len() - 1
        };
        let entry = &mut decoders[index].1;
        entry.last_used = self.generation;
        entry.last_access = self.accesses;
        Arc::clone(&entry.slot)
    }

    /// The decoders of `path` at every speed and of every clip. A bare file name finds an unambiguous source.
    fn slots_of(&self, path: &Path) -> Vec<DecoderSlot> {
        let decoders = self.sources.get(path).or_else(|| {
            let mut matches = self
                .sources
                .iter()
                .filter(|(source, _)| source.file_name() == Some(path.as_os_str()));
            let (_, decoders) = matches.next()?;
            matches.next().is_none().then_some(decoders)
        });
        decoders.map_or_default(|decoders| {
            decoders
                .iter()
                .map(|(_, entry)| Arc::clone(&entry.slot))
                .collect()
        })
    }

    fn finish_frame(&mut self, concurrent_jobs: usize) -> Vec<DecoderSlot> {
        // Count completed jobs, not timeline positions. Scrubs, loops and out-of-order
        // workers share the same grace period. Keep all layers of an active composition.
        self.generation += 1;
        let generation = self.generation;
        let grace = concurrent_jobs.max(1) as u64 + 1;
        let mut retired = Vec::new();
        self.sources.retain(|_, decoders| {
            retired.extend(
                decoders
                    .extract_if(.., |(_, entry)| {
                        generation - entry.last_used > grace && Arc::strong_count(&entry.slot) == 1
                    })
                    .map(|(_, entry)| entry.slot),
            );
            !decoders.is_empty()
        });
        retired
    }
}

#[derive(Clone)]
#[allow(dead_code)]
pub struct VideoDecodersWorker {
    buffer_size: usize,
    #[cfg(not(target_arch = "wasm32"))]
    pool: Arc<Mutex<DecoderPool>>,
    #[cfg(not(target_arch = "wasm32"))]
    mode: fframes_media::DecodeMode,
}

impl std::fmt::Debug for VideoDecodersWorker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VideoDecodersWorker")
            .finish_non_exhaustive()
    }
}

impl Default for VideoDecodersWorker {
    fn default() -> Self {
        Self::new(1)
    }
}

impl VideoDecodersWorker {
    pub fn new(buffer_size: usize) -> Self {
        VideoDecodersWorker {
            buffer_size,
            #[cfg(not(target_arch = "wasm32"))]
            pool: Arc::default(),
            #[cfg(not(target_arch = "wasm32"))]
            mode: fframes_media::DecodeMode::Configured,
        }
    }

    /// Share at most 512 MiB of reverse history between the export's decoder
    /// workers, with at most 64 MiB of decoded planes per active reverse slot.
    #[doc(hidden)]
    #[cfg(not(target_arch = "wasm32"))]
    pub fn for_export(workers: usize) -> Self {
        let worker = Self::default();
        worker.pool.lock().unwrap().reverse_bytes = 512 * 1024 * 1024 / workers.max(1);
        worker
    }

    /// Decoders of a render that draws on the GPU of the Vulkan device shared with them
    /// (`shared_vulkan_device`). Only the Skia backend with the
    /// `vulkan-video` feature turns this on, for the frames it can draw from the GPU.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn with_gpu_frames(mut self, max_frames: usize) -> Self {
        self.mode = fframes_media::DecodeMode::GpuFrames { max_frames };
        self
    }

    /// The native studio keeps only recently used source decoders between frames.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn for_preview(software_decode: bool) -> Self {
        Self {
            mode: if software_decode {
                fframes_media::DecodeMode::Software
            } else {
                fframes_media::DecodeMode::Preview
            },
            ..Self::default()
        }
    }

    /// Retire idle decoder sessions outside the pool lock, including after a seek
    /// into a scene that contains no video files.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn finish_preview_frame(&self, concurrent_jobs: usize) {
        let retired = self
            .pool
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .finish_frame(concurrent_jobs);
        drop(retired);
    }

    #[cfg(target_arch = "wasm32")]
    pub(crate) fn get_synced_frame<'media>(
        &self,
        media_ref: &VideoMedia,
        offset: i64,
        ctx: &FFramesContext<'_, 'media>,
        options: &SyncVideoFrameInput<'media>,
    ) -> crate::error::Result<Option<SourceFrame<'media>>> {
        let speed = PlaybackSpeed::new(options.speed);
        Self::editor_frame_at(
            media_ref,
            offset as f64 * f64::from(speed.thousandths())
                / (ctx.time_base.fps as f64 * f64::from(PlaybackSpeed::SCALE)),
            options.looping.then_some(0.0),
            false,
            ctx,
            options.editor_fallback_image,
        )
    }

    /// The frame at `seconds` of the file in the editor, or the fallback image.
    /// With a `loop_start`, seconds past the end of the file wrap to it.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn get_frame_at_source<'f>(
        &self,
        media_ref: &VideoMedia,
        seconds: f64,
        loop_start: Option<f64>,
        _key: SourceKey,
        ctx: &FFramesContext<'_, '_>,
        editor_fallback_image: Option<&'f ImageData<'f>>,
    ) -> crate::error::Result<Option<SourceFrame<'f>>> {
        Self::editor_frame_at(
            media_ref,
            seconds,
            loop_start,
            true,
            ctx,
            editor_fallback_image,
        )
    }

    #[cfg(target_arch = "wasm32")]
    fn editor_frame_at<'f>(
        media_ref: &VideoMedia,
        seconds: f64,
        loop_start: Option<f64>,
        seek: bool,
        ctx: &FFramesContext<'_, '_>,
        editor_fallback_image: Option<&'f ImageData<'f>>,
    ) -> crate::error::Result<Option<SourceFrame<'f>>> {
        let Some(metadata) = media_ref.metadata else {
            return Ok(None);
        };
        let source = ctx
            .media_source
            .and_then(|media| media.editor_video_source(&media_ref.path));
        let duration = source.map_or(f64::from(metadata.duration), |video| video.duration);
        if !duration.is_finite() || duration <= 0.0 {
            return Err(crate::error::FFramesError::UserError(
                "Cannot seek a video without a finite positive duration".to_owned(),
            ));
        }
        let epsilon = if source.is_some() {
            4.0 * f64::EPSILON
        } else {
            f64::from(f32::EPSILON)
        };
        let Some(position) = editor_source_time(seconds, duration, loop_start, epsilon) else {
            return Ok(None);
        };
        let ticks = source.and_then(|video| video.ticks_per_second);
        let Some(position) = editor_sample_time(position, duration, loop_start, seek, ticks) else {
            return Ok(None);
        };
        Ok(editor_frame(
            media_ref,
            metadata,
            position,
            source,
            ctx,
            editor_fallback_image,
        ))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn get_buffered_frame_image(
        &self,
        pts: i64,
        filename: &str,
    ) -> Result<Option<Arc<usvgr::PreloadedImageData>>> {
        let slots = self.pool.lock()?.slots_of(Path::new(filename));
        for slot in slots {
            let image = slot
                .lock()?
                .as_ref()
                .and_then(|decoder| decoder.get_decoded_image_in_buf(pts));
            if image.is_some() {
                return Ok(image);
            }
        }
        Ok(None)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn get_synced_frame<'media>(
        &self,
        VideoMedia { path, .. }: &VideoMedia,
        offset: i64,
        ctx: &FFramesContext<'_, 'media>,
        options: &SyncVideoFrameInput,
    ) -> Result<Option<Arc<impl FFramesSyncedVideoFrame<'media> + 'media>>> {
        // A slot serializes the cursor of this source at this speed. Opening a file,
        // decoding a frame or tearing down a hardware session never holds the pool lock.
        let speed = PlaybackSpeed::new(options.speed);
        let slot = self.pool.lock()?.slot(path, speed);
        let mut guard = slot.lock()?;
        unsafe {
            let decoder = match guard.as_mut() {
                Some(decoder) => decoder,
                None => guard.insert(
                    fframes_media::FFmpegDecoder::new_with_mode(
                        path,
                        ctx.time_base.fps,
                        self.buffer_size,
                        self.mode,
                    )?
                    .with_playback_speed(speed),
                ),
            };
            let has_frame = if options.looping {
                decoder.decode_looping(offset)?
            } else {
                decoder.decode_up_to(offset)?
            };
            Ok(has_frame.then(|| decoder.retained_frame()).transpose()?)
        }
    }

    /// The frame at `seconds` of the file, decoded by the decoder of `key`. With a
    /// `loop_start`, seconds past the end of the file wrap to it.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn get_frame_at_source<'f>(
        &self,
        VideoMedia { path, .. }: &VideoMedia,
        seconds: f64,
        loop_start: Option<f64>,
        key: SourceKey,
        ctx: &FFramesContext<'_, '_>,
        _editor_fallback_image: Option<&'f ImageData<'f>>,
    ) -> Result<Option<SourceFrame<'f>>> {
        let decoder_key = match key {
            SourceKey::Forward(id) => DecoderKey::Source(id),
            SourceKey::Reverse { key, .. } => DecoderKey::Reverse(key),
        };
        let slot = self.pool.lock()?.slot(path, decoder_key);
        let mut guard = slot.lock()?;
        unsafe {
            let decoder = match guard.as_mut() {
                Some(decoder) => decoder,
                None => guard.insert(fframes_media::FFmpegDecoder::new_with_mode(
                    path,
                    ctx.time_base.fps,
                    self.buffer_size,
                    self.mode,
                )?),
            };
            if let SourceKey::Reverse { frame, .. } = key
                && self.mode == fframes_media::DecodeMode::Configured
                && decoder.supports_reverse_history()
            {
                let (bytes, retired) = self.pool.lock()?.reverse_budget(&slot, frame);
                drop(retired);
                decoder.enable_reverse_history(bytes);
            }
            let has_frame = match loop_start {
                Some(loop_start) => decoder.decode_at_seconds_looping(seconds, loop_start)?,
                None => decoder.decode_at_seconds(seconds)?,
            };
            Ok(has_frame.then(|| decoder.retained_frame()).transpose()?)
        }
    }
}

/// Loop before sampling. Legacy metadata stores durations as f32.
/// Browser sources retain the track's original f64 duration.
#[cfg(any(test, target_arch = "wasm32"))]
fn editor_source_time(
    seconds: f64,
    duration: f64,
    loop_start: Option<f64>,
    epsilon: f64,
) -> Option<f64> {
    if !seconds.is_finite() {
        return None;
    }
    let tolerance = seconds.abs().max(duration) * epsilon;
    // Clip positions and loop starts are both f64. Keep them together and
    // perform the modulo only after reaching the end of the source.
    if seconds + tolerance < duration {
        return Some(seconds.max(0.0));
    }
    let start = loop_start.filter(|&start| start < duration)?;
    let t = start + (seconds - start).rem_euclid(duration - start);
    let position = if duration - t <= tolerance || t - start <= tolerance {
        start
    } else {
        t
    };
    Some(position.max(0.0))
}

// Seek and playback use the same source clock. Only a seek with no known
// track clock uses microseconds. Keep the playback step for browser lookahead.
#[cfg(any(test, target_arch = "wasm32"))]
fn editor_sample_time(
    position: f64,
    duration: f64,
    loop_start: Option<f64>,
    seek: bool,
    ticks_per_second: Option<f64>,
) -> Option<f64> {
    let sample = |seconds: f64| {
        let time = if seek && ticks_per_second.is_none() {
            (seconds * 1_000_000.).round() / 1_000_000.
        } else {
            seconds
        };
        let inside = match ticks_per_second {
            Some(ticks) => editor_tick(time, ticks) < (duration * ticks).round(),
            None => time < duration,
        };
        inside.then_some(time)
    };
    sample(position).or_else(|| sample(loop_start?.max(0.0)))
}

/// Resolve a source time through this project's decoder, falling back to
/// the legacy whole-frame callback for manually registered sources.
#[cfg(target_arch = "wasm32")]
fn editor_frame<'f>(
    media_ref: &VideoMedia,
    metadata: GeneralVideoFileMetadata,
    position: f64,
    source: Option<&EditorVideoSource>,
    ctx: &FFramesContext<'_, '_>,
    editor_fallback_image: Option<&'f ImageData<'f>>,
) -> Option<SourceFrame<'f>> {
    use crate::media::{ImageMetadata, OwnedSharedString};

    let ticks_per_second = source
        .and_then(|video| video.ticks_per_second)
        .unwrap_or(1_000_000.);
    // Call into JS to get a decoded video frame from the buffer manager.
    // The callback returns a buffered frame or None synchronously.
    if let Some(filename) = media_ref.path.file_name().map(|f| f.to_string_lossy()) {
        let is_preview = matches!(ctx.mode, crate::FFramesMode::EditorTimelinePreview);
        let offset = position * ctx.time_base.fps as f64;
        let frame_data = if let Some(source) = source {
            (source.resolve)(&filename, offset, is_preview)
        } else {
            let frame = i64::try_from(ctx.time_base.seconds_to_frames(position)).ok()?;
            VIDEO_FRAME_RESOLVER.with(|resolver| {
                let resolve = resolver.get()?;
                resolve(&filename, frame, is_preview)
            })
        };

        if let Some(data) = frame_data {
            // preview_url (data URL) is used for timeline canvas rendering
            // where SVG-as-image blocks blob URL resolution.
            // Falls back to the main url if no preview_url is provided.
            let preview_source = data.preview_url.as_deref().unwrap_or(&data.url);

            return Some(Arc::new(WasmEditorVideoFrameFallback {
                fallback_image: ImageData::new_from_web_source(
                    OwnedSharedString::new_owned(preview_source.to_owned()),
                    data.url,
                    format!("__video_frame_{filename}_{offset}"),
                    ImageMetadata {
                        width: data.width,
                        height: data.height,
                    },
                ),
                video_metadata: metadata,
                seconds: position,
                ticks_per_second,
            }));
        }
    }

    // Fall back to static fallback image (no decoded frames available yet)
    Some(Arc::new(WasmEditorVideoFrameFallback {
        fallback_image: editor_fallback_image?.clone(),
        video_metadata: metadata,
        seconds: position,
        ticks_per_second,
    }))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod decoder_pool_tests {
    use super::*;

    #[test]
    fn editor_seeks_use_the_track_clock_like_playback() {
        for (seconds, clock, expected) in [
            (2. / 30., 10_000_000., 666_667.),
            (1.001 / 60., 90_000., 1502.),
            (288.250_000_000_5, 1_000_000_000., 288_250_000_001.),
        ] {
            for seek in [false, true] {
                let time = editor_sample_time(seconds, 300., None, seek, Some(clock)).unwrap();
                assert_eq!(editor_tick(time, clock), expected);
            }
        }
    }

    #[test]
    fn editor_seeks_preserve_fractional_positions_across_loops() {
        let last = f64::from(3599.999_f32);
        assert_eq!(
            editor_source_time(last, 3600.0, None, f64::EPSILON),
            Some(last)
        );
        let duration = f64::from(137.0_f32 / 30.0);
        let frame = |offset: f64, start| {
            editor_source_time(offset / 30.0, duration, start, f64::from(f32::EPSILON))
                .map(|seconds| seconds * 30.0)
        };
        assert_eq!(frame(0.5, None), Some(0.5));
        assert_eq!(frame(136.75, None), Some(136.75));
        assert!((frame(137.5, Some(0.0)).unwrap() - 0.5).abs() < 0.0001);
        assert_eq!(frame(137.0, None), None);
        assert_eq!(frame(137.0, Some(0.0)), Some(0.0));
        assert!((frame(304.0, Some(0.0)).unwrap() - 30.0).abs() < 0.0001);
        assert_eq!(frame(137.0, Some(1.0)), Some(30.0));
        assert_eq!(frame(244.0, Some(1.0)), Some(30.0));
        let offset = f64::from(0.7_f32);
        assert_eq!(editor_tick(offset, 90_000.), 63_000.);
        assert_eq!(editor_tick(0.5_f64.next_down(), 25.), 13.);
        assert_eq!(editor_sample_time(offset + 1., 1.7, None, true, None), None);
        assert_eq!(
            editor_sample_time(offset + 1., 1.7, Some(offset), true, None),
            Some(0.7)
        );
        for seek in [false, true] {
            let sample = |time, start| editor_sample_time(time, 2., start, seek, Some(1000.));
            assert_eq!(sample(1.9994, None), Some(1.9994));
            assert_eq!(sample(1.9995, None), None);
            assert_eq!(sample(1.9995_f64.next_down(), Some(0.)), Some(0.));
            assert_eq!(sample(1.9997, Some(0.9997)), Some(0.9997));
        }
        let start = f64::from(0.1_f32);
        let source = editor_source_time(start, 2.0, Some(start), 4.0 * f64::EPSILON).unwrap();
        assert!((source - 0.1).abs() < 1e-8);
        assert_eq!(
            editor_source_time(0.033, 3600.0, None, f64::EPSILON),
            Some(0.033)
        );
        let duration = 5401.0 / 30.0;
        for loops in [1.0, 2.0, 100.0] {
            let time = duration * loops + 1.0 / 30.0;
            let source = editor_source_time(time, duration, Some(0.0), 4.0 * f64::EPSILON).unwrap();
            assert_eq!((source * 90_000.0).round(), 3000.0);
        }
    }

    #[test]
    fn clips_age_out_without_evicting_active_layers_or_in_flight_work() {
        let mut pool = DecoderPool::default();
        let first = Path::new("first/clip.mp4");
        let second = Path::new("second/clip.mp4");
        let normal = PlaybackSpeed::NORMAL;
        let held = pool.slot(first, normal);
        assert!(!Arc::ptr_eq(&held, &pool.slot(second, normal)));
        for _ in 0..24 {
            // Overlapping sources in a composite must all stay warm.
            for i in 0..12 {
                pool.slot(Path::new(&format!("layer-{i}.mp4")), normal);
            }
            drop(pool.finish_frame(5));
        }
        assert!(!pool.sources.contains_key(second));
        assert!(Arc::ptr_eq(&held, &pool.slot(first, normal)));
        assert_eq!(pool.sources.len(), 13);
        drop(held);
        for _ in 0..9 {
            drop(pool.finish_frame(5));
        }
        assert!(pool.sources.is_empty());
    }

    #[test]
    fn reverse_history_leaves_busy_slots_and_other_layers_alone() {
        let worker = VideoDecodersWorker::for_export(4);
        let mut pool = worker.pool.lock().unwrap();
        let a = pool.slot(Path::new("a.mp4"), DecoderKey::Reverse(1));
        let b = pool.slot(Path::new("b.mp4"), DecoderKey::Reverse(1));
        let c = pool.slot(Path::new("c.mp4"), DecoderKey::Reverse(1));
        let bytes = pool.reverse_budget(&a, 0).0;
        assert_eq!(bytes, 64 * 1024 * 1024);
        assert_eq!(pool.reverse_budget(&b, 0).0, bytes);
        assert_eq!(pool.reverse_budget(&c, 5).0, 0);
        drop(a);
        // A is idle but the preceding frame's layers may be drawn in a
        // different order. B is still in use by another job.
        assert_eq!(pool.reverse_budget(&c, 1).0, 0);
        assert_eq!(pool.reverse_budget(&c, 2).0, bytes);
        assert_eq!(pool.reverse_budget(&b, 2).0, bytes);
        assert_eq!(pool.reverse_slots.len(), 2);
    }

    #[test]
    fn reversed_clip_reuses_preroll_and_matches_forward_vfr_frames() {
        use crate::{Clip, DynamicMediaProvider, FFramesMode, Frame, TimeBase, VideoSize};
        use std::process::Command;

        // Two 60-picture GOPs with B-frames and a missing presentation time
        // every five ticks. The 60 fps timeline also samples between pictures.
        let path = std::env::temp_dir().join(format!("reverse-{}.mp4", uuid::Uuid::new_v4()));
        let output = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=64x48:rate=30:duration=5",
            ])
            .args(["-vf", "select='not(eq(mod(n,5),2))'", "-fps_mode", "vfr"])
            .args(["-c:v", "libx264", "-g", "60", "-bf", "3", "-x264-params"])
            .args(["b-adapt=0:scenecut=0", "-video_track_timescale", "90000"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );

        let media = DynamicMediaProvider::default().with_video(
            "clip.mp4",
            VideoMedia {
                path: path.clone(),
                metadata: None,
            },
        );
        let ctx = FFramesContext {
            time_base: TimeBase {
                fps: 60,
                sample_rate: 48_000,
            },
            current_video_size: VideoSize {
                width: 64,
                height: 48,
            },
            duration_in_frames: 600,
            mode: FFramesMode::Renderer,
            media_source: Some(&media),
            scenes: None,
            font_source: None,
            abort_signal: None,
        };
        let worker = VideoDecodersWorker::for_export(1);
        let frame = |i| Frame::__internal_make_for_renderer(i, i, 60, None, worker.clone());
        let forward = Clip::new("clip.mp4", 0.0..5.0);
        let reverse = forward.clone().reverse().looping();
        let expected: Vec<_> = (0..300)
            .map(|i| {
                let picture = forward.frame(&frame(i), &ctx).unwrap();
                (picture.timestamp(), picture.into_image().href())
            })
            .collect();
        // Cross GOPs and window evictions, wrap, then go to EOF after a
        // backward hit. The decoder must still hold the real last picture.
        for i in (0..300).chain([300, 301, 311, 300, 524, 301, 301, 344, 599]) {
            let actual = reverse.frame(&frame(i), &ctx).unwrap();
            let (pts, image) = &expected[299 - i % 300];
            assert_eq!(actual.timestamp(), *pts, "frame {i}");
            assert_eq!(actual.into_image().href().data, image.data, "frame {i}");
        }
        let software = {
            let pool = worker.pool.lock().unwrap();
            let slots = &pool.sources[&path];
            assert_eq!(slots.len(), 2);
            assert!(matches!(slots[0].0, DecoderKey::Source(_)));
            assert!(matches!(slots[1].0, DecoderKey::Reverse(_)));
            let (first, second) = (
                slots[0].1.slot.lock().unwrap(),
                slots[1].1.slot.lock().unwrap(),
            );
            assert_eq!(first.as_ref().unwrap().seeks(), 0);
            let decoder = second.as_ref().unwrap();
            if decoder.supports_reverse_history() {
                assert!(decoder.seeks() < 20, "sought {} times", decoder.seeks());
            }
            decoder.supports_reverse_history()
        };

        if software {
            // Three distinct trims share this file. Retiring a reverse decoder
            // must not change a picture already held by the renderer.
            let held = reverse.frame(&frame(7), &ctx).unwrap();
            let b = Clip::new("clip.mp4", 1.0..5.0).reverse();
            let c = Clip::new("clip.mp4", 2.0..5.0).reverse();
            b.frame(&frame(7), &ctx).unwrap();
            c.frame(&frame(7), &ctx).unwrap();
            c.frame(&frame(8), &ctx).unwrap();
            {
                let pool = worker.pool.lock().unwrap();
                let slots = &pool.sources[&path];
                assert_eq!(slots.len(), 4);
                assert!(slots[1].1.slot.lock().unwrap().is_some());
            }
            c.frame(&frame(9), &ctx).unwrap();
            {
                let pool = worker.pool.lock().unwrap();
                let slots = &pool.sources[&path];
                assert!(slots[0].1.slot.lock().unwrap().is_some());
                assert!(slots[1].1.slot.lock().unwrap().is_none());
            }
            assert_eq!(held.timestamp(), expected[292].0);
            assert_eq!(held.into_image().href().data, expected[292].1.data);
            let tail = reverse.frame(&frame(0), &ctx).unwrap();
            assert_eq!(tail.into_image().href().data, expected[299].1.data);
        }
        drop(worker);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_file_keeps_one_decoder_per_speed_and_closes_the_idle_one_used_least_recently() {
        let mut pool = DecoderPool::default();
        let clip = Path::new("clip.mp4");
        let normal = pool.slot(clip, PlaybackSpeed::new(1.0));
        // Speeds that round to the same thousandth share a decoder.
        assert!(Arc::ptr_eq(
            &normal,
            &pool.slot(clip, PlaybackSpeed::new(1.000_1))
        ));
        let held = pool.slot(clip, PlaybackSpeed::new(2.0));
        for speed in [0.5, 1.5] {
            pool.slot(clip, PlaybackSpeed::new(speed));
        }
        assert_eq!(pool.sources[clip].len(), MAX_DECODERS_PER_VIDEO);
        drop(normal);
        // A fifth speed closes the idle decoder used least recently, not the one in use.
        pool.slot(clip, PlaybackSpeed::new(3.0));
        let keys: Vec<_> = pool.sources[clip].iter().map(|(key, _)| *key).collect();
        assert_eq!(
            keys,
            [2.0, 0.5, 1.5, 3.0].map(|speed| DecoderKey::Speed(PlaybackSpeed::new(speed)))
        );
        assert_eq!(pool.slots_of(Path::new("clip.mp4")).len(), 4);
        drop(held);
    }
}
