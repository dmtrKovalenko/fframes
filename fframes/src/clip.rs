//! A part of a video file played inside a scene.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::{Bound, Range, RangeBounds};
use std::sync::Arc;

use crate::media::ImageData;
use crate::video_data::FFramesSyncedVideoFrame;
use crate::{
    Duration, FFramesContext, Frame, FrameConvertOptions, PlaybackSpeed, ResizeVideoFrame,
};

/// A part of a video file: the seconds `source` of `video`, played at `speed` from the
/// second `at` of the scene that shows it.
///
/// A clip has no position on the timeline, so it moves with its scene when an earlier
/// scene gets shorter. Put the sound that belongs to the clip (the voice recorded with
/// it) into the scene's `audio` at the same second.
///
/// [`Clip::image`] gives the frame of the current frame as an image. Draw it like any
/// other image, with your own size, crop, transform, filter, mask or shader:
///
/// ```rust,ignore
/// use fframes::{
///     AudioMap, AudioTimestamp::Second, AudioTrack, Clip, Duration, FFramesContext, Frame,
///     Scene, Svgr,
/// };
///
/// /// The DJI recording starts 3.650375 s before the camera file.
/// const DJI_AFTER_CAMERA: f64 = 3.650375;
///
/// #[derive(Debug)]
/// struct Hook<'a> {
///     face: Clip<'a>,
///     plan: Clip<'a>,
/// }
///
/// impl Scene for Hook<'_> {
///     fn duration(&self) -> Duration<'_> {
///         self.face.duration()
///     }
///
///     fn audio(&self) -> AudioMap<'_> {
///         AudioMap::from([AudioTrack::new(
///             "dji_13.wav",
///             Second(0.)..Second(self.face.seconds() as f32),
///         )
///         .offset((self.face.source.start + DJI_AFTER_CAMERA) as f32)])
///     }
///
///     fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
///         let Some(face) = self.face.image(&frame, ctx) else { return Svgr::empty() };
///         // decoded at the size it is shown
///         let plan = self.plan.image_at_width(&frame, ctx, 440);
///         fframes::svgr!(
///             <g>
///                 <image href={face.href()} x="0" y="0" width="1080" height="1920"
///                        preserveAspectRatio="xMidYMid slice" />
///                 {plan.map(|plan| fframes::svgr!(
///                     <image href={plan.href()} x="580" y="1180" width="440" height="660"
///                            preserveAspectRatio="xMidYMid slice" clip-path="url(#rounded)" />
///                 ))}
///             </g>
///         )
///     }
/// }
///
/// let hook = Hook {
///     face: Clip::new("IMG_0926.mov", 19.2..24.7),
///     // a screen recording from 1.2 s of the scene
///     plan: Clip::new("screen.mov", 3.0..6.0).speed(1.5).at(1.2),
/// };
/// ```
///
/// Each clip decodes with its own decoder, so a clip and a picture in picture of the
/// same file do not slow each other down. A reversed clip seeks back on every frame:
/// with long keyframe intervals (phone footage) it is slow to render.
#[derive(Debug, Clone)]
pub struct Clip<'a> {
    /// The video file, a name of the media folder.
    pub video: &'a str,
    /// The seconds of the file the clip plays, `start` included, `end` not. An `end` of
    /// `f64::INFINITY` plays to the end of the file.
    pub source: Range<f64>,
    /// The second of the scene when the clip starts. Default `0.0`.
    pub at: f32,
    /// `2.0` plays the clip twice as fast (and half as long), `0.5` at half speed.
    /// Kept to 1/1000 like [`PlaybackSpeed`]. Default `1.0`.
    pub speed: f32,
    /// Plays the clip backwards, from the end of `source` to its start. Needs an end.
    pub reverse: bool,
    /// Starts the clip again after its end, for as long as the scene shows it. A clip to the
    /// end of the file starts again at the end of the file.
    pub looping: bool,
    /// The image the editor shows until the frame is decoded.
    pub editor_fallback_image: Option<&'a ImageData<'a>>,
}

