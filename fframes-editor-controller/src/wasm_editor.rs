use std::{
    cell::{OnceCell, RefCell, RefMut},
    pin::Pin,
    rc::Rc,
};

use fframes::{
    AudioTimelineSamples, AudioTimelineUnit, DynamicMediaProvider, FFramesContext, FFramesMode,
    Frame, ResolvedAudioMap, StaticMediaProvider, Video, VideoSize,
};
use wasm_bindgen::prelude::*;

use crate::{video_metadata, wasm_audio, wasm_font_source};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch)]
    fn __fframes_get_video_frame(
        filename: &str,
        pts: f64,
        preview: bool,
    ) -> Result<JsValue, JsValue>;
}

fn resolve_video_frame(filename: &str, pts: f64, preview: bool) -> Option<fframes::VideoFrameData> {
    // A JS exception must not unwind through the editor's `RefCell` borrows.
    let result = __fframes_get_video_frame(filename, pts, preview).ok()?;
    if result.is_null() || result.is_undefined() {
        return None;
    }

    let url = js_sys::Reflect::get(&result, &"url".into())
        .ok()?
        .as_string()?;
    let width = js_sys::Reflect::get(&result, &"width".into())
        .ok()?
        .as_f64()? as u32;
    let height = js_sys::Reflect::get(&result, &"height".into())
        .ok()?
        .as_f64()? as u32;

    let preview_url = js_sys::Reflect::get(&result, &"posterUrl".into())
        .ok()
        .and_then(|v| v.as_string());

    Some(fframes::VideoFrameData {
        url,
        preview_url,
        width,
        height,
    })
}

struct VideoCtx<T: Video> {
    // Drop the borrowed scene references before their pinned owner.
    scenes: Option<fframes::ResolvedScenesTimeline<'static>>,
    markers: Vec<fframes::TimelineMarker>,
    video: Pin<Rc<T>>,
    time_base: Option<fframes::TimeBase>,
    duration_in_frames: usize,
    audio_map: Option<ResolvedAudioMap<AudioTimelineSamples>>,
    missing_audio: Option<String>,
}

pub struct WasmEditor<T: Video, TMedia: StaticMediaProvider<'static> + 'static> {
    video_ctx: RefCell<Rc<VideoCtx<T>>>,
    static_media: &'static TMedia,
    break_lines_cache: fframes::TextCache,
    fonts: RefCell<Rc<wasm_font_source::WasmFontSource>>,
    media_provider: RefCell<Rc<DynamicMediaProvider<'static>>>,
    video_decoders: fframes::VideoDecodersWorker,
    #[cfg(feature = "params")]
    #[doc(hidden)]
    pub parameter_values: RefCell<Option<fframes::params::EditorValues>>,
    shader_draws: RefCell<Vec<fframes::ShaderDraw>>,
}

impl<TVideo: Video, TMedia: StaticMediaProvider<'static> + 'static> WasmEditor<TVideo, TMedia> {
    pub fn new(video: TVideo, static_media: &'static TMedia) -> Self {
        // Image and audio lookups through the context must also see embedded
        // media. Dynamic files added later override these entries by name.
        let media_provider = static_media.get_all_image_data().into_iter().fold(
            fframes::DynamicMediaProvider::default(),
            |provider, (image, name)| provider.with_image(name, image.clone()),
        );
        let media_provider = static_media
            .get_all_audio_data()
            .into_iter()
            .fold(media_provider, |provider, (audio, name)| {
                provider.with_audio(name, audio.clone())
            });
        #[cfg(feature = "lottie")]
        let media_provider = static_media
            .get_all_lottie_data()
            .into_iter()
            .fold(media_provider, |provider, (lottie, name)| {
                provider.with_lottie(name, lottie.clone())
            });
        let media_provider = static_media
            .get_all_subtitle_data()
            .into_iter()
            .fold(media_provider, |provider, (subtitles, name)| {
                provider.with_subtitles(name, subtitles.clone())
            });

        Self::with_media(
            video,
            static_media,
            Rc::new(wasm_font_source::WasmFontSource::new()),
            Rc::new(media_provider),
        )
    }

