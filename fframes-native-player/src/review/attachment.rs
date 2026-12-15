//! One image per submitted, annotated frame. Paths stay valid after the player exits.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use fframes_skia_renderer::skia_safe::{EncodedImageFormat, Rect, Surface};

use super::Comment;

pub(super) fn directory() -> PathBuf {
    #[cfg(unix)]
    let temp = PathBuf::from("/tmp");
    #[cfg(not(unix))]
    let temp = std::env::temp_dir();
    temp.join("fframes-review")
}

impl Comment {
    pub(super) fn attach(&mut self, mut surface: Surface, dir: &Path) -> io::Result<()> {
        let picture = Rect::from_wh(self.width as f32, self.height as f32);
        self.draw_marks(surface.canvas(), picture, 1., None);
        let png = surface
            .image_snapshot()
            .encode(None, EncodedImageFormat::PNG, None)
            .ok_or_else(|| io::Error::other("cannot encode review PNG"))?;
        self.image_path = Some(save_png(dir, png.as_bytes())?);
        Ok(())
    }
}

fn save_png(dir: &Path, bytes: &[u8]) -> io::Result<PathBuf> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    if let Err(error) = builder.create(dir)
        && (error.kind() != io::ErrorKind::AlreadyExists || !dir.symlink_metadata()?.is_dir())
    {
        return Err(error);
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    for offset in 0..100 {
        let path = dir.join(format!("{}.png", time + offset));
        match options.open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error);
                }
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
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
        note.attach(frame, &directory()).unwrap();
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
        note.attach(frame, &directory()).unwrap();
        let path = note.image_path.clone().unwrap();
        review.send(&mut [0u8; 0][..]);
        assert!(review.editing());
        assert!(!path.exists());
        assert!(review.active().unwrap().image_path.is_none());
    }
}
