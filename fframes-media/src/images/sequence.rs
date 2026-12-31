use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

use super::{ImageData, ImageMetadata, PreloadedImageData, decode_image};

/// A snapshot of a finite sequence of developed PNG or JPEG images.
///
/// Reads the encoded files up front, so parallel frame requests and backward
/// seeks do no file I/O. Keep the sequence outside eager media folder imports.
/// Its memory includes **all encoded bytes** and one cached decoded image.
/// Concurrent decodes, renderers and images held by the caller can retain more.
///
/// Use one index per project frame, or map the timeline to indices yourself.
/// A sequence has no implicit frame rate, numbering convention or gap filling.
pub struct ImageSequence {
    id: u64,
    entries: Vec<Entry>,
    last: Mutex<Option<Arc<PreloadedImageData>>>,
}

impl fmt::Debug for ImageSequence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImageSequence")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

struct Entry {
    path: PathBuf,
    bytes: Vec<u8>,
    decoded: Mutex<Weak<PreloadedImageData>>,
}

#[expect(
    clippy::unnecessary_debug_formatting,
    reason = "escape control characters and preserve non-UTF-8 bytes in paths"
)]
fn frame_error(index: usize, path: &Path, kind: io::ErrorKind, message: &str) -> io::Error {
    io::Error::new(
        kind,
        format!("image sequence frame {index} {path:?}: {message}"),
    )
}

impl ImageSequence {
    /// Read exactly the given paths in order, including repeats. Each entry
    /// stores its own encoded bytes. To hold a frame, reuse its index.
    ///
    /// For example, use `(1001..=1007).step_by(2).map(|n| format!("plates/{n:04}.png"))`
    /// to select four images. A missing or unreadable path fails the whole read
    /// with its index, path and original I/O error kind. Decoding is deferred to
    /// [`Self::frame`].
    pub fn read(paths: impl IntoIterator<Item = impl AsRef<Path>>) -> io::Result<Self> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let mut entries = Vec::new();
        for (index, path) in paths.into_iter().enumerate() {
            let path = path.as_ref();
            let bytes = fs::read(path)
                .map_err(|error| frame_error(index, path, error.kind(), &error.to_string()))?;
            entries.push(Entry {
                path: path.to_owned(),
                bytes,
                decoded: Mutex::default(),
            });
        }
        Ok(Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            entries,
            last: Mutex::default(),
        })
    }

    /// Number of paths supplied to [`Self::read`].
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the sequence has no frames.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Decode one zero-based index. Returns `Ok(None)` past the end.
    ///
    /// The image has this frame's dimensions and premultiplied RGBA8 pixels,
    /// including for a 16-bit PNG. [`ImageData::get_container_bytes`] gives
    /// access to the original encoded data. Invalid or unsupported images return
    /// [`io::ErrorKind::InvalidData`] with the index and path, leaving all other
    /// indices in place.
    pub fn frame(&self, index: usize) -> io::Result<Option<ImageData<'_>>> {
        let Some(entry) = self.entries.get(index) else {
            return Ok(None);
        };
        // Workers requesting the same index share its pixels. A decode never
        // holds the lock for a different index or for the sequence-wide cache.
        let mut decoded = entry.decoded.lock().unwrap_or_else(PoisonError::into_inner);
        let image = if let Some(active) = decoded.upgrade() {
            active
        } else {
            let invalid = |message: &str| {
                frame_error(index, &entry.path, io::ErrorKind::InvalidData, message)
            };
            if !matches!(
                image::guess_format(&entry.bytes),
                Ok(image::ImageFormat::Png | image::ImageFormat::Jpeg)
            ) {
                return Err(invalid("expected a PNG or JPEG image"));
            }
            // Equal basenames in different directories and new snapshots of
            // the same file must have distinct renderer cache keys.
            let id = format!("fframes-sequence:{}:{index}", self.id);
            let pixels = Arc::new(
                decode_image(&id, &entry.bytes).map_err(|error| invalid(&format!("{error:?}")))?,
            );
            *decoded = Arc::downgrade(&pixels);
            pixels
        };
        drop(decoded);

        let previous = self
            .last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(Arc::clone(&image));
        drop(previous);
        Ok(Some(ImageData {
            filename: entry
                .path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            metadata: ImageMetadata {
                width: image.width,
                height: image.height,
            },
            image,
            container_bytes: Some(&entry.bytes),
            #[cfg(feature = "exif")]
            exif_data: Arc::default(),
        }))
    }
}