    /// Each render owns its video, scenes and timeline. Registered media and fonts
    /// stay shared so a live edit cannot change an in-flight render's parameters.
    #[cfg(feature = "params")]
    pub fn fork_video(&self, video: TVideo) -> Self {
        Self::with_media(
            video,
            self.static_media,
            Rc::clone(&self.fonts.borrow()),
            Rc::clone(&self.media_provider.borrow()),
        )
    }

    fn with_media(
        video: TVideo,
        static_media: &'static TMedia,
        fonts: Rc<wasm_font_source::WasmFontSource>,
        media_provider: Rc<DynamicMediaProvider<'static>>,
    ) -> Self {
        Self {
            video_ctx: RefCell::new(Rc::new(VideoCtx {
                scenes: None,
                markers: Vec::new(),
                video: Rc::pin(video),
                duration_in_frames: 0,
                time_base: None,
                audio_map: None,
                missing_audio: None,
            })),
            static_media,
            break_lines_cache: fframes::TextCache::new(20).unwrap(),
            fonts: RefCell::new(fonts),
            media_provider: RefCell::new(media_provider),
            video_decoders: fframes::VideoDecodersWorker::default(),
            #[cfg(feature = "params")]
            parameter_values: RefCell::default(),
            shader_draws: RefCell::default(),
        }
    }

    /// Replace the preview only after resolving the candidate's timeline.
    pub fn replace(
        &self,
        video: TVideo,
    ) -> std::future::Ready<Result<video_metadata::VideoMetadata, JsValue>> {
        std::future::ready(self.replace_at_fps(video, None))
    }

    /// Apply initial parameters and the player's frame rate together, before
    /// the default video has a timeline. Later edits retain the current rate.
    pub fn replace_at_fps(
        &self,
        video: TVideo,
        fps: Option<usize>,
    ) -> Result<video_metadata::VideoMetadata, JsValue> {
        let fps = fps.or_else(|| self.video_ctx.borrow().time_base.map(|tb| tb.fps));
        self.prepare_metadata(fps, Rc::pin(video))
    }

    /// Resolve the timeline from this bridge's registered media. The future is
    /// ready immediately, preserving the async interface of existing bridges.
    pub fn prepare(
        &self,
        fps: Option<usize>,
    ) -> std::future::Ready<Result<video_metadata::VideoMetadata, JsValue>> {
        let video = self.video_ctx.borrow().video.clone();
        std::future::ready(self.prepare_metadata(fps, video))
    }

