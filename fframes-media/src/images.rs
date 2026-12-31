use std::borrow::Cow;
use std::sync::Arc;

#[cfg(not(target_arch = "wasm32"))]
mod sequence;
#[cfg(not(target_arch = "wasm32"))]
pub use sequence::ImageSequence;

#[cfg(not(target_arch = "wasm32"))]
pub use usvgr::PreloadedImageData;

/// A more efficient version of `Cow` that is cheap to clone
#[cfg(target_arch = "wasm32")]
#[derive(Debug, Clone)]
pub enum OwnedSharedString {
    BorrowedStatic(&'static str),
    OwnedShared(Arc<str>),
}

#[cfg(target_arch = "wasm32")]
impl OwnedSharedString {
    pub fn new_owned<T: Into<Arc<str>>>(s: T) -> Self {
        OwnedSharedString::OwnedShared(s.into())
    }

    pub fn as_str(&self) -> &str {
        match self {
            OwnedSharedString::BorrowedStatic(s) => s,
            OwnedSharedString::OwnedShared(s) => s,
        }
    }
}

// Only immutable bytes compiled into this WASM module live here. Nested
// scenes can have their own media structs and even reuse the same filename.
#[cfg(target_arch = "wasm32")]
thread_local! {
    static EMBEDDED_IMAGES: std::cell::RefCell<Vec<&'static [u8]>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Look up an embedded image marker in the module that produced the SVG.
#[cfg(target_arch = "wasm32")]
pub fn embedded_web_image(href: &str) -> Option<&'static [u8]> {
    let index: usize = href.strip_prefix("fframes:asset-")?.parse().ok()?;
    EMBEDDED_IMAGES.with_borrow(|images| images.get(index).copied())
}

#[derive(Debug, Clone)]
pub struct ImageData<'a> {
    pub filename: String,
    pub metadata: ImageMetadata,

    #[cfg(target_arch = "wasm32")]
    /// The URL to the image using the preview
    pub web_url: String,
    /// This could be anything available to be rendered in the web preview
    /// base64, blob, url, etc
    #[cfg(target_arch = "wasm32")]
    web_source_data: OwnedSharedString,
    /// Encoded file bytes for a browser blob URL. Shared by render snapshots.
    #[cfg(target_arch = "wasm32")]
    pub web_bytes: Option<Arc<[u8]>>,
    #[cfg(target_arch = "wasm32")]
    _marker: std::marker::PhantomData<&'a ()>,

    #[cfg(not(target_arch = "wasm32"))]
    pub image: Arc<usvgr::PreloadedImageData>,
    #[allow(dead_code)]
    #[cfg(not(target_arch = "wasm32"))]
    container_bytes: Option<&'a [u8]>,

    #[cfg(feature = "exif")]
    pub exif_data: Arc<std::sync::OnceLock<Option<ExifData>>>,
}

