#![allow(clippy::missing_safety_doc)]
use crate::AudioTimelineSamples;
use crate::MediaProvider;
use crate::ResolvedRenderingTimeline;
use crate::Scenes;
use crate::Video;
use crate::VideoDecodersWorker;
use crate::VideoSize;
use crate::{FFramesContext, ScenesWithAudio, TimeBase};
use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;

use super::EncoderOptions;
use super::FFramesLoggerVariant;
use super::FFramesRenderBackend;
use super::fframes_logger;
use super::renderer_error::FFramesRendererResult;
use super::renderer_font_source::RendererFontSource;

#[derive(Debug, Clone)]
/// All the final render-specific options applies to the final video rendering pipeline
/// including media resolution, logging, rendering backend, and encoding.
pub struct RenderOptions<'a, 'media> {
    /// Native renders refuse to overwrite local videos listed by
    /// [`MediaProvider::get_all_video_data`], even those unused in this range.
    /// The CPU and Skia backends also check scheduled segments in a supplied
    /// temporary directory. For HLS, this includes numbered transport streams
    /// beside each playlist. Use literal HLS paths when videos are registered.
    /// Keep exports and segments outside imported media folders so previous
    /// exports do not become sources.
    ///
    /// This checks local paths and `file:` URLs before writing. For non-UTF-8
    /// inputs it also protects the replacement spelling used by the decoder.
    /// Unlisted sources and concurrent path changes are outside this check.
    pub media: Option<&'media dyn MediaProvider<'media>>,
    pub logger: FFramesLoggerVariant,
    /// Not used by a video without audio and scenes: its output has no audio stream.
    pub audio_encoder_options: EncoderOptions<'a>,
    pub video_encoder_options: EncoderOptions<'a>,
    /// Renders and encodes at this frame rate instead of `Video::FPS`. `Frame::seconds`
    /// follows it, so a 2 s video at `Some(30)` has 60 frames whatever `Video::FPS` is.
    /// Rendering returns an error for 0 and for a rate that does not fit in an `i32`.
    pub override_fps: Option<usize>,
    /// Directory used to store temporary files and artifacts generated for rendering and encoding.
    /// The built-in CPU backend keeps the segments when a directory is supplied.
    /// Otherwise it creates a private directory and removes its segments after a successful export.
    pub tmp_files_directory: Option<&'a PathBuf>,
    /// Scale resolution factor, in svg terms this is basically increases the `viewBox` size,
    /// allowing to scale the video down or up, e.g. if the `WIDTH` and `HEIGHT` of the video
    /// are set to 1920x1080, setting `scale_resolution` to 2.0 will result in the video
    /// being rendered to 3840x2160 (4k) resolution.
    pub scale_resolution: f64,
    /// If `true` locates and loads system font on `MacOS`, Windows and Linux OSes.
    /// It is anyway recommended to provide all the font as either statically and dynamically
    /// linked media.
    ///
    /// Keep in mind if you set it to `true` it might not work on "their" machine.
    pub load_system_fonts: bool,
    /// The default "base" font family that will be used for the text elements without specified
    /// font family.
    ///
    /// @default "Arial"
    pub default_font: &'a str,
    /// The abort signal that can be used to abort the rendering process.
    pub abort_signal: Option<&'media crate::AbortSignal>,
    /// Render only these frames of the video (end exclusive). The output starts at the first
    /// frame of the range and the audio is cut to match. `None` renders the whole video.
    ///
    /// Use `TimelineIndex::resolve_range` to build it from specs like `"Intro"` or `"10s..20s"`.
    pub frame_range: Option<std::ops::Range<usize>>,
    /// Master bus of the audio mix: limiter, master gain and de-click fades.
    pub audio_mix: crate::AudioMixOptions,
}

impl RenderOptions<'_, '_> {
    /// The frame rate to render at: `override_fps`, or `video_fps` when it is `None`.
    pub(crate) fn fps(&self, video_fps: usize) -> FFramesRendererResult<usize> {
        let (fps, source) = match self.override_fps {
            Some(fps) => (fps, "override_fps"),
            None => (video_fps, "Video::FPS"),
        };
        match i32::try_from(fps) {
            Ok(1..) => Ok(fps),
            _ => Err(super::FFramesRendererError::Custom(format!(
                "{source} is {fps}, it must be positive and fit in an i32"
            ))),
        }
    }