    fn prepare_metadata(
        &self,
        fps: Option<usize>,
        video: Pin<Rc<TVideo>>,
    ) -> Result<video_metadata::VideoMetadata, JsValue> {
        let tb = fframes::TimeBase {
            fps: fps.unwrap_or(TVideo::FPS),
            sample_rate: 48_000,
        };

        if tb.fps == 0 {
            return Err(JsValue::from_str("Frame rate must be positive"));
        }
        // Web renderers register all dynamic media before prepare(). Resolve against
        // this bridge's own files so two projects can prepare concurrently without
        // importing a UI or asking JavaScript to fetch and decode audio again.
        let media = Rc::clone(&self.media_provider.borrow());
        let duration = video.duration();
        let audio = video.audio();
        let timeline = fframes::ScenesWithAudio::new(&video.define_scenes());
        let missing_audio = OnceCell::new();
        let fframes::ResolvedRenderingTimeline {
            duration_in_frames: duration,
            scenes,
            audio_map,
            markers,
        } = fframes::resolve_media_timeline::<AudioTimelineSamples>(
            &duration,
            &timeline,
            &tb,
            &audio,
            &video.markers(),
            Some(media.as_ref()),
            |file| {
                // Keep preview available and reject incomplete mixes during export.
                missing_audio.get_or_init(|| file.to_owned());
                Ok(0.)
            },
        )
        .map_err(|error| JsValue::from_str(&error.to_string()))?;
        if duration == 0 || duration > i32::MAX as usize {
            return Err(JsValue::from_str(
                "Video duration must fit a positive frame count",
            ));
        }
        // On wasm32 a late track can saturate at the sample limit and disappear
        // from the resolved map. Check the original tracks for overlong projects.
        if duration as u64 * tb.sample_rate as u64 / tb.fps as u64 > usize::MAX as u64
            && audio
                .unstable_flatten_with_scenes(&timeline)
                .0
                .is_some_and(|tracks| !tracks.is_empty())
        {
            return Err(JsValue::from_str(
                "Audio timeline exceeds the browser mixer's sample limit",
            ));
        }

        let video_metadata = video_metadata::VideoMetadata::new::<TVideo>(
            duration as i32,
            tb,
            audio_map.as_ref(),
            scenes.as_ref(),
            markers.clone(),
        );

        // SAFETY: The scenes borrow only the pinned video. They never leave
        // this private context, which owns the video and drops the scenes first.
        let scenes = unsafe {
            std::mem::transmute::<
                Option<fframes::ResolvedScenesTimeline<'_>>,
                Option<fframes::ResolvedScenesTimeline<'static>>,
            >(scenes)
        };
        self.video_ctx.replace(Rc::new(VideoCtx {
            scenes,
            markers,
            video,
            time_base: Some(tb),
            duration_in_frames: duration,
            audio_map,
            missing_audio: missing_audio.into_inner(),
        }));

        Ok(video_metadata)
    }

    fn media_mut(&self) -> RefMut<'_, DynamicMediaProvider<'static>> {
        RefMut::map(self.media_provider.borrow_mut(), Rc::make_mut)
    }

    /// A rendering job and the live player can advance their mixers independently.
    /// A preview can skip files that failed to load. A render must not.
    pub fn create_audio_mixer(
        &self,
        skip_missing: bool,
    ) -> Result<wasm_audio::WebAudioMixer, JsValue> {
        let ctx = Rc::clone(&self.video_ctx.borrow());
        if !skip_missing && let Some(file) = &ctx.missing_audio {
            return Err(JsValue::from_str(&format!("Missing audio: {file}")));
        }
        let tb = ctx
            .time_base
            .ok_or_else(|| JsValue::from_str("Prepare the video before mixing audio"))?;
        let samples = AudioTimelineSamples::from_frames(ctx.duration_in_frames, &tb).as_usize();
        let map = ctx
            .audio_map
            .as_ref()
            .ok_or_else(|| JsValue::from_str("No audio timeline"))?;
        wasm_audio::WebAudioMixer::new(
            Rc::clone(&self.media_provider.borrow()),
            map,
            tb.sample_rate,
            samples,
            skip_missing,
        )
    }

    pub fn add_audio_source(
        &self,
        file: String,
        sample_rate: u32,
        input: Vec<f32>,
        right: Option<Vec<f32>>,
    ) {
        let audio_data = fframes::media::PreloadedAudioData {
            sample_rate,
            samples: input.into(),
            right: right.map(Into::into),
        };
        self.media_mut()
            .audio
            .insert(file, fframes::AudioData::Preloaded(audio_data));
    }

    /// Parse VTT or JSON through the shared subtitle parser and register the owned result.
    pub fn add_subtitles_source(&self, file: String, content: String) -> Result<usize, JsValue> {
        use fframes::media::FFramesSubtitles;

        let parsed_subtitle = fframes::media::CaptionTrack::parse(&content)
            .map_err(|error| JsValue::from_str(&format!("{file}: {error}")))?;
        let phrases_count = parsed_subtitle.cues_count();

        self.media_mut().subtitles.insert(file, parsed_subtitle);

        Ok(phrases_count)
    }