impl<'a> Clip<'a> {
    /// The seconds `source` of `video` at normal speed, from the start of the scene.
    /// `19.2..24.7` plays 5.5 s of the file, `19.2..` plays from 19.2 s to the end of the
    /// file.
    pub fn new(video: &'a str, source: impl RangeBounds<f64>) -> Self {
        let start = match source.start_bound() {
            Bound::Included(&start) | Bound::Excluded(&start) => start,
            Bound::Unbounded => 0.0,
        };
        let end = match source.end_bound() {
            Bound::Included(&end) | Bound::Excluded(&end) => end,
            Bound::Unbounded => f64::INFINITY,
        };
        Self {
            video,
            source: start..end,
            at: 0.0,
            speed: 1.0,
            reverse: false,
            looping: false,
            editor_fallback_image: None,
        }
    }

    #[must_use]
    pub fn at(mut self, seconds: f32) -> Self {
        self.at = seconds;
        self
    }

    #[must_use]
    pub fn speed(mut self, speed: f32) -> Self {
        self.speed = speed;
        self
    }

    #[must_use]
    pub fn reverse(mut self) -> Self {
        self.reverse = true;
        self
    }

    #[must_use]
    pub fn looping(mut self) -> Self {
        self.looping = true;
        self
    }

    #[must_use]
    pub fn editor_fallback_image(mut self, image: Option<&'a ImageData<'a>>) -> Self {
        self.editor_fallback_image = image;
        self
    }

    fn speed_value(&self) -> f64 {
        f64::from(PlaybackSpeed::new(self.speed).thousandths()) / f64::from(PlaybackSpeed::SCALE)
    }

    fn source_seconds_len(&self) -> f64 {
        (self.source.end - self.source.start).max(0.0)
    }

    /// The length of the clip on the timeline in seconds: the source length divided by
    /// the speed. Infinite for a clip to the end of the file.
    pub fn seconds(&self) -> f64 {
        self.source_seconds_len() / self.speed_value()
    }

