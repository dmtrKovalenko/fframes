use crate::markers::{TimelineMarker, normalize_marker_name};
use crate::media::{ImageData, Subtitles};
use crate::{AudioData, FontSource, Frame, MediaProvider, ResolvedScenesTimeline, Svgr, TimeBase};
use fframes_media::VideoMedia;
use std::sync::atomic::AtomicBool;

/// A small cache of nested SVGs, scoped to the editor's registered fonts and images.
#[cfg(all(target_arch = "wasm32", feature = "cpu_renderer"))]
#[doc(hidden)]
#[derive(Debug)]
pub struct EditorSvgCache {
    frames: parking_lot::Mutex<lru::LruCache<(u32, u32, String), ImageData<'static>>>,
    images: parking_lot::Mutex<lru::LruCache<String, std::sync::Arc<usvgr::PreloadedImageData>>>,
}

#[cfg(all(target_arch = "wasm32", feature = "cpu_renderer"))]
impl Default for EditorSvgCache {
    fn default() -> Self {
        let capacity = std::num::NonZeroUsize::new(8).unwrap();
        Self {
            frames: parking_lot::Mutex::new(lru::LruCache::new(capacity)),
            images: parking_lot::Mutex::new(lru::LruCache::new(capacity)),
        }
    }
}

#[derive(Clone, Debug)]
pub enum FFramesMode {
    Editor,
    EditorTimelinePreview,
    Renderer,
}

#[derive(Debug, Clone)]
pub struct VideoSize {
    pub width: usize,
    pub height: usize,
}

impl VideoSize {
    pub fn new_scaled(width: usize, height: usize, scale: f64) -> Self {
        if scale == 1. {
            return Self { width, height };
        }

        // Rounded to even sizes: yuv420 encoders reject odd dimensions.
        let even = |size: usize| (((size as f64 * scale) / 2.).round() as usize * 2).max(2);
        Self {
            width: even(width),
            height: even(height),
        }
    }
}

#[derive(Debug)]
pub struct FFramesContext<'a, 'media: 'a> {
    /// Actual time base base of the video contains the FPS for video and sample rate for audio.
    pub time_base: TimeBase,
    /// The video size might be overridden by the render options.
    /// Use this field to get the most up-to-date video size and scale the SVG using viewbox.
    pub current_video_size: VideoSize,
    /// Total duration of the video in frames.
    pub duration_in_frames: usize,
    /// The execution mode: Editor, `EditorTimelinePreview`, or Renderer.
    pub mode: FFramesMode,
    /// Resolved scenes timeline if provided by the Video implementation
    pub scenes: Option<&'a ResolvedScenesTimeline<'a>>,
    /// Named cue points from [`Video::markers`](crate::Video::markers), resolved to frames.
    pub markers: &'a [TimelineMarker],
    /// Media source can be used to resolve audio, video, images, and any other supported media
    pub media_source: Option<&'media dyn MediaProvider<'media>>,
    pub font_source: Option<&'a (dyn FontSource<'a> + 'a)>,
    pub abort_signal: Option<&'media AbortSignal>,
}