    /// Classify and retain subtitle JSON in one parse. Other JSON returns `None` for Lottie.
    pub fn add_json_subtitles_source(
        &self,
        file: String,
        content: String,
    ) -> Result<Option<usize>, JsValue> {
        let lower_file = file.to_ascii_lowercase();
        let named = lower_file == "subtitles.json"
            || lower_file == "captions.json"
            || lower_file.ends_with(".subtitles.json")
            || lower_file.ends_with(".captions.json");
        let track = match fframes::media::Subtitles::parse_json_document(&content) {
            Ok(track) => track,
            Err(fframes::media::CaptionError::Json(error))
                if !named && (error.is_syntax() || error.is_eof()) =>
            {
                // Match native loading: unrelated malformed JSON can still take
                // the Lottie path, which reports it without aborting media loading.
                return Ok(None);
            }
            Err(error) => return Err(JsValue::from_str(&format!("{file}: {error}"))),
        };
        let Some(track) = track else {
            return Ok(None);
        };
        let count = track.cues().len();
        self.media_mut().subtitles.insert(file, track);
        Ok(Some(count))
    }

    /// Parses a Lottie file of the dynamic media folder and returns its length in seconds.
    /// Returns `None` for an invalid file, or when the `lottie` feature is off.
    pub fn add_lottie_source(&self, file: String, content: String) -> Option<f32> {
        #[cfg(feature = "lottie")]
        {
            let lottie = fframes::Lottie::parse(content)
                .map_err(|error| fframes::log::warn!("{file} is not a Lottie file: {error}"))
                .ok()?;
            let seconds = lottie.seconds();
            self.media_mut().lottie.insert(file, lottie);
            Some(seconds)
        }

        #[cfg(not(feature = "lottie"))]
        {
            let _ = content;
            fframes::log::warn!(
                "{file}: enable the `lottie` feature of fframes-editor-controller to load Lottie files"
            );
            None
        }
    }

    pub fn add_image_source(
        &self,
        file: String,
        url: String,
        width: u32,
        height: u32,
        base64_data: Option<String>,
        bytes: Option<Vec<u8>>,
    ) {
        // An existing href can resolve to different bytes after registration.
        Rc::make_mut(&mut self.fonts.borrow_mut()).svg_cache.take();
        let mut media_provider = self.media_mut();
        let base64_data = fframes::media::OwnedSharedString::new_owned(
            base64_data.unwrap_or_else(|| url.clone()),
        );

        let mut image = fframes::media::ImageData::new_from_web_source(
            base64_data,
            url,
            file.clone(),
            fframes::media::ImageMetadata { width, height },
        );
        image.web_bytes = bytes.map(Into::into);
        media_provider.images.insert(file, image);
    }

    pub fn add_video_source_placeholder(
        &self,
        file: String,
        url: String,
        width: u32,
        height: u32,
        duration: f64,
        ticks_per_second: Option<f64>,
    ) {
        let mut media_provider = self.media_mut();
        let path = std::path::PathBuf::from(url);
        if let Some(previous) = media_provider.videos.remove(&file) {
            // A silent replacement must not inherit the previous movie's PCM.
            // On first registration the caller may have supplied audio first.
            media_provider.audio.remove(&file);
            media_provider.editor_sources.remove(&previous.path);
        }
        media_provider.editor_sources.insert(
            path.clone(),
            fframes::EditorVideoSource {
                duration,
                ticks_per_second: ticks_per_second.filter(|v| v.is_finite() && *v > 0.0),
                resolve: resolve_video_frame,
            },
        );
        let metadata = fframes::media::GeneralVideoFileMetadata {
            width,
            height,
            duration: duration as f32,
            fps: 30.0, // hardcoding for user convenience
        };

        media_provider.videos.insert(
            file,
            fframes::media::VideoMedia {
                metadata: Some(metadata),
                path,
            },
        );
    }

    pub fn render_frame(&self, frame: i64) -> String {
        self.frame(frame, FFramesMode::Renderer, 1)
    }

    pub fn render_player_frame(&self, frame: i64, playing: bool) -> String {
        self.frame(frame, FFramesMode::Editor, if playing { 5 } else { 2 })
    }

