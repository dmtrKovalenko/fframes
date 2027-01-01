//! Skia images backed by `usvgr::PreloadedImageData`.

use std::{cell::OnceCell, sync::Arc};

use fframes::usvgr::PreloadedImageData;
use skia_safe::{AlphaType, ColorType, Data, ISize, Image, ImageInfo, images::raster_from_data};

/// A Skia image that views the pixels of a `PreloadedImageData` without
/// copying them.
///
/// The `Arc` is held alongside the Skia image so the pixels can not be freed
/// (or their address recycled by a new allocation) while the image is
/// cached — a GPU backend may read them as late as the flush that follows
/// the draw.
pub(super) struct SkiaImage {
    _pixels: Arc<PreloadedImageData>,
    image: Image,
    mipmapped: OnceCell<Image>,
}

impl SkiaImage {
    pub(super) fn new(pixels: &Arc<PreloadedImageData>) -> Option<Self> {
        // An unresolved video marker has layout dimensions but no pixels.
        if pixels.data.is_empty() {
            return None;
        }
        let image_info = ImageInfo::new(
            ISize::new(pixels.width as i32, pixels.height as i32),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );

        let image = raster_from_data(
            &image_info,
            // SAFETY: `_pixels` keeps the backing allocation alive for as
            // long as this struct, and `image` never outlives it.
            unsafe { Data::new_bytes(&pixels.data) },
            pixels.width as usize * 4,
        )?;

        Some(Self {
            _pixels: Arc::clone(pixels),
            image,
            mipmapped: OnceCell::new(),
        })
    }

    pub(super) fn image(&self) -> &Image {
        &self.image
    }

    /// The image with mipmaps, built on first use.
    ///
    /// It is a separate Skia image, so it has a texture of its own. When one image is drawn
    /// without mipmaps and then with them, Skia replaces its texture on the GPU by a
    /// mipmapped copy, and that copy can get the pixels of another image.
    pub(super) fn mipmapped(&self) -> &Image {
        self.mipmapped.get_or_init(|| {
            self.image
                .with_default_mipmaps()
                .unwrap_or_else(|| self.image.clone())
        })
    }
}

#[test]
fn an_unrecognized_marker_draws_nothing() {
    let marker = PreloadedImageData::new_blended("unknown".into(), 320, 180, &[]);
    assert!(SkiaImage::new(&Arc::new(marker)).is_none());
}