impl<'a, 'media: 'a> FFramesContext<'a, 'media> {
    pub fn get_audio(&self, filename: impl AsRef<str>) -> Option<&'media AudioData<'media>> {
        let filename = filename.as_ref();
        let audio = self.media_source.and_then(|m| m.resolve_audio(filename));
        if audio.is_none() {
            crate::diagnostics::report_missing_media(
                crate::diagnostics::MediaKind::Audio,
                filename,
            );
        }
        audio
    }

    pub fn get_subtitles(&self, filename: impl AsRef<str>) -> Option<&'media Subtitles> {
        let filename = filename.as_ref();
        let subtitles = self
            .media_source
            .and_then(|m| m.resolve_subtitles(filename));
        if subtitles.is_none() {
            crate::diagnostics::report_missing_media(
                crate::diagnostics::MediaKind::Subtitles,
                filename,
            );
        }
        subtitles
    }

    /// The Lottie animation `filename` from the media folder, see [`Frame::play_lottie`].
    #[cfg(feature = "lottie")]
    pub fn get_lottie(&self, filename: impl AsRef<str>) -> Option<&'media crate::Lottie> {
        let filename = filename.as_ref();
        let lottie = self.media_source.and_then(|m| m.resolve_lottie(filename));
        if lottie.is_none() {
            crate::diagnostics::report_missing_media(
                crate::diagnostics::MediaKind::Lottie,
                filename,
            );
        }
        lottie
    }

    pub fn get_image(&self, filename: impl AsRef<str>) -> Option<&'media ImageData<'media>> {
        let filename = filename.as_ref();
        let image = self.media_source.and_then(|m| m.resolve_image(filename));
        if image.is_none() {
            crate::diagnostics::report_missing_media(
                crate::diagnostics::MediaKind::Image,
                filename,
            );
        }
        image
    }

    pub fn get_video(&self, filename: impl AsRef<str>) -> Option<&'media VideoMedia> {
        let filename = filename.as_ref();
        let video = self.media_source.and_then(|m| m.resolve_video(filename));
        if video.is_none() {
            crate::diagnostics::report_missing_media(
                crate::diagnostics::MediaKind::Video,
                filename,
            );
        }
        video
    }

    pub fn render_scenes(&self, global_frame: &Frame) -> Svgr<'a> {
        if let Some(scenes) = self.scenes.as_ref() {
            scenes
                .iter()
                .filter(|&(range, _, _scene)| range.contains(&global_frame.index))
                .map(|(_, info, scene)| scene.render_frame(global_frame.for_scene(info), self))
                .collect::<Svgr>()
        } else {
            Svgr::default()
        }
    }

    /// A named cue point from [`Video::markers`](crate::Video::markers), if one exists.
    /// Matching is case-insensitive and ignores `_`, `-` and spaces (`title-hit` == `TitleHit`).
    pub fn marker(&self, name: &str) -> Option<&'a TimelineMarker> {
        let wanted = normalize_marker_name(name);
        self.markers
            .iter()
            .find(|marker| normalize_marker_name(&marker.name) == wanted)
    }

    /// Renders `svgr` into an image of `width` x `height` pixels with the backend that
    /// renders the video. Use the image as `<image href={image.href()} .../>`, as input to a
    /// Skia shader ([`crate::ShaderUniforms::image`]), or as the texture of a 3D material
    /// (`three_d::Texture::from_image`). The tree is scaled to
    /// fill the image, over a transparent background. So `svgr` is a whole `<svg>` document
    /// with a `width` and a `height`.
    ///
    /// The images nest: an svgr image can show a 3D render that shows another svgr image.
    ///
    /// - The CPU backend and the Skia CPU backend return pixels. The Skia GPU backends
    ///   return pixels or, on a shared Vulkan (`wgpu`) or Metal (`metal-wgpu`) device,
    ///   a texture that shaders on that device can sample in place.
    /// - An svgr tree without `{}` renders once per render and size. Later calls return the
    ///   same image.
    /// - The WASM editor uses the built-in CPU renderer when enabled. Nested
    ///   images need embedded bytes or a data URL. Network URLs cannot be
    ///   fetched synchronously while rendering a texture.
    /// - Returns `None` without a rasterizer or when the tree cannot be converted.
    /// - The native CPU renderer and previewer resolve `<image href={image.href()}>`
    ///   within the frame that builds the SVG. To reuse the image across frames, keep
    ///   the `ImageData` and build the `<image>` each frame, or use `compile-time-svgtree`.
    ///
    /// To show a [`Scene`](crate::Scene) at its own time, render it into an `<svg>`.
    /// `start_frame` is the frame of the video where the scene starts:
    ///
    /// ```rust,ignore
    /// let local = Frame::clone_with_scene_offset(&frame, start_frame);
    /// let screen = ctx.render_svgr(
    ///     svgr!(<svg viewBox="0 0 1920 1080" width="1920" height="1080">
    ///         {self.intro.render_frame(local, ctx)}
    ///     </svg>),
    ///     1024,
    ///     576,
    /// );
    /// ```
    pub fn render_svgr(
        &self,
        svgr: Svgr<'_>,
        width: u32,
        height: u32,
    ) -> Option<ImageData<'static>> {
        #[cfg(not(target_arch = "wasm32"))]
        return crate::svgr_image::render_svgr(svgr, width, height);
        #[cfg(all(target_arch = "wasm32", feature = "cpu_renderer"))]
        {
            let divisor = (crate::media::WEB_IMAGE_DIVISOR.get() / 2).max(1);
            let width = width.div_ceil(divisor);
            let height = height.div_ceil(divisor);
            // WASM has the serialized SVG rather than a static subtree hash.
            // Skip large inline images and never hold a lock while drawing.
            let key = (width, height, svgr.value);
            let cache = self.font_source.and_then(FontSource::editor_svg_cache);
            let frames = cache.filter(|_| key.2.len() <= 128 * 1024);
            if let Some(image) = frames.and_then(|cache| cache.frames.lock().get(&key).cloned()) {
                return Some(image);
            }
            let empty = usvgr::fontdb::Database::new();
            let fonts = self
                .font_source
                .and_then(FontSource::font_db)
                .unwrap_or(&empty);
            let xml = usvgr::roxmltree::Document::parse(&key.2)
                .inspect_err(|e| crate::log::warn!("render_svgr cannot read the tree: {e}"))
                .ok()?;
            let images = self.nested_images(&xml, cache);
            let options = usvgr::Options {
                image_data: Some(&images),
                ..Default::default()
            };
            let tree = usvgr::Tree::from_xmltree(&xml, &options, fonts)
                .inspect_err(|e| crate::log::warn!("render_svgr cannot convert the tree: {e}"))
                .ok()?;
            let mut pixels = svgr::tiny_skia::Pixmap::new(width, height)?;
            let context = svgr::Context::new_from_pixmap_unsafe(&pixels);
            let size = tree.size();
            svgr::render(
                &tree,
                usvgr::Transform::from_scale(
                    width as f32 / size.width(),
                    height as f32 / size.height(),
                ),
                &mut pixels.as_mut(),
                &mut svgr::SvgrCache::none(),
                &svgr::PixmapPool::new(),
                &context,
            );
            let image = ImageData::from_web_png(&pixels.encode_png().ok()?, width, height);
            if let Some(cache) = frames
                && image.web_url.len() <= 1024 * 1024
            {
                cache.frames.lock().put(key, image.clone());
            }
            Some(image)
        }
        #[cfg(all(target_arch = "wasm32", not(feature = "cpu_renderer")))]
        {
            let _ = (svgr, width, height);
            None
        }
    }

    // On wasm svgr is a string. usvgr resolves its image hrefs through this map.
    #[cfg(all(target_arch = "wasm32", feature = "cpu_renderer"))]
    fn nested_images(
        &self,
        xml: &usvgr::roxmltree::Document<'_>,
        cache: Option<&EditorSvgCache>,
    ) -> std::collections::HashMap<String, std::sync::Arc<usvgr::PreloadedImageData>> {
        const MAX_BYTES: usize = 32 * 1024 * 1024;
        let mut images = std::collections::HashMap::new();
        let mut media = None;
        for node in xml.descendants().filter(|node| node.has_tag_name("image")) {
            let Some(href) = node
                .attribute("href")
                .or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href")))
            else {
                continue;
            };
            if images.contains_key(href) {
                continue;
            }
            // The SVG can change every frame while its photographs stay the same.
            if let Some(image) = cache.and_then(|c| c.images.lock().get(href).cloned()) {
                images.insert(href.to_owned(), image);
                continue;
            }
            let bytes = if href.starts_with("data:") || href.starts_with("fframes:asset-") {
                crate::media::web_image_bytes(href).ok()
            } else if let Some(provider) = self.media_source {
                media
                    .get_or_insert_with(|| provider.get_all_image_data())
                    .iter()
                    .find(|(img, name)| img.web_url == href || *name == href)
                    .and_then(|(image, _)| image.get_container_bytes().ok())
            } else {
                None
            };
            let Some(image) = bytes.and_then(|bytes| image::load_from_memory(&bytes).ok()) else {
                crate::log::warn!("render_svgr cannot resolve image {:.80}", href);
                continue;
            };
            let rgba = image.into_rgba8();
            let data = std::sync::Arc::new(usvgr::PreloadedImageData::new(
                href.to_owned(),
                rgba.width(),
                rgba.height(),
                &rgba,
            ));
            if let Some(cache) = cache
                && data.data.len() + href.len() * 2 <= MAX_BYTES
            {
                let mut decoded = cache.images.lock();
                decoded.put(href.to_owned(), std::sync::Arc::clone(&data));
                while decoded
                    .iter()
                    .map(|(key, img)| img.data.len() + key.len() * 2)
                    .sum::<usize>()
                    > MAX_BYTES
                {
                    decoded.pop_lru();
                }
            }
            images.insert(href.to_owned(), data);
        }
        images
    }

    /// Finds the layout of a scene from `define_scenes` by its address. A scene that is used
    /// twice, or zero-sized scenes, can share an address: this gives the first match. For
    /// the scene being rendered use [`Frame::scene_info`].
    pub fn get_scene_info<T: crate::Scene>(&self, scene: &T) -> Option<&crate::SceneInfo> {
        let scenes = self.scenes.as_ref()?;
        scenes.iter().find_map(|(_, info, boxed_scene)| {
            #[allow(clippy::ptr_eq)]
            let pointers_equal = std::ptr::from_ref::<dyn crate::Scene>(*boxed_scene).cast::<T>()
                == std::ptr::from_ref::<T>(scene);

            pointers_equal.then_some(info)
        })
    }
}

/// A signal that can be used to abort the rendering process from the other thread to stop the
/// rendering process or to abort the rendering process inside the rendering without panicking.
///
/// ```no_run
/// let abort_signal = fframes::AbortSignal::new();
/// let signal_clone = Arc::new(abort_signal.clone());
///
/// std::thread::spawn(move || {
///     std::thread::sleep(std::time::Duration::from_secs(3));
///     println!("Aborting rendering...");
///     signal_clone.abort();
/// });
///
/// fframes::render(
///    "out.mp4",
///    YourVideo::new(),
///    fframes::RenderOptions {
///        abort_signal: Some(&abort_signal),
///    }
/// )
/// ```
#[derive(Debug)]
pub struct AbortSignal {
    abort: AtomicBool,
}

impl AbortSignal {
    pub fn new() -> Self {
        Self {
            abort: AtomicBool::new(false),
        }
    }

    pub fn is_aborted(&self) -> bool {
        self.abort.load(std::sync::atomic::Ordering::SeqCst)
    }

    /// If the abort signal was populated at the `fframes::render` level it is possible
    /// to abort the rendering process without panicking the thread
    pub fn abort(&self) {
        self.abort.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Default for AbortSignal {
    fn default() -> Self {
        Self::new()
    }
}