    /// The frames that will be rendered for a video of `duration_in_frames`, clamped to it.
    pub fn output_frame_range(&self, duration_in_frames: usize) -> std::ops::Range<usize> {
        match &self.frame_range {
            Some(range) => range.start.min(duration_in_frames)..range.end.min(duration_in_frames),
            None => 0..duration_in_frames,
        }
    }
}

impl Default for RenderOptions<'_, '_> {
    fn default() -> Self {
        Self {
            media: None,
            scale_resolution: 1.0,
            logger: FFramesLoggerVariant::Compact,
            audio_encoder_options: EncoderOptions::default(),
            video_encoder_options: EncoderOptions::default(),
            override_fps: None,
            load_system_fonts: false,
            default_font: "Arial",
            abort_signal: None,
            tmp_files_directory: None,
            frame_range: None,
            audio_mix: crate::AudioMixOptions::default(),
        }
    }
}

#[doc(hidden)]
/// This is a runtime context required for the rendering backend
/// it is not meant to be used by the consumer of fframes, only if you want
/// to implement your custom rendering backend.
///
/// Thus backward compatibility is not guaranteed. Use on your own risk.
pub struct FFramesRendererRuntime<'a> {
    pub time_base: TimeBase,
    pub timeline: ResolvedRenderingTimeline<'a, AudioTimelineSamples>,
    pub font_source: RendererFontSource,
}

impl<'a, 'media: 'a> FFramesRendererRuntime<'a> {
    pub fn new<TVideo: Video>(
        time_base: TimeBase,
        video: &'a TVideo,
        scenes: &Scenes<'a>,
        media: Option<&'media dyn MediaProvider<'media>>,
    ) -> FFramesRendererResult<Self> {
        Self::with_audio_sample_rate(time_base, video, scenes, media, || time_base.sample_rate)
    }

    /// Choose the playback device's sample rate only for projects with audio tracks.
    /// Silent projects keep the supplied time base and never need to open a device.
    pub fn with_audio_sample_rate<TVideo: Video>(
        mut time_base: TimeBase,
        video: &'a TVideo,
        scenes: &Scenes<'a>,
        media: Option<&'media dyn MediaProvider<'media>>,
        audio_sample_rate: impl FnOnce() -> usize,
    ) -> FFramesRendererResult<Self> {
        let scenes = ScenesWithAudio::new(scenes);
        let audio = video.audio();
        let has_tracks =
            |map: &crate::AudioMap<'_>| map.0.as_ref().is_some_and(|tracks| !tracks.is_empty());
        if has_tracks(&audio)
            || scenes
                .0
                .iter()
                .flatten()
                .any(|scene| has_tracks(&scene.audio_map))
        {
            time_base.sample_rate = audio_sample_rate();
        }
        let timeline = Self::resolve_audio_timeline(time_base, video, &scenes, &audio, media)?;

        Ok(Self {
            time_base,
            timeline,
            font_source: RendererFontSource::from_media(media),
        })
    }

    /// Resolve CLI times and scene names without loading fonts and images.
    /// The renderer or player loads those once it starts.
    #[cfg(feature = "cli")]
    pub(super) fn timeline_index<TVideo: Video>(
        video: &'a TVideo,
        options: &RenderOptions<'a, 'media>,
        fps: usize,
    ) -> FFramesRendererResult<crate::TimelineIndex> {
        let timeline = Self::resolve_audio_timeline(
            TimeBase {
                fps,
                sample_rate: options.audio_encoder_options.sample_rate,
            },
            video,
            &ScenesWithAudio::new(&video.define_scenes()),
            &video.audio(),
            options.media,
        )?;
        Ok(crate::TimelineIndex::new(
            fps,
            timeline.duration_in_frames,
            timeline.scenes.as_ref(),
        ))
    }

    fn resolve_audio_timeline<TVideo: Video>(
        time_base: TimeBase,
        video: &'a TVideo,
        scenes: &ScenesWithAudio<'a>,
        audio: &crate::AudioMap<'_>,
        media: Option<&'media dyn MediaProvider<'media>>,
    ) -> FFramesRendererResult<ResolvedRenderingTimeline<'a, AudioTimelineSamples>> {
        Ok(crate::resolve_media_timeline(
            &video.duration(),
            scenes,
            &time_base,
            audio,
            media,
            |file| {
                Err(crate::error::FFramesError::CanNotProcessAudioDuration(
                    file.to_owned(),
                ))
            },
        )?)
    }
}