impl ImageData<'_> {
    /// Intern the original file once so each frame only carries a short identifier.
    #[cfg(target_arch = "wasm32")]
    pub fn from_embedded_web_image(
        data: &'static [u8],
        filename: String,
        metadata: ImageMetadata,
    ) -> Self {
        let index = EMBEDDED_IMAGES.with_borrow_mut(|images| {
            if let Some(index) = images.iter().position(|&entry| std::ptr::eq(entry, data)) {
                return index;
            }
            images.push(data);
            images.len() - 1
        });
        let marker = format!("fframes:asset-{index}");
        Self::new_from_web_source(
            OwnedSharedString::new_owned(marker.as_str()),
            marker,
            filename,
            metadata,
        )
    }

    #[cfg(target_arch = "wasm32")]
    pub fn href(&self) -> &str {
        crate::IS_PREVIEW_RENDERING.with(|force_base64| {
            if force_base64.load(std::sync::atomic::Ordering::Relaxed) {
                self.web_source_data.as_str()
            } else {
                &self.web_url
            }
        })
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn href(&self) -> Arc<usvgr::PreloadedImageData> {
        Arc::clone(&self.image)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_from_raw_data(
        data: Arc<usvgr::PreloadedImageData>,
        filename: String,
        metadata: ImageMetadata,
    ) -> Self {
        ImageData {
            filename,
            metadata,
            image: data,
            container_bytes: None,
            #[cfg(feature = "exif")]
            exif_data: Arc::new(std::sync::OnceLock::new()),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<'a> ImageData<'a> {
    pub fn new_from_bytes(filename: &str, bytes: &'a [u8]) -> crate::Result<Self> {
        let image = decode_image(filename, bytes)?;
        let metadata = ImageMetadata {
            width: image.width,
            height: image.height,
        };

        Ok(Self {
            filename: filename.to_string(),
            metadata,
            image: Arc::new(image),
            container_bytes: Some(bytes),
            #[cfg(feature = "exif")]
            exif_data: Arc::new(std::sync::OnceLock::new()),
        })
    }
}

impl ImageData<'_> {
    #[cfg(target_arch = "wasm32")]
    /// Wrap an in-memory PNG for SVG playback and nested texture decoding.
    pub fn from_web_png(png: &[u8], width: u32, height: u32) -> Self {
        use base64::Engine;
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        let url = format!("data:image/png;base64,{encoded}");
        Self::new_from_web_source(
            OwnedSharedString::new_owned(url.as_str()),
            url,
            String::new(),
            ImageMetadata { width, height },
        )
    }

    #[cfg(target_arch = "wasm32")]
    pub fn new_from_web_source(
        data: OwnedSharedString,
        file_url: String,
        filename: String,
        metadata: ImageMetadata,
    ) -> Self {
        ImageData {
            filename,
            metadata,
            web_url: file_url,
            web_source_data: data,
            web_bytes: None,
            #[cfg(feature = "exif")]
            exif_data: Arc::new(std::sync::OnceLock::new()),
            _marker: std::marker::PhantomData,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn get_container_bytes(&self) -> crate::Result<Cow<'_, [u8]>> {
        let Some(container_bytes) = self.container_bytes else {
            return Err(crate::error::FFramesMediaError::MediaDirectoryProvided);
        };

        Ok(Cow::Borrowed(container_bytes))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn get_container_bytes(&self) -> crate::Result<Cow<'_, [u8]>> {
        if let Some(bytes) = &self.web_bytes {
            return Ok(Cow::Borrowed(bytes));
        }
        web_image_bytes(self.web_source_data.as_str())
    }

    /// Parses the EXIF data from the container on request, caches all the data and returns
    /// the requested field if it exists, faster after the first call.
    #[cfg(feature = "exif")]
    pub fn get_exif_data(&self, tag: exif::Tag) -> Option<&exif::Field> {
        let exif_data = self
            .exif_data
            .get_or_init(|| {
                let container_bytes = self.get_container_bytes().ok()?;
                ExifData::parse(container_bytes.as_ref()).ok()
            })
            .as_ref()?;

        exif_data.0.get_field(tag, exif::In::PRIMARY)
    }
}

/// Borrow an embedded file or decode a data URL supplied by a project.
#[cfg(target_arch = "wasm32")]
pub fn web_image_bytes(source: &str) -> crate::Result<Cow<'static, [u8]>> {
    use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};

    if let Some(data) = embedded_web_image(source) {
        return Ok(Cow::Borrowed(data));
    }
    let encoded = source
        .split_once("base64,")
        .map_or(source, |(_, data)| data);
    Ok(Cow::Owned(
        STANDARD_NO_PAD.decode(encoded.trim_end_matches('='))?,
    ))
}

/// An image of premultiplied RGBA pixels, `width * 4` bytes per row. Each image gets a new
/// id, so a cache keyed by the id never returns an old image.
#[cfg(not(target_arch = "wasm32"))]
pub fn rendered_image(width: u32, height: u32, rgba: Vec<u8>) -> ImageData<'static> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_ID: AtomicU64 = AtomicU64::new(0);
    let id = format!("fframes-svgr:{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
    ImageData::new_from_raw_data(
        Arc::new(usvgr::PreloadedImageData {
            data: Cow::Owned(rgba),
            width,
            height,
            id: id.clone(),
        }),
        id,
        ImageMetadata { width, height },
    )
}

/// The pixels of `image`. An image on the GPU (`fframes::wgpu_layer`, a video frame the
/// decoder kept there) is read back, which waits for the GPU. `None` when that fails. Other
/// images are their own pixels.
#[cfg(not(target_arch = "wasm32"))]
pub fn image_pixels(
    image: &Arc<usvgr::PreloadedImageData>,
) -> Option<Arc<usvgr::PreloadedImageData>> {
    #[cfg(feature = "wgpu")]
    if let Some(layer) = crate::wgpu_layer::resolve_wgpu_layer(image) {
        return layer.pixels();
    }
    if let Some(frame) = crate::resolve_gpu_video_frame(image) {
        return frame
            .pixels()
            .inspect_err(|err| crate::log::error!("Video frame conversion failed: {err:?}"))
            .ok();
    }
    Some(Arc::clone(image))
}

/// Decodes an image upright: phones store a portrait photo sideways and put the rotation
/// into the EXIF orientation.
#[cfg(not(target_arch = "wasm32"))]
pub fn decode_image(
    filename: &str,
    data: &[u8],
) -> crate::error::Result<usvgr::PreloadedImageData> {
    use image::ImageDecoder;

    let format = image::guess_format(data)?;
    let mut decoder =
        image::ImageReader::with_format(std::io::Cursor::new(data), format).into_decoder()?;
    // `ImageReader::decode` reserves the pixels too, `from_decoder` does not.
    let mut limits = image::Limits::default();
    limits.reserve(decoder.total_bytes())?;
    decoder.set_limits(limits)?;
    let orientation = decoder.orientation()?;
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let has_alpha = image.color().has_alpha();
    let (width, height) = (image.width(), image.height());
    // A photo has tens of megabytes of pixels: convert and blend them without a copy.
    let mut pixels = image.into_rgba8().into_raw();
    if has_alpha {
        crate::video_decoder::premultiply_alpha(&mut pixels);
    }

    Ok(usvgr::PreloadedImageData {
        id: filename.to_owned(),
        data: Cow::Owned(pixels),
        width,
        height,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ImageMetadata {
    pub width: u32,
    pub height: u32,
}

#[cfg(feature = "exif")]
pub struct ExifData(exif::Exif);

// We always guarantee that the exif data would not have a mutable access if it is initialized
#[cfg(feature = "exif")]
unsafe impl Sync for ExifData {}
#[cfg(feature = "exif")]
unsafe impl Send for ExifData {}

#[cfg(feature = "exif")]
impl std::fmt::Debug for ExifData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExifData")
            .field(
                "fields",
                &self
                    .0
                    .fields()
                    .map(|field| field.display_value().to_string())
                    .collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

#[cfg(feature = "exif")]
impl ExifData {
    pub fn parse(buffer: &[u8]) -> crate::Result<Self> {
        let cursor = std::io::Cursor::new(buffer);
        let mut bufreader = std::io::BufReader::new(cursor);

        let exifreader = exif::Reader::new();
        let exif = exifreader.read_from_container(&mut bufreader)?;

        Ok(ExifData(exif))
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use image::{DynamicImage, ImageFormat};

    #[test]
    fn decoded_pixels_are_premultiplied_rgba_for_every_color_type() {
        let rgba = image::RgbaImage::from_fn(16, 16, |x, y| {
            image::Rgba([x as u8 * 17, 200, y as u8 * 17, (y * 16 + x) as u8])
        });
        let rgba = DynamicImage::ImageRgba8(rgba);
        for source in [
            rgba.to_rgb8().into(),
            rgba.to_luma8().into(),
            rgba.to_luma_alpha8().into(),
            rgba.to_rgb16().into(),
            rgba.to_rgba16().into(),
            rgba,
        ] {
            let source: DynamicImage = source;
            let mut png = std::io::Cursor::new(Vec::new());
            source.write_to(&mut png, ImageFormat::Png).unwrap();

            let decoded = decode_image("image.png", png.get_ref()).unwrap();

            let expected = usvgr::PreloadedImageData::blend_rgba_slice(&source.to_rgba8());
            assert_eq!((decoded.width, decoded.height), (16, 16));
            assert!(*decoded.data == *expected, "{:?}", source.color());
        }
    }
}