    pub fn render_preview_frame(&self, frame: i64) -> String {
        self.frame(frame, FFramesMode::EditorTimelinePreview, 8)
    }

    /// Consume this bridge's shader layers before requesting another frame.
    pub fn take_shader_draws(&self) -> Result<JsValue, JsValue> {
        serde_wasm_bindgen::to_value(&self.shader_draws.take()).map_err(Into::into)
    }

    fn frame(&self, frame: i64, mode: FFramesMode, divisor: u32) -> String {
        // A wasm trap skips destructors. No lock or RefCell borrow may cross
        // the call into a project's render_frame, including on shared fonts.
        let ctx = Rc::clone(&self.video_ctx.borrow());
        let fonts = Rc::clone(&self.fonts.borrow());
        let media = Rc::clone(&self.media_provider.borrow());
        let time_base = ctx
            .time_base
            .expect("TimeBase must be set up before rendering.");

        let previous_divisor = fframes::media::WEB_IMAGE_DIVISOR.replace(divisor);
        let preview = matches!(mode, FFramesMode::EditorTimelinePreview);
        let previous = fframes::media::IS_PREVIEW_RENDERING
            .with(|flag| flag.swap(preview, std::sync::atomic::Ordering::Relaxed));
        let (svg, draws) = fframes::collect_shader_draws(|| {
            ctx.video
                .render_frame(
                    Frame::__internal_make_for_renderer(
                        frame as usize,
                        frame as usize,
                        time_base.fps,
                        Some(self.break_lines_cache.clone()),
                        self.video_decoders.clone(),
                    ),
                    &FFramesContext {
                        duration_in_frames: ctx.duration_in_frames,
                        current_video_size: VideoSize {
                            width: TVideo::WIDTH,
                            height: TVideo::HEIGHT,
                        },
                        mode,
                        time_base,
                        font_source: Some(fonts.as_ref()),
                        scenes: ctx.scenes.as_ref(),
                        markers: &ctx.markers,
                        media_source: Some(media.as_ref()),
                        abort_signal: None,
                    },
                )
                .to_string()
        });
        self.shader_draws.replace(draws);
        fframes::media::WEB_IMAGE_DIVISOR.set(previous_divisor);
        fframes::media::IS_PREVIEW_RENDERING.with(|flag| {
            flag.store(previous, std::sync::atomic::Ordering::Relaxed);
        });
        svg
    }

    pub fn ingest_font(&self, slice: &[u8]) -> JsValue {
        let face_info =
            Rc::make_mut(&mut self.fonts.borrow_mut()).insert_font(slice.to_vec().into(), None);

        serde_wasm_bindgen::to_value(&face_info).unwrap()
    }

    pub fn populate_static_fonts_db_with_static_fonts(&self) {
        let mut fonts = self.fonts.borrow_mut();
        let font_wasm_db = Rc::make_mut(&mut fonts);
        if !font_wasm_db.static_fonts.is_empty() {
            return;
        }

        for (font_data, filename) in self.static_media.get_all_font_data() {
            font_wasm_db.insert_font(std::borrow::Cow::Borrowed(font_data), Some(filename));
        }
    }

    pub fn get_static_font_data_by_index(
        &self,
        index: usize,
    ) -> Option<wasm_font_source::StaticFontFace> {
        let fonts = self.fonts.borrow();
        fonts.static_fonts.get(index).cloned()
    }

    /// Display samples only. The mixer reads the original stereo source.
    pub fn get_static_audio_waveform_by_index(
        &self,
        index: usize,
    ) -> Option<wasm_audio::AudioData> {
        self.static_media
            .get_all_audio_data()
            .get(index)
            .map(|(audio, name)| wasm_audio::AudioData::waveform(audio, name))
    }

    pub fn get_static_audio_data_by_index(&self, index: usize) -> Option<wasm_audio::AudioData> {
        let audios = self.static_media.get_all_audio_data();

        audios
            .get(index)
            .map(|(static_audio, filename)| wasm_audio::AudioData::new(static_audio, filename))
    }
}
