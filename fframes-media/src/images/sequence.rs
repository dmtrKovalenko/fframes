use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use super::{ImageData, ImageMetadata, PreloadedImageData, decode_image};

/// PNG or JPEG files shown one after another, like the frames of a 3D render. The files are
/// read up front and decoded when a frame needs them, so a long sequence takes the memory of
/// its encoded files. Keep them out of the media folder, which decodes every image.
///
/// ```no_run
/// use fframes_media::ImageSequence;
///
/// // once, in the constructor of the video
/// let plates = ImageSequence::read((1..=240).map(|n| format!("plates/{n:04}.png")))?;
/// // in `render_frame`: `<image href={image.href()} .../>`
/// let image = plates.frame(12)?;
/// # std::io::Result::Ok(())
/// ```
pub struct ImageSequence {
    id: u64,
    entries: Vec<Entry>,
    /// Keeps the image requested last, for a frame that is held.
    last: Mutex<Option<Arc<PreloadedImageData>>>,
}

struct Entry {
    path: PathBuf,
    bytes: Vec<u8>,
    decoded: Mutex<Weak<PreloadedImageData>>,
}

impl fmt::Debug for ImageSequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageSequence")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

impl ImageSequence {
    /// Reads the files in the given order. A path can repeat. Fails with the path of the
    /// first file that can't be read.
    pub fn read(paths: impl IntoIterator<Item = impl AsRef<Path>>) -> io::Result<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let entries = paths
            .into_iter()
            .map(|path| {
                let path = path.as_ref();
                let bytes = fs::read(path).map_err(|error| {
                    io::Error::new(error.kind(), format!("{}: {error}", path.display()))
                })?;
                Ok(Entry {
                    path: path.to_owned(),
                    bytes,
                    decoded: Mutex::default(),
                })
            })
            .collect::<io::Result<_>>()?;
        Ok(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            entries,
            last: Mutex::default(),
        })
    }

    /// The number of frames.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The image at `index`, `None` past the end. An invalid image is an error with its path.
    pub fn frame(&self, index: usize) -> io::Result<Option<ImageData<'_>>> {
        let Some(entry) = self.entries.get(index) else {
            return Ok(None);
        };
        // Held while it decodes, so other workers wait for the same pixels.
        let mut decoded = entry.decoded.lock().unwrap_or_else(PoisonError::into_inner);
        let image = if let Some(image) = decoded.upgrade() {
            image
        } else {
            // The renderers cache images by id, file names can repeat.
            let id = format!("fframes-sequence:{}:{index}", self.id);
            let image = decode_image(&id, &entry.bytes).map_err(|error| {
                let message = format!("{}: {error:?}", entry.path.display());
                io::Error::new(io::ErrorKind::InvalidData, message)
            })?;
            let image = Arc::new(image);
            *decoded = Arc::downgrade(&image);
            image
        };
        drop(decoded);
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&image));

        let filename = entry.path.file_name().unwrap_or_default();
        let metadata = ImageMetadata {
            width: image.width,
            height: image.height,
        };
        let mut image =
            ImageData::new_from_raw_data(image, filename.to_string_lossy().into_owned(), metadata);
        image.container_bytes = Some(&entry.bytes);
        Ok(Some(image))
    }
}
