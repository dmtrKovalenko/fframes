use std::borrow::Cow;
use std::sync::Arc;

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

impl<'a> ImageData<'a> {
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

    #[cfg(not(target_arch = "wasm32"))]
    pub fn new_from_bytes(filename: &str, bytes: &'a [u8]) -> crate::Result<Self> {
        let image = decode_image(filename, bytes)?;
        let metadata = ImageMetadata {
            width: image.width,
            height: image.height,
        };

        Ok(Self {
            filename: filename.to_string(),
            metadata,
            #[cfg(not(target_arch = "wasm32"))]
            image: Arc::new(image),
            container_bytes: Some(bytes),
            #[cfg(feature = "exif")]
            exif_data: Arc::new(std::sync::OnceLock::new()),
        })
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
            web_source_data: data.clone(),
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
        use base64::Engine;
        use base64::engine::general_purpose::STANDARD as base64_engine;

        let encoded_str = self.web_source_data.as_str();
        let base64_str = if let Some(index) = encoded_str.find("base64,") {
            &encoded_str[index + 7..] // 7 is the length of "base64,"
        } else {
            encoded_str
        };

        let bytes = base64_engine.decode(base64_str)?;
        Ok(Cow::Owned(bytes))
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

#[cfg(not(target_arch = "wasm32"))]
pub fn decode_image(
    filename: &str,
    data: &[u8],
) -> crate::error::Result<usvgr::PreloadedImageData> {
    let image = image::load_from_memory(data)?;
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