    /// The length of the clip, for the `duration` of the scene that shows it. It does not
    /// include `at`. A clip to the end of the file lasts the rest of the file at normal
    /// speed: give it an end to play it at another speed.
    pub fn duration(&self) -> Duration<'a> {
        if self.source.end.is_finite() {
            Duration::Seconds(self.seconds() as f32)
        } else if self.source.start > 0.0 {
            Duration::FromVideo(self.video) - Duration::Seconds(self.source.start as f32)
        } else {
            Duration::FromVideo(self.video)
        }
    }

    /// The number of frames the clip plays at `fps`, the same as [`Clip::duration`].
    /// `usize::MAX` for a clip to the end of the file.
    pub fn frames(&self, fps: usize) -> usize {
        crate::time_base::seconds_to_frames(self.seconds(), fps)
    }

    /// The second of the file shown on frame `index` of the clip (0 is the first frame of
    /// the clip, at `at`). `None` after the end of the clip unless it loops.
    pub fn source_seconds(&self, index: usize, fps: usize) -> Option<f64> {
        let frames = self.frames(fps);
        if frames == 0 || (index >= frames && !self.looping) {
            return None;
        }

        let step = self.speed_value() / fps as f64;
        let played = (index % frames) as f64 * step;
        let seconds = if self.reverse {
            (self.source.end - step - played).max(self.source.start)
        } else {
            self.source.start + played
        };
        Some(seconds)
    }

    /// The decoded frame of the clip on `frame` of the scene, with its size and timestamp.
    /// `None` before `at`, after the end, or when the file is missing or fails to decode.
    pub fn frame(
        &self,
        frame: &Frame,
        ctx: &FFramesContext<'_, '_>,
    ) -> Option<Arc<impl FFramesSyncedVideoFrame<'a> + use<'a>>> {
        let (seconds, loop_start) = self.request(frame)?;
        frame.video_frame_at_keyed(
            ctx,
            self.video,
            seconds,
            loop_start,
            self.decoder_key(),
            self.editor_fallback_image,
        )
    }

    fn request(&self, frame: &Frame) -> Option<(f64, Option<f64>)> {
        let start_frame = frame.second_to_frame(self.at);
        let index = frame.index.checked_sub(start_frame)?;
        let seconds = self.source_seconds(index, frame.fps)?;
        // The end of an open clip is known to the decoder only, so it wraps the time there.
        let loop_start =
            (self.looping && !self.source.end.is_finite()).then_some(self.source.start);
        Some((seconds, loop_start))
    }

    /// Retains the full 16-bit sensor frame and its as-shot color metadata for
    /// development on the CPU. Native only, with `FFmpeg` 9 or newer and the
    /// `ProRes RAW` decoder. Uses the same timing as [`Clip::frame`].
    ///
    /// Returns `Ok(None)` outside the clip. Missing media, other codecs, missing
    /// color metadata and decode failures are errors. There is no automatic
    /// fallback to the generic video conversion. On the native CPU renderer,
    /// enable `compile-time-svgtree` to keep the pixels attached to an image
    /// layer in `svgr!`. Decoding works independently of that feature.
    ///
    /// ```rust
    /// # #[cfg(not(target_arch = "wasm32"))]
    /// fn layer(frame: &fframes::Frame, ctx: &fframes::FFramesContext<'_, '_>)
    ///     -> fframes::error::Result<fframes::Svgr<'static>> {
    ///     let clip = fframes::Clip::new("take.mov", 2.0..5.0);
    ///     let Some(raw) = clip.prores_raw_frame(frame, ctx)? else {
    ///         return Ok(fframes::Svgr::empty());
    ///     };
    ///     // Lower exposure by one stop before SDR clipping.
    ///     let image = raw.develop(-1.0)?;
    ///     Ok(fframes::svgr!(
    ///         <image href={image.href()} width={image.metadata.width}
    ///                height={image.metadata.height} />
    ///     ))
    /// }
    /// ```
    #[cfg(not(target_arch = "wasm32"))]
    pub fn prores_raw_frame(
        &self,
        frame: &Frame,
        ctx: &FFramesContext<'_, '_>,
    ) -> crate::error::Result<Option<crate::media::ProResRawFrame>> {
        let Some((seconds, loop_start)) = self.request(frame) else {
            return Ok(None);
        };
        let video = ctx.get_video(self.video).ok_or_else(|| {
            crate::error::FFramesError::UserError(format!(
                "Missing ProRes RAW source '{}'",
                self.video
            ))
        })?;
        frame.worker_local_video_decoders.get_prores_raw_at(
            video,
            seconds,
            loop_start,
            self.decoder_key(),
            ctx,
        )
    }

    /// The clip on `frame` of the scene as an image at the size of the video file, for
    /// `<image href={image.href()} ... />` or a shader. `None` when [`Clip::frame`] is.
    pub fn image(&self, frame: &Frame, ctx: &FFramesContext<'_, '_>) -> Option<ImageData<'a>> {
        Some(self.frame(frame, ctx)?.into_image())
    }

    /// [`Clip::image`] decoded at `width` pixels, the height follows the aspect ratio of
    /// the file. A 4K clip shown small (a picture in picture) converts faster this way.
    pub fn image_at_width(
        &self,
        frame: &Frame,
        ctx: &FFramesContext<'_, '_>,
        width: u32,
    ) -> Option<ImageData<'a>> {
        let video_frame = self.frame(frame, ctx)?;
        let height = (f64::from(width) * f64::from(video_frame.height())
            / f64::from(video_frame.width().max(1)))
        .round() as u32;
        video_frame.into_resized_image(&FrameConvertOptions {
            resize: ResizeVideoFrame {
                width: width.max(1),
                height: height.max(1),
            },
        })
    }

    /// Clips that show the same source second on every frame share a decoder, other clips
    /// never do.
    fn decoder_key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.video.hash(&mut hasher);
        self.source.start.to_bits().hash(&mut hasher);
        self.source.end.to_bits().hash(&mut hasher);
        PlaybackSpeed::new(self.speed)
            .thousandths()
            .hash(&mut hasher);
        self.reverse.hash(&mut hasher);
        self.looping.hash(&mut hasher);
        self.at.to_bits().hash(&mut hasher);
        // 0 is the key of `Frame::video_frame_at`
        hasher.finish().max(1)
    }
}
