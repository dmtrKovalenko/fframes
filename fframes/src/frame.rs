use fframes_media::{FFramesSubtitles, FFramesSubtitlesCue};
use std::sync::Arc;
use usvgr::svgtree::SvgAttributeValue;

use crate::{
    FontQuery, Svgr, SyncVideoFrameInput, TextCache, TextOverflow, VisualizeFrameInput,
    WrappedTextStructure, animation, get_visualization,
    text::{BreakLinesOpts, text_fit_impl, text_wrap_impl},
    text_get_width_impl,
    video_data::{FFramesSyncedVideoFrame, SourceKey, VideoDecodersWorker},
};

/// Contains all the temporal information about the current frame and the mutable links to the
/// intermidient caches.
#[derive(Debug, Default, Clone)]
pub struct Frame {
    /// The frame index of the current scene. If rendering a Scene it is relative to the current frame.
    pub index: usize,
    /// The frame index without current scene offset. If rendering within a scene will show the frame index within a whole video. Can be used to get the current video timestamp inside a scene.
    /// If passed as an argument to the `Video` always equals to the `index` value.
    pub global_index: usize,
    /// FPS of the video: `Video::FPS`, or `RenderOptions::override_fps` when it is set.
    pub fps: usize,
    text_cache: Option<TextCache>,
    worker_local_video_decoders: VideoDecodersWorker,
    scene_index: Option<usize>,
}

pub struct AnimateRuntimeInput<'a, TValue: animation::Animatable> {
    /// The second when animation should start.
    /// If you want to animate based on frames then use `frame.animate_runtime(AnimateRuntimeInput { on_second: frame.frame_to_second(10), .. })`
    ///
    /// Before this second the value is `from`. A rotation already has the pivot of `to`.
    pub on_second: f32,
    /// The value to animate from.
    pub from: TValue,
    /// The value to animate to.
    pub to: TValue,
    /// The easing function to use.
    pub animation_runtime: &'a animation::AnimationRuntime,
}

impl Frame {
    pub fn new(index: usize, global_index: usize, fps: usize) -> Self {
        Self {
            index,
            global_index,
            fps,
            text_cache: None,
            worker_local_video_decoders: VideoDecodersWorker::default(),
            scene_index: None,
        }
    }

    /// This is an internal API used by the render to create frames during the rendering phase.
    /// It is not meant for consumer usage and might have breaking changes in any minor release,
    /// but for is required for any extenral rendering backend implementations.
    ///
    /// ! **Use at your own risk** !.
    pub fn __internal_make_for_renderer(
        index: usize,
        global_index: usize,
        fps: usize,
        breaks_lru_cache: Option<TextCache>,
        worker_local_decoders: VideoDecodersWorker,
    ) -> Self {
        Self {
            index,
            global_index,
            fps,
            text_cache: breaks_lru_cache,
            worker_local_video_decoders: worker_local_decoders,
            scene_index: None,
        }
    }

    /// Clones a frame but subtracts offset from the relative index for the resulting frame.
    /// Example: Scene frames are always shifting by the scene start frames.
    pub fn clone_with_scene_offset(frame: &Frame, offset: usize) -> Self {
        Self {
            index: frame.index - offset,
            global_index: frame.global_index,
            fps: frame.fps,
            text_cache: frame.text_cache.clone(),
            worker_local_video_decoders: frame.worker_local_video_decoders.clone(),
            scene_index: None,
        }
    }

    pub(crate) fn for_scene(&self, info: &crate::SceneInfo) -> Self {
        let mut local = Self::clone_with_scene_offset(self, info.start_frame);
        local.scene_index = Some(info.index);
        local
    }