/// Renders a video with the supplied backend and encoder options.
///
/// A `.gif` path must be new. The CPU and Skia backends export a silent loop with
/// `FFmpeg`'s fixed 256-color palette and composite transparency over black.
/// The timeline still resolves audio-dependent durations. GIF skips audio encoding
/// and ignores video encoder settings.
///
/// Select up to [ten seconds](super::GIF_MAX_SECONDS) with [`RenderOptions::frame_range`].
/// The selection uses [`RenderOptions::override_fps`] or [`Video::FPS`] as usual.
/// GIF samples that timeline at up to [30 FPS](super::GIF_MAX_FPS). Delays round to
/// centiseconds. A tail shorter than 20 ms extends the preceding picture, and a
/// single picture lasts at least 20 ms.
pub fn render<
    'a,
    'media: 'a,
    TBackend: FFramesRenderBackend,
    TVideo: Video + Sync + Sized + Send,
>(
    output: impl AsRef<Path>,
    video: &'a TVideo,
    render_backend: TBackend,
    options: &'a RenderOptions<'a, 'media>,
) -> FFramesRendererResult<()> {
    // Warnings on stderr, unless `fframes::log::init` or the application set the log up.
    crate::log::ensure_init();
    let logger = fframes_logger::make_logger(options.logger.clone());

    let output = PathBuf::from(output.as_ref());
    if let Some(media) = options.media {
        check_video_sources([&output], media)?;
    }
    let scenes = video.define_scenes();

    let FFramesRendererRuntime {
        timeline,
        time_base,
        mut font_source,
    } = FFramesRendererRuntime::new(
        TimeBase {
            fps: options.fps(TVideo::FPS)?,
            sample_rate: options.audio_encoder_options.sample_rate,
        },
        video,
        &scenes,
        options.media,
    )?;

    let mut image_source = HashMap::new();
    if let Some(media) = options.media {
        media.populate_image_source(&mut image_source);
    }

    let usvg_options = usvgr::Options {
        image_data: Some(&image_source),
        font_family: options.default_font.to_string(),
        fast_shapes: render_backend.fast_shapes(),
        ..Default::default()
    };

    if options.load_system_fonts {
        font_source.load_system_fonts();
    }

    let frame_range = options.output_frame_range(timeline.duration_in_frames);
    if frame_range.is_empty() {
        return Err(super::FFramesRendererError::Custom(format!(
            "frame range {:?} is empty or outside the video (0..{})",
            options.frame_range, timeline.duration_in_frames
        )));
    }

    let ctx = FFramesContext {
        time_base,
        mode: crate::FFramesMode::Renderer,
        media_source: options.media,
        duration_in_frames: timeline.duration_in_frames,
        scenes: timeline.scenes.as_ref(),
        font_source: Some(&font_source),
        abort_signal: options.abort_signal,
        current_video_size: VideoSize::new_scaled(
            TVideo::WIDTH,
            TVideo::HEIGHT,
            options.scale_resolution,
        ),
    };

    if output
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
    {
        super::gif::render(
            &output,
            video,
            &render_backend,
            &logger,
            &usvg_options,
            font_source.as_db_ref(),
            &ctx,
            frame_range,
        )?;
    } else {
        logger.init_frames_rendering(frame_range.len())?;
        render_backend.render(
            &output,
            video,
            logger.clone(),
            &usvg_options,
            options,
            font_source.as_db_ref(),
            &timeline,
            &ctx,
        )?;
    }

    for (kind, name) in crate::diagnostics::take_missing_media() {
        logger.warn(&format!(
            "{kind:?} \"{name}\" was requested by render_frame but is not in the media provider"
        ));
    }

    Ok(())
}

/// Renders a single frame into the output image buffer.
/// Prints all the rendering warns and errors for the frame along with the svg file itself.
/// Returns a byte representation specific to the render backend used.
/// For `CpuRenderBackend` it is a RGBA image of the video size.
///
/// Convert the RGBA output to image using `image` crate:
///
/// ```ignore
///    let frame_buffer = fframes_renderer::render_frame(...)?;
///    let img_buffer = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(your_video::WIDTH as u32, your_video::HEIGHT as u32, frame_buffer)?;
///
///    img_buffer.save("output_path.png")?;
/// ```
pub fn render_frame<
    'a,
    'media: 'a,
    TBackend: FFramesRenderBackend,
    TVideo: Video + Sync + Sized + Send,
