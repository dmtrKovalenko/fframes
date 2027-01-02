//! One image per submitted, annotated frame. Paths stay valid after the player exits.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fframes_skia_renderer::skia_safe::{EncodedImageFormat, Rect, Surface};

use super::{Comment, archive::Archive};

fn directory() -> PathBuf {
    #[cfg(unix)]
    let temp = PathBuf::from("/tmp");
    #[cfg(not(unix))]
    let temp = std::env::temp_dir();
    temp.join("fframes-review")
}

impl Comment {
    pub(super) fn attach(
        &mut self,
        mut surface: Surface,
        archive: Option<&Archive>,
    ) -> io::Result<()> {
        let picture = Rect::from_wh(self.width as f32, self.height as f32);
        self.draw_marks(surface.canvas(), picture, 1., None);
        let png = surface
            .image_snapshot()
            .encode(None, EncodedImageFormat::PNG, None)
            .ok_or_else(|| io::Error::other("cannot encode review PNG"))?;
        // A session folder can move while the frame renders or encodes. Only
        // the default temporary destination may be created on demand.
        let dir = if let Some(archive) = archive {
            archive.check()?;
            archive.directory.clone()
        } else {
            let temp = directory();
            ensure_temp_dir(&temp)?;
            temp
        };
        let (path, file) = save_png(&dir, png.as_bytes(), archive)?;
        self.image_path = Some(path);
        self.pending_image = Some(file);
        Ok(())
    }
}

fn ensure_temp_dir(dir: &Path) -> io::Result<()> {
    #[cfg(unix)]
    let created = fs::DirBuilder::new().mode(0o700).create(dir);
    #[cfg(not(unix))]
    let created = fs::create_dir(dir);
    if let Err(error) = created
        && (error.kind() != io::ErrorKind::AlreadyExists || !dir.symlink_metadata()?.is_dir())
    {
        return Err(error);
    }
    Ok(())
}

// Windows denies replacement while the handle is open. On Unix compare
// the directory entry with the file we created, even when cleaning up.
pub(super) fn check_file(path: &Path, file: &File) -> io::Result<()> {
    let visible = path.symlink_metadata()?;
    let open = file.metadata()?;
    if !visible.is_file() || !open.is_file() {
        return Err(io::Error::other("review file is unavailable"));
    }
    #[cfg(unix)]
    if (open.dev(), open.ino()) != (visible.dev(), visible.ino()) {
        return Err(io::Error::other("review file was replaced"));
    }
    Ok(())
}

pub(super) fn discard(path: &Path, file: File, archive: Option<&Archive>) -> io::Result<()> {
    #[cfg(not(unix))]
    let _ = archive;
    #[cfg(unix)]
    if let Some(archive) = archive {
        return archive.discard_image(path, &file);
    }
    check_file(path, &file)?;
    drop(file);
    fs::remove_file(path)
}

pub(super) fn create_new(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(1);
    }
    options.open(path)
}

fn save_png(dir: &Path, bytes: &[u8], archive: Option<&Archive>) -> io::Result<(PathBuf, File)> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    for offset in 0..100 {
        let name = format!("{}.png", time + offset);
        let path = dir.join(&name);
        let opened = match archive {
            #[cfg(unix)]
            Some(archive) => Archive::create_file(&archive.folder, &name),
            _ => create_new(&path),
        };
        let mut file = match opened {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        };
        if let Err(error) = file.write_all(bytes) {
            let _ = discard(&path, file, archive);
            return Err(error);
        }
        return Ok((path, file));
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "cannot allocate a unique review filename",
    ))
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use fframes::TimelineIndex;
    use fframes_skia_renderer::skia_safe::{Color, Data, Image, Point, surfaces};
    use winit::event::MouseButton;

    use super::*;
    use crate::review::{Mode, Review, view::ACCENT};

    fn marked_review() -> Review {
        let mut review = Review::new(Instant::now());
        review.picture = Rect::from_xywh(10., 20., 80., 45.);
        let start = Point::new(20., 25.);
        review.begin(
            "test",
            (160, 90),
            1,
            &TimelineIndex::new(30, 90, None),
            start,
        );
        review.right_press(start, true);
        review.move_to(Some(Point::new(40., 45.)));
        review.release(MouseButton::Right);
        review.press(Point::new(20., 55.), false);
        review.move_to(Some(Point::new(80., 55.)));
        review.release(MouseButton::Left);
        review
    }

    #[test]
    fn agent_can_open_the_annotated_frame_from_stdout_or_copy_all() {
        let mut review = marked_review();
        let mut frame = surfaces::raster_n32_premul((160, 90)).unwrap();
        frame.canvas().clear(Color::WHITE);
        let Mode::Draft(note) = &mut review.mode else {
            unreachable!()
        };
        note.attach(frame, None).unwrap();
        let mut output = Vec::new();
        review.send(&mut output);
        assert_eq!(output, review.export().as_bytes());
        let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
        assert!(value["annotations"][1].get("points").is_none());
        let path = Path::new(value["image_path"].as_str().unwrap());
        assert!(path.is_absolute() && path.starts_with(directory()));
        assert_eq!(path.extension().unwrap(), "png");
        let png = fs::read(path).unwrap();
        fs::remove_file(path).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let image = Image::from_encoded(Data::new_copy(&png))
            .unwrap()
            .make_raster_image(None, None)
            .unwrap();
        assert_eq!((image.width(), image.height()), (160, 90));
        let pixels = image.peek_pixels().unwrap();
        assert_eq!(pixels.get_color((130, 20)), Color::WHITE);
        assert_ne!(pixels.get_color((30, 20)), Color::WHITE);
        assert_eq!(pixels.get_color((70, 70)), ACCENT);
    }

    #[test]
    fn a_missing_frame_keeps_the_draft_and_failed_stdout_leaves_no_file() {
        let mut review = marked_review();
        review.submit(2, None, None);
        assert!(review.editing());
        assert_eq!(review.sent_count(), 0);
        let Mode::Draft(note) = &mut review.mode else {
            unreachable!()
        };
        let frame = surfaces::raster_n32_premul((160, 90)).unwrap();
        note.attach(frame, None).unwrap();
        let path = note.image_path.clone().unwrap();
        review.send(&mut [0u8; 0][..]);
        assert!(review.editing());
        assert!(!path.exists());
        assert!(review.active().unwrap().image_path.is_none());
    }
}