    /// The position of the scene that is being rendered, also when the same scene is on the
    /// timeline more than once. `ctx` is the context passed to
    /// [`Scene::render_frame`](crate::Scene::render_frame) with this frame.
    /// `None` outside of a scene.
    pub fn scene_info<'a>(
        &self,
        ctx: &crate::FFramesContext<'a, '_>,
    ) -> Option<&'a crate::SceneInfo> {
        let (_, info, _) = ctx.scenes?.timeline.get(self.scene_index?)?;
        Some(info)
    }

    /// Borrows the frame into the same one, but removes relative index in favor of global one.
    /// Can be useful for using global-videos API from the scene.
    pub fn into_global(self) -> Self {
        Self {
            index: self.global_index,
            scene_index: None,
            ..self
        }
    }

    /// Returns current frame timestamp in seconds.
    pub fn seconds(&self) -> f32 {
        self.frame_to_second(self.index)
    }

    /// Converts frame index to second.
    pub fn frame_to_second(&self, frame: usize) -> f32 {
        frame as f32 / self.fps as f32
    }

    /// Converts a second value to a frame index within current scene: the frame that
    /// shows this second. `frame.second_to_frame(frame.frame_to_second(i))` is `i`.
    pub fn second_to_frame(&self, second: f32) -> usize {
        crate::time_base::seconds_to_frames(f64::from(second), self.fps)
    }

    /// Samples a precomputed easing with a dynamic start time or endpoints.
    /// Holds the value at progress 1 once the easing finishes.
    ///
    /// ```rust
    /// use fframes::{animation::{AnimationRuntime, Easing}, AnimateRuntimeInput, Frame};
    ///
    /// let frame = Frame::new(0, 0, 60);
    /// let runtime = AnimationRuntime::new(2.0, &Easing::Linear);
    /// let value = frame.animate_runtime(AnimateRuntimeInput {
    ///     on_second: 3.2, from: 1000., to: 2000., animation_runtime: &runtime,
    /// });
    /// assert_eq!(value, 1000.);
    /// ```
    pub fn animate_runtime<TValue: animation::Animatable>(
        &self,
        AnimateRuntimeInput {
            on_second,
            from,
            to,
            animation_runtime,
        }: AnimateRuntimeInput<TValue>,
    ) -> TValue {
        let second = self.seconds();
        let end = animation_runtime.end_near(on_second, second);
        animation_runtime.sample(from, to, on_second, end, second)
    }

    fn animate_impl<T: animation::Animatable + Default>(
        &self,
        animation: &animation::KeyFramesAnimation<T>,
        second: f32,
        local_index: Option<usize>,
    ) -> T {
        let started = animation
            .keyframes
            .partition_point(|k| k.seconds_range.start <= second);
        let Some(keyframe) = animation.keyframes[..started]
            .iter()
            .rev()
            .find(|keyframe| second < keyframe.seconds_range.end)
        else {
            return animation.final_value;
        };
        if let Some(index) = local_index
            && let Some(value) = keyframe.linear_frame(index, self.fps)
        {
            return value;
        }

        keyframe.sample(second)
    }

    /// Samples a timeline at the current scene time. Holds the first `from`
    /// before the animation and the last interpolated endpoint in gaps.
    /// During overlaps, the latest active keyframe takes precedence.
    /// Linear integer moves round the exact position to the nearest pixel,
    /// with ties toward the higher coordinate, when both ends round-trip
    /// through this frame clock (absolute frame numbers below 2²³ at up to
    /// 2²⁴ fps). Other timings and `animate_runtime` use floating-point progress.
    ///
    /// ```rust
    /// use fframes::{Frame, animation::Easing, timeline};
    ///
    /// let animation = timeline!(at 1.0 => 2.0, animate 0.0_f32 => 100.0, Easing::Linear);
    /// assert_eq!(Frame::new(90, 90, 60).animate(&animation), 50.0);
    /// ```
    pub fn animate<T: crate::animation::Animatable + Copy + Default + std::fmt::Debug>(
        &self,
        animation: &animation::KeyFramesAnimation<T>,
    ) -> T {
        self.animate_impl(animation, self.seconds(), Some(self.index))
    }

    /// Repeats a timeline from zero to its latest end, including any initial delay.
    ///
    /// For positions that snap to whole pixels, use an `i32` or `i64` timeline.
    /// An open final spring ends once every later swing is guaranteed to round
    /// to the target integer. One coordinate unit should equal one output pixel.
    /// For subpixel motion use floats or `Transform`. These wait until progress
    /// rounds to exactly one, which can take longer than the visible motion.
    /// Set an explicit `=> end` to control the period. An undamped moving
    /// spring needs an end to repeat.
    ///
    /// ```rust
    /// use fframes::{Frame, animation::Easing, timeline};
    ///
    /// let spring = Easing::Spring { mass: 1.0, stiffness: 2.0, damping: 1.2 };
    /// let slide = timeline!(at 0.0, animate 0_i64 => 1000, spring);
    /// let x = Frame::new(442, 442, 60).animate_loop(&slide);
    /// assert_eq!(x, 1012); // The late bounce is still visible.
    /// assert!(slide.total_duration < 13.0);
    /// ```
    ///
    /// For a loop of exactly `n` frames, set the end to `frame.frame_to_second(n)`.
    /// Adding individual frame durations can round to a different period.
    /// At whole-frame phases, integer positions round as in [`Self::animate`].
    /// At fractional phases they use floating-point progress.
    /// For fractional frames, try integer rates through 120 fps, then
    /// milliseconds, then rates up to 1000 fps. If the first matching group
    /// gives different periods, use the stored seconds exactly.
    ///
    /// ```rust
    /// use fframes::{Frame, animation::Easing, timeline};
    ///
    /// let animation = timeline!(at 0.1 => 0.3, animate 0.0_f32 => 1.0, Easing::Linear);
    /// // Each cycle includes the first 0.1 seconds at zero.
    /// assert_eq!(Frame::new(54, 54, 60).animate_loop(&animation), 0.0);
    /// ```
    pub fn animate_loop<T: crate::animation::Animatable + Copy + Default + std::fmt::Debug>(
        &self,
        animation: &animation::KeyFramesAnimation<T>,
    ) -> T {
        let duration = animation.total_duration;
        if duration <= 0.0 || self.fps == 0 {
            return animation.final_value;
        }
        let (second, index) = self.loop_phase(animation);
        self.animate_impl(animation, second, index)
    }

    // Even a fractional period can return to a whole-frame phase after several cycles.
    fn loop_phase<T: animation::Animatable + Default>(
        &self,
        animation: &animation::KeyFramesAnimation<T>,
    ) -> (f32, Option<usize>) {
        let period = f64::from(animation.total_duration) * self.fps as f64;
        // Reduce the scene index before converting it to seconds. For example,
        // frame 54 at 60 fps starts cycle four of a 0.3 s loop, but 0.9 % 0.3
        // in f32 is almost 0.3.
        let frames = period.round();
        if frames > self.index as f64 {
            return (self.seconds(), Some(self.index));
        }
        let frames = frames as usize;
        if frames > 0 && self.frame_to_second(frames) == animation.total_duration {
            let index = self.index % frames;
            return (self.frame_to_second(index), Some(index));
        }

        // A period may span fractional frames (0.3 s at 24 fps, 1/3 s at 25 fps).
        // Recover the source clock only if the fraction round-trips to our f32.
        if let Some((length, rate)) = animation.fractional_period() {
            let ticks = self.index as u128 * u128::from(rate);
            let phase = ticks % (self.fps as u128 * u128::from(length));
            let index = if phase.is_multiple_of(u128::from(rate)) {
                usize::try_from(phase / u128::from(rate)).ok()
            } else {
                None
            };
            return (
                (phase as f64 / (self.fps as f64 * f64::from(rate))) as f32,
                index,
            );
        }
        let phase = self.index as f64 % period;
        let index = (phase.fract() == 0.0).then_some(phase as usize);
        ((phase / self.fps as f64) as f32, index)
    }

    pub fn visualize_audio_frame(&self, input: VisualizeFrameInput) -> Vec<f32> {
        if input.smooth_level == 0 || self.index < input.smooth_level * 2 + 1 {
            return get_visualization(self.index, self.fps, &input);
        }

        let frames_to_smooth = ((self.index - input.smooth_level)
            ..(self.index + input.smooth_level))
            .map(|i| get_visualization(i, self.fps, &input))
            .collect::<Vec<_>>();

        (0..frames_to_smooth[1].len())
            .map(|frame| {
                frames_to_smooth.iter().map(|arr| arr[frame]).sum::<f32>()
                    / frames_to_smooth.len() as f32
            })
            .collect()
    }

    /// Wraps the text string into the lines according to the provided content area width.
    /// This function is executed in runtime and create idiomatic svg <text> <tspan> text </tspan> </text> structure
    /// ld
    /// ld
    ///
    /// which wraps the text string into the lines.
    ///
    /// It resolves individual character widths from provided font files automatically.
    /// **Important: it won't work with system fonts in the editor, but would work with them in the renderer**.
    ///
    /// Line breaking rules are compatible with CSS line breaking rules with not support for word
    /// break in any form. With the `thai` feature lines also break between Thai words, which
    /// have no spaces between them. Join words that belong together with `U+2060`.
    /// If font can not be resolved returns `None`.
    ///
    /// ```no_run
    /// let font = fframes::FontQuery { family: "DM Sans", size: 26, weight: 400, ..Default::default() };
    /// let options = fframes::BreakLinesOpts {
    ///     font,
    ///     // max width of the text content. Once a line becomes wider it wraps.
    ///     width: 500,
    ///     // position of the text element
    ///     x: 100,
    ///     y: 100,
    ///     align: fframes::TextAlign::Center,
    ///     fill: "#fff",
    ///     ..Default::default()
    /// };
    ///
    /// let wrapped_text = frame.text_break_lines_structure(ctx, "Hello world", options);
    /// ```
    ///
    /// Output of this function can be converted to svgr using `WrappedTextStructure::as_svgr`
    ///
    /// ```no_run
    /// svgr!(
    ///    <g>
    ///        {wrapped_text.as_svgr(options)}
    ///    </g>
    /// )
    /// ```
    pub fn text_break_lines_structure<
        'a,
        X: Into<SvgAttributeValue<'a>> + std::hash::Hash + Default,
        Y: Into<SvgAttributeValue<'a>> + std::hash::Hash + Default,
    >(
        &mut self,
        ctx: &crate::FFramesContext<'a, '_>,
        value: &str,
        opts: BreakLinesOpts<'a, X, Y>,
    ) -> Option<WrappedTextStructure> {
        let font_source = ctx.font_source?;
        let Some(text_cache) = self.text_cache.as_ref() else {
            return text_wrap_impl(opts.hash_with_value(value), value, font_source, opts);
        };

        let hash = opts.hash_with_value(value);
        if let Some(structure) = text_cache.breaks_cache.borrow_mut().get(&hash) {
            return Some(structure.clone());
        }

        // See `text_width`: unresolved fonts are retried on the next frame.
        let structure = text_wrap_impl(hash, value, font_source, opts)?;
        text_cache
            .breaks_cache
            .borrow_mut()
            .put(hash, structure.clone());
        Some(structure)
    }

    /// Wraps the text string into the lines according to the provided content area width.
    /// Outputs the ready to use svgr text element. If font can not be resolved returns `None`.
    ///
    /// It resolves individual character widths from provided font files automatically.
    /// **Important: it won't work with system fonts in the editor, but would work with them in the renderer**.
    ///
    /// ```no_run
    /// svgr!(
    ///   <g>
    ///     {frame.text_break_lines(&ctx, "Hello world", &fframes::BreakLinesOpts {
    ///         // max width of the text content. Once line become wider it wraps.
    ///         width: 500,
    ///         // resolved font family name (check preview media list)
    ///         font_family: "Roboto",
    ///         x: "100",
    ///         y: "100",
    ///         align: fframes::TextAlign::Center,
    ///         ..Default::default()
    ///     })}
    ///   </g>
    /// )
    /// ```
    ///
    /// This method is an alias to `text_break_lines_structure` method with `as_svgr` call.
    /// If you need more control or information about the text structure use
    /// `text_break_lines_structure` method.
    pub fn text_break_lines<
        'a,
        X: Into<SvgAttributeValue<'a>> + std::hash::Hash + Default + Copy,
        Y: Into<SvgAttributeValue<'a>> + std::hash::Hash + Default + Copy,
    >(
        &mut self,
        ctx: &crate::FFramesContext<'a, '_>,
        value: &str,
        opts: BreakLinesOpts<'a, X, Y>,
    ) -> Option<Svgr<'a>> {
        self.text_break_lines_structure(ctx, value, opts)
            .map(|text| text.as_svgr(opts))
    }

    /// Returns the actual text width in pixels of the provided text for a certain font query.
    /// If the font is not resolved returns `None` (make sure that system fonts are not resolvable
    /// in the web preview edtitor).
    pub fn text_width(
        &mut self,
        ctx: &crate::FFramesContext<'_, '_>,
        font_query: FontQuery<'_>,
        value: &str,
    ) -> Option<usize> {
        let font_source = ctx.font_source?;
        let Some(text_cache) = self.text_cache.as_ref() else {
            return text_get_width_impl(font_query, value, font_source);
        };

        let hash = font_query.hash_with_value(value);
        if let Some(width) = text_cache.text_width_cache.borrow_mut().get(&hash) {
            return Some(*width);
        }

        // A font that can not be measured yet (the editor is still loading
        // fonts) must not be remembered, or it never gets measured at all.
        let width = text_get_width_impl(font_query, value, font_source)?;
        text_cache.text_width_cache.borrow_mut().put(hash, width);
        Some(width)
    }

    /// Shortens the text so that it fits into `max_width` pixels, the equivalent of
    /// css `text-overflow`. Text that already fits is returned as is; otherwise the
    /// characters that do not fit are dropped and, depending on `overflow`, the text
    /// ends with an ellipsis (`…`) or a custom marker.
    ///
    /// If the font is not resolved returns `None` (make sure that system fonts are not
    /// resolvable in the web preview editor), so a caller that wants to keep rendering
    /// falls back to the full text:
    ///
    /// ```no_run
    /// let font = fframes::FontQuery { family: "Roboto", size: 26, ..Default::default() };
    /// let title = frame
    ///     .text_fit(&ctx, font, chapter.title, 400, fframes::TextOverflow::Ellipsis)
    ///     .map(std::borrow::Cow::into_owned)
    ///     .unwrap_or_else(|| chapter.title.to_owned());
    /// ```
    pub fn text_fit<'a>(
        &mut self,
        ctx: &crate::FFramesContext<'a, '_>,
        font_query: FontQuery,
        value: &'a str,
        max_width: usize,
        overflow: TextOverflow,
    ) -> Option<std::borrow::Cow<'a, str>> {
        let font_source = ctx.font_source?;
        text_fit_impl(font_query, value, max_width, overflow, font_source)
    }

    /// Returns a phrase that must be rendered by time in this frame.
    /// If there is no phrase to render returns None.
    ///
    /// # Examples
    /// ```no_run
    ///  let frame = fframes::Frame {
    ///     ..Default::default()
    ///  };
    ///
    ///  let phrase = frame.get_subtitle_phrase(&subtitles);
    pub fn get_subtitle_phrase<'a>(
        &self,
        subtitles: &'a impl FFramesSubtitles<'a>,
    ) -> Option<&'a str> {
        let milliseconds = (self.seconds() * 1000.0) as u64;

        let (_, cue) = subtitles.get_cue_by_time(milliseconds)?;
        Some(cue.text())
    }

    /// Returns a cue that must be rendered by the time of the current frame
    /// Legacy lookup includes the cue's ending timestamp.
    /// Besides text cue contains additional metadata like start/end time stamp,
    /// notes and cue settings which can be used to customise text.
    ///
    /// Read more about available data and cue setting at <https://developer.mozilla.org/en-US/docs/Web/API/WebVTT_API>
    pub fn get_subtitle_cue<'a, TSubtitles: FFramesSubtitles<'a>>(
        &self,
        subtitles: &'a TSubtitles,
    ) -> Option<&'a TSubtitles::Cue> {
        let milliseconds = (self.seconds() * 1000.0) as u64;

        subtitles.get_cue_by_time(milliseconds).map(|(_, cue)| cue)
    }

    /// Returns cues whose start is strictly before the current time plus `overlap`.
    ///
    /// ### Params
    /// * `overlap` – value in milliseconds is used to control when the next cue will join the stack,
    ///   For example, 1000ms includes cues starting less than one second ahead.
    pub fn get_cue_stack<'a, TSubtitles: FFramesSubtitles<'a>>(
        &self,
        subtitles: &'a TSubtitles,
        overlap: u64,
    ) -> Vec<&'a TSubtitles::Cue> {
        let milliseconds = (self.seconds() * 1000.0) as u64;

        subtitles.get_cue_stack(milliseconds, overlap)
    }

    /// Returns a synced video frame of the video file media.
    /// If the video file is not found or there is no frame or error during decoding returns None.
    /// Video frame is decoded and timebase (fps) is synced with the target fframe's video frame.
    /// Each frame shows the source frame at `(seconds - start_from) * speed`.
    ///
    /// The browser decodes video through `WebCodecs`. While seeking, the player
    /// can show `input.editor_fallback_image` until the requested frame arrives.
    pub fn get_synced_video_frame<'media>(
        &self,
        ctx: &crate::FFramesContext<'_, 'media>,
        file_name: impl AsRef<str>,
        input: &SyncVideoFrameInput<'media>,
    ) -> Option<Arc<impl FFramesSyncedVideoFrame<'media> + 'media>> {
        let video = ctx.get_video(file_name.as_ref())?;
        let start_from_frame = self.second_to_frame(input.start_from);
        if self.index < start_from_frame {
            return None;
        }

        let offset = self.index - start_from_frame;
        self.worker_local_video_decoders
            .get_synced_frame(video, offset as i64, ctx, input)
            .inspect_err(report_video_error)
            .ok()
            .flatten()
    }

    /// Returns the frame at `seconds` of the video file, wherever it is on the timeline.
    /// This is a seek into the file: `video_frame_at(ctx, "clip.mp4", 19.2, None)` is the
    /// frame at 19.2 s of `clip.mp4` on every frame of the video (a freeze frame). To play
    /// a part of a file, use [`Clip`](crate::Clip).
    ///
    /// Returns `None` if the file is not found, `seconds` is after its last frame, or the
    /// frame fails to decode. The editor samples the source at the requested time and shows
    /// `editor_fallback_image` until the frame is decoded.
    pub fn video_frame_at<'f>(
        &self,
        ctx: &crate::FFramesContext<'_, '_>,
        file_name: &str,
        seconds: f64,
        editor_fallback_image: Option<&'f crate::media::ImageData<'f>>,
    ) -> Option<Arc<impl FFramesSyncedVideoFrame<'f> + use<'f>>> {
        self.video_frame_at_keyed(
            ctx,
            file_name,
            seconds,
            None,
            SourceKey::Forward(0),
            editor_fallback_image,
        )
    }

    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(crate) fn open_video_decoders(&self) -> usize {
        self.worker_local_video_decoders.open_decoders()
    }

    /// `video_frame_at` with the decoder of `key`. Different keys never share a decoder.
    /// With a `loop_start`, seconds past the end of the file wrap to it.
    pub(crate) fn video_frame_at_keyed<'f>(
        &self,
        ctx: &crate::FFramesContext<'_, '_>,
        file_name: &str,
        seconds: f64,
        loop_start: Option<f64>,
        key: SourceKey,
        editor_fallback_image: Option<&'f crate::media::ImageData<'f>>,
    ) -> Option<crate::video_data::SourceFrame<'f>> {
        let video = ctx.get_video(file_name)?;
        self.worker_local_video_decoders
            .get_frame_at_source(video, seconds, loop_start, key, ctx, editor_fallback_image)
            .inspect_err(report_video_error)
            .ok()
            .flatten()
    }
}