>(
    frame_index: usize,
    video: &'a TVideo,
    render_backend: TBackend,
    options: &RenderOptions<'a, 'media>,
) -> FFramesRendererResult<Vec<u8>> {
    let scenes = video.define_scenes();

    let FFramesRendererRuntime {
        timeline,
        time_base,
        mut font_source,
    } = FFramesRendererRuntime::new(
        TimeBase {
            fps: options.fps(TVideo::FPS)?,
            sample_rate: options.audio_encoder_options.sample_rate,
        },
        video,
        &scenes,
        options.media,
    )?;

    let mut image_source = HashMap::new();
    if let Some(media) = options.media {
        media.populate_image_source(&mut image_source);
    }

    if options.load_system_fonts {
        font_source.load_system_fonts();
    }

    let ctx = FFramesContext {
        time_base,
        mode: crate::FFramesMode::Renderer,
        media_source: options.media,
        duration_in_frames: timeline.duration_in_frames,
        scenes: timeline.scenes.as_ref(),
        font_source: Some(&font_source),
        abort_signal: None,
        current_video_size: VideoSize::new_scaled(
            TVideo::WIDTH,
            TVideo::HEIGHT,
            options.scale_resolution,
        ),
    };

    let decoders = VideoDecodersWorker::new(1);
    let fast_shapes = render_backend.fast_shapes();
    render_backend.render_frame(
        crate::Frame::__internal_make_for_renderer(
            frame_index,
            frame_index,
            time_base.fps,
            None,
            decoders,
        ),
        video,
        &crate::usvgr::Options {
            image_data: Some(&image_source),
            font_family: options.default_font.to_string(),
            fast_shapes,
            ..Default::default()
        },
        font_source.as_db_ref(),
        ctx,
    )
}

/// Convenient function that can be used by different backend implementation to
/// save the reused about of threads for the rendering process.
/// Allowing to override the default thread count using the `FFRAMES_NUN_THREADS` environment variable.
pub fn get_thread_count() -> usize {
    if let Some(threads) = std::env::var("FFRAMES_NUM_THREADS")
        .ok()
        .and_then(|threads| threads.parse().ok())
    {
        return threads;
    }

    rayon::current_num_threads()
}

pub(super) fn check_video_sources(
    outputs: impl IntoIterator<Item = impl AsRef<Path>>,
    media: &dyn MediaProvider,
) -> FFramesRendererResult<()> {
    let videos = media.get_all_video_data();
    if videos.is_empty() {
        return Ok(());
    }
    // Index the bounded set of planned files. Check each source only once
    // and release any Windows metadata handles before rendering starts.
    let mut destinations = HashMap::new();
    let mut playlists = HashMap::<PathBuf, HashMap<String, OsString>>::new();
    let mut check = |path: &Path| -> FFramesRendererResult<()> {
        if let Some(id) = file_id(path)? {
            destinations.insert(id, path.to_owned());
        }
        Ok(())
    };
    for output in outputs {
        let Some(path) = local_path(output.as_ref()) else {
            continue;
        };
        check(path)?;
        if let Some(stem) = hls_stem(path, "m3u8") {
            // A template can change even the directory in which FFmpeg writes.
            if path.as_os_str().as_encoded_bytes().contains(&b'%') {
                return Err(super::FFramesRendererError::Custom(
                    "Use a literal HLS path without % to protect registered source videos.".into(),
                ));
            }
            check(&path.with_added_extension("tmp"))?;
            let dir = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."));
            playlists
                .entry(dir.to_owned())
                .or_default()
                .insert(stem.to_string_lossy().to_lowercase(), stem.to_owned());
        }
    }

    // FFmpeg writes <playlist stem><number>.ts. The segment count depends
    // on keyframes. Scan each directory once, including links to a source.
    for (dir, stems) in playlists {
        if !dir.try_exists()? {
            continue;
        }
        for entry in std::fs::read_dir(&dir)? {
            let segment = entry?.path();
            let Some(stem) = hls_stem(&segment, "ts") else {
                continue;
            };
            let name = stem.to_string_lossy().to_lowercase();
            for (i, c) in name.char_indices().rev() {
                if !c.is_ascii_digit() {
                    break;
                }
                if c == '0' && i + 1 != name.len() {
                    continue;
                }
                if let Some(stem) = stems.get(&name[..i]) {
                    // Use the muxer's spelling on case-sensitive volumes.
                    let mut file = stem.clone();
                    file.push(&name[i..]);
                    file.push(".ts");
                    check(&dir.join(file))?;
                }
            }
        }
    }
    if destinations.is_empty() {
        return Ok(());
    }
    for (source, name) in videos {
        for id in source_file_ids(&source.path)? {
            if let Some(output) = destinations.get(&id) {
                return Err(super::FFramesRendererError::Custom(format!(
                    "Cannot render to {} because it would overwrite registered source video '{name}' ({}). Keep the output and temporary segments outside your imported media folder.",
                    describe_path(output),
                    describe_path(&source.path)
                )));
            }
        }
    }
    Ok(())
}

