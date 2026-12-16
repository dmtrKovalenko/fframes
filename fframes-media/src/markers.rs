//! Markers: images in a frame that stand for something a rendering backend draws itself,
//! for example a shader or a GPU texture. The backend resolves a marker to its value.
//!
//! A marker is a placeholder image with a unique id. A renderer that does not know
//! the marker draws nothing. A cache keyed by the id never returns an old marker.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use crate::{ImageData, ImageMetadata};

static PIXEL: [u8; 4] = [0; 4];

/// The markers of one kind of value: the live ones of the frames in flight, a few dozen at
/// most, each with the image that stands for it.
pub struct Markers<T> {
    prefix: &'static str,
    next: AtomicU64,
    entries: Mutex<Vec<(Weak<usvgr::PreloadedImageData>, Arc<T>)>>,
}

impl<T> Markers<T> {
    pub const fn new(prefix: &'static str) -> Self {
        Self {
            prefix,
            next: AtomicU64::new(0),
            entries: Mutex::new(Vec::new()),
        }
    }

    /// A marker that resolves to `value`. `width` and `height` are what the frame reports
    /// for the image.
    pub fn create(&self, value: T, width: u32, height: u32) -> ImageData<'static> {
        self.register(value, self.image(&PIXEL, 1, 1), width, height)
    }

    /// usvgr infers missing image dimensions from the href itself. Give it the
    /// display size without allocating a full transparent RGBA image per frame.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn create_sized(&self, value: T, width: u32, height: u32) -> ImageData<'static> {
        self.register(value, self.image(&[], width, height), width, height)
    }

    fn register(
        &self,
        value: T,
        image: Arc<usvgr::PreloadedImageData>,
        width: u32,
        height: u32,
    ) -> ImageData<'static> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        // a value lives as long as its image: drop the ones whose frames are done
        entries.retain(|(image, _)| image.strong_count() > 0);
        entries.push((Arc::downgrade(&image), Arc::new(value)));
        Self::image_data(image, width, height)
    }

    /// A marker that resolves to nothing: an image that draws nothing.
    pub fn empty(&self, width: u32, height: u32) -> ImageData<'static> {
        Self::image_data(self.image(&PIXEL, 1, 1), width, height)
    }

    /// The value of `image` if it is one of these markers.
    pub fn resolve(&self, image: &Arc<usvgr::PreloadedImageData>) -> Option<Arc<T>> {
        if !image.id.starts_with(self.prefix) {
            return None;
        }
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .find(|(weak, _)| weak.as_ptr() == Arc::as_ptr(image))
            .map(|(_, value)| Arc::clone(value))
    }

    /// Reclaim entries even when their resources are needed to create the next marker.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prune(&self) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(image, _)| image.strong_count() > 0);
    }

    /// Drops the values for which `keep` is false.
    pub fn retain(&self, keep: impl Fn(&T) -> bool) {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|(_, value)| keep(value));
    }

    fn image(
        &self,
        data: &'static [u8],
        width: u32,
        height: u32,
    ) -> Arc<usvgr::PreloadedImageData> {
        Arc::new(usvgr::PreloadedImageData {
            data: Cow::Borrowed(data),
            width,
            height,
            id: format!(
                "{}{}",
                self.prefix,
                self.next.fetch_add(1, Ordering::Relaxed)
            ),
        })
    }

    fn image_data(
        image: Arc<usvgr::PreloadedImageData>,
        width: u32,
        height: u32,
    ) -> ImageData<'static> {
        let id = image.id.clone();
        ImageData::new_from_raw_data(image, id, ImageMetadata { width, height })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn sized_marker_supplies_intrinsic_dimensions_to_svg_layout() {
        let markers = Markers::new("test:");
        let image = markers.create_sized(7, 320, 180).href();
        assert!(image.data.is_empty());
        let images = std::collections::HashMap::from([("frame".to_owned(), image)]);
        let options = usvgr::Options {
            image_data: Some(&images),
            ..Default::default()
        };
        let tree = usvgr::Tree::from_str(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="320" height="180">
                <image id="w" href="frame" width="160"/>
                <image id="h" href="frame" height="90"/>
                <image id="both" href="frame"/>
            </svg>"#,
            &options,
            &usvgr::fontdb::Database::new(),
        )
        .unwrap();
        for (id, size) in [
            ("w", (160., 90.)),
            ("h", (160., 90.)),
            ("both", (320., 180.)),
        ] {
            let rect = tree.node_by_id(id).unwrap().bounding_box();
            assert_eq!((rect.width(), rect.height()), size);
        }
    }

    #[test]
    fn markers_resolve_while_their_image_lives() {
        static MARKERS: Markers<u32> = Markers::new("test:");
        let marker = MARKERS.create(7, 4, 4);
        let image = marker.href();
        assert!(image.id.starts_with("test:"));
        assert_eq!(MARKERS.resolve(&image).as_deref(), Some(&7));

        let plain = Arc::new(usvgr::PreloadedImageData {
            data: Cow::Owned(vec![255; 4]),
            width: 1,
            height: 1,
            id: "photo.png".to_owned(),
        });
        assert!(MARKERS.resolve(&plain).is_none());

        drop(marker);
        drop(image);
        // the next marker sweeps the dead one
        let _next = MARKERS.create(8, 1, 1);
        assert_eq!(MARKERS.entries.lock().unwrap().len(), 1);
    }
}