fn report_video_error(error: &crate::error::FFramesError) {
    // Every frame of the file is missing, so `inspect` shows it too.
    #[cfg(not(target_arch = "wasm32"))]
    if let crate::error::FFramesError::MediaError(
        crate::media::FFramesMediaError::LibAVVideoDecodingError((
            crate::ffmpeg_sys_fframes::AVERROR_DECODER_NOT_FOUND,
            message,
        )),
    ) = error
    {
        crate::diagnostics::report(crate::diagnostics::Diagnostic::RendererWarning {
            message: message.clone(),
        });
    }
    crate::log::warn!("can not decode a video frame: {error:?}");
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn a_missing_video_decoder_is_a_diagnostic() {
    use crate::diagnostics::{Diagnostic, collect};
    let message = "no decoder for clip.mov".to_owned();
    let error = crate::media::FFramesMediaError::LibAVVideoDecodingError((
        crate::ffmpeg_sys_fframes::AVERROR_DECODER_NOT_FOUND,
        message.clone(),
    ));
    let ((), diagnostics) = collect(|| report_video_error(&error.into()));
    assert_eq!(diagnostics, [Diagnostic::RendererWarning { message }]);
}

#[cfg(test)]
mod scene_offset_tests {
    use super::Frame;

    #[test]
    fn scene_frames_keep_the_global_index() {
        let global = Frame::new(100, 100, 60);
        let scene = Frame::clone_with_scene_offset(&global, 40);
        assert_eq!(scene.index, 60);
        assert_eq!(scene.global_index, 100);
    }
}

#[cfg(test)]
mod second_to_frame_tests {
    use super::Frame;

    #[test]
    fn second_to_frame_round_trips_frame_timestamps() {
        for fps in [24, 25, 30, 60] {
            let probe = Frame::new(0, 0, fps);
            for i in 0..10_000 {
                let sec = probe.frame_to_second(i);
                assert_eq!(
                    probe.second_to_frame(sec),
                    i,
                    "round-trip failed at fps={fps}, frame={i}, sec={sec}"
                );
            }

            // Offset playback timestamps such as `source_start + frame.seconds()`
            // previously truncated `N - 1e-6` down to `N - 1`, causing periodic
            // duplicated frames and 2x jumps.
            for offset in [2.0_f32, 10.0, 120.0] {
                let offset_frames = offset as usize * fps;
                for i in 0..600 {
                    let frame = Frame::new(i, i, fps);
                    assert_eq!(
                        frame.second_to_frame(offset + frame.seconds()),
                        offset_frames + i,
                        "offset round-trip failed at fps={fps}, offset={offset}, frame={i}"
                    );
                }
            }
        }
    }

    #[test]
    fn second_to_frame_handles_decimal_timestamps_and_clamps_negative() {
        let frame_30 = Frame::new(0, 0, 30);
        assert_eq!(frame_30.second_to_frame(2.1), 63);
        assert_eq!(frame_30.second_to_frame(4.2), 126);
        assert_eq!(frame_30.second_to_frame(8.4), 252);
        assert_eq!(frame_30.second_to_frame(-0.5), 0);
        assert_eq!(frame_30.second_to_frame(f32::NAN), 0);

        let frame_60 = Frame::new(0, 0, 60);
        assert_eq!(frame_60.second_to_frame(2.1), 126);
    }
}