fn hls_stem<'a>(path: &'a Path, extension: &str) -> Option<&'a std::ffi::OsStr> {
    if !path.extension()?.eq_ignore_ascii_case(extension) {
        return None;
    }
    path.file_stem()
}

// A replacement character could point the user to a different existing file.
fn describe_path(path: &Path) -> String {
    let bytes = path.as_os_str().as_encoded_bytes();
    path.to_str()
        .map_or_else(|| bytes.escape_ascii().to_string(), str::to_owned)
}

// The video decoder still passes a lossy UTF-8 name to libavformat. Protect
// both that file and the registered one. Outputs use the exact bytes in c_path.
fn source_file_ids(path: &Path) -> FFramesRendererResult<impl Iterator<Item = LocalFileId>> {
    let native = local_file_id(path)?;
    let decoded = match path.to_string_lossy() {
        std::borrow::Cow::Borrowed(_) => None,
        std::borrow::Cow::Owned(name) => local_file_id(Path::new(&name))?,
    };
    Ok([native, decoded].into_iter().flatten())
}

#[cfg(unix)]
type LocalFileId = (u64, u64);
#[cfg(windows)]
type LocalFileId = same_file::Handle;
#[cfg(not(any(unix, windows)))]
type LocalFileId = PathBuf;

fn local_file_id(path: &Path) -> FFramesRendererResult<Option<LocalFileId>> {
    local_path(path).map_or(Ok(None), file_id)
}

fn local_path(path: &Path) -> Option<&Path> {
    // libavformat strips one "file:" prefix, including on non-UTF-8 paths.
    // Skip other protocols but keep Windows drive letters.
    let bytes = path.as_os_str().as_encoded_bytes();
    if let Some(filename) = bytes.strip_prefix(b"file:") {
        // SAFETY: the bytes come from this OsStr and the split is just after an ASCII colon.
        let filename = unsafe { std::ffi::OsStr::from_encoded_bytes_unchecked(filename) };
        return Some(Path::new(filename));
    }
    if let Some(colon) = bytes.iter().position(|&b| b == b':')
        && colon > 1
        && bytes[..colon]
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(b))
    {
        return None;
    }
    Some(path)
}

fn file_id(path: &Path) -> FFramesRendererResult<Option<LocalFileId>> {
    let failed = |error| {
        super::FFramesRendererError::Custom(format!(
            "Cannot check {} for a source video overwrite: {error}",
            describe_path(path)
        ))
    };
    let metadata = match path.metadata() {
        Ok(metadata) => metadata,
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return Ok(None);
        }
        Err(error) => return Err(failed(error)),
    };
    if !metadata.is_file() {
        return Ok(None);
    }

    // Canonical paths alone cannot identify hard links. On Unix use stat
    // without opening the file (an existing output can be write-only).
    #[cfg(unix)]
    let id = {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev(), metadata.ino())
    };
    #[cfg(windows)]
    let id = {
        use std::os::windows::fs::OpenOptionsExt;
        // Request only metadata, even for a write-only destination.
        let file = std::fs::OpenOptions::new()
            .access_mode(0)
            .open(path)
            .map_err(failed)?;
        same_file::Handle::from_file(file).map_err(failed)?
    };
    #[cfg(not(any(unix, windows)))]
    let id = path.canonicalize().map_err(failed)?;
    Ok(Some(id))
}

#[test]
fn the_effective_frame_rate_is_checked() {
    let fps = |override_fps, video_fps| {
        let options = RenderOptions {
            override_fps,
            ..Default::default()
        };
        options.fps(video_fps).ok()
    };
    assert_eq!(fps(None, 30), Some(30));
    assert_eq!(fps(Some(24), 0), Some(24));
    assert_eq!(fps(None, 0), None);
    assert_eq!(fps(Some(i32::MAX as usize + 1), 30), None);
}
