//! An opt-in local copy of one review session. Only submitted notes go on disk.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::{Comment, Review};
use crate::error::{PlayerError, PlayerResult};

pub(super) const STOPPED: &str = "Saving stopped. Check the folder.";

impl Review {
    pub(crate) fn open_archive(&mut self) -> PlayerResult<()> {
        if let Some(path) = std::env::var_os("FFRAMES_REVIEW_DIR") {
            self.archive = Some(Archive::create(Path::new(&path)).map_err(|err| {
                PlayerError::Window(format!(
                    "FFRAMES_REVIEW_DIR needs a new directory in an existing folder. \
                     Cannot create {}: {err}",
                    path.to_string_lossy().escape_debug()
                ))
            })?);
        }
        Ok(())
    }
}

pub(super) struct Archive {
    pub(super) directory: PathBuf,
    log: File,
    pub(super) incomplete: bool,
}

impl Archive {
    fn create(path: &Path) -> io::Result<Self> {
        let directory = std::path::absolute(path)?;
        // A live review's absolute image_path must serialize as a JSON string.
        if directory.to_str().is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a UTF-8 path",
            ));
        }
        let mut options = OpenOptions::new();
        // Never mix sessions (comment IDs restart at 1), follow a final symlink,
        // or replace a previous review.
        #[cfg(unix)]
        {
            fs::DirBuilder::new().mode(0o700).create(&directory)?;
            options.mode(0o600);
        }
        #[cfg(not(unix))]
        fs::create_dir(&directory)?;
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_SHARE_READ lets consumers read the live file, but prevents
            // it being renamed or replaced behind the open handle.
            options.share_mode(1);
        }
        let log = options
            .write(true)
            .create_new(true)
            .open(directory.join("review.jsonl"))
            .inspect_err(|_| {
                let _ = fs::remove_dir(&directory);
            })?;
        Ok(Self {
            directory,
            log,
            incomplete: false,
        })
    }

    // An open file can outlive its directory entry. Check before attaching a
    // PNG so moving the folder mid-session won't silently split the review.
    pub(super) fn check(&self) -> io::Result<()> {
        let visible = self.directory.join("review.jsonl").symlink_metadata()?;
        if self.incomplete || !visible.is_file() {
            return Err(io::Error::other(
                "review.jsonl is unavailable or incomplete",
            ));
        }
        #[cfg(unix)]
        {
            let open = self.log.metadata()?;
            if (open.dev(), open.ino()) != (visible.dev(), visible.ino()) {
                return Err(io::Error::other("review.jsonl was replaced"));
            }
        }
        Ok(())
    }

    pub(super) fn send(
        &mut self,
        note: &mut Comment,
        emit: impl FnOnce(&Comment) -> io::Result<()>,
    ) -> io::Result<()> {
        // Serialize in the same field order as the live stream. Make just the
        // archived path portable, restoring the absolute path before any I/O.
        let absolute = note.image_path.take();
        note.image_path = absolute
            .as_deref()
            .and_then(Path::file_name)
            .map(PathBuf::from);
        let mut row = note.json();
        note.image_path = absolute;
        row.push('\n');
        let checkpoint = self.log.seek(SeekFrom::End(0))?;
        let result = self
            .log
            .write_all(row.as_bytes())
            .and_then(|()| self.log.flush())
            .and_then(|()| emit(note));
        // Sending can fail even after a PNG has been written. Keep a retry from
        // duplicating the comment or leaving a dangling reference to that PNG.
        if let Err(error) = &result
            && let Err(rollback) = self.log.set_len(checkpoint)
        {
            self.incomplete = true;
            return Err(io::Error::other(format!(
                "{error}. Cannot roll back the last review in {}: {rollback}",
                self.directory.to_string_lossy().escape_debug()
            )));
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::review::{Feedback, Mode, OutputFormat};
    use fframes::TimelineIndex;
    use fframes_skia_renderer::skia_safe::{Point, Rect, surfaces};
    use serde_json::Value;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    use winit::event::MouseButton;

    fn session() -> (Review, PathBuf) {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let id = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "fframes-session-{}-{id}-{serial}",
            std::process::id()
        ));
        let mut review = Review::new(Instant::now());
        review.archive = Some(Archive::create(&path).unwrap());
        review.picture = Rect::from_wh(64., 36.);
        (review, path)
    }

    fn draft(review: &mut Review, text: &str) {
        review.begin(
            "example",
            (64, 36),
            12,
            &TimelineIndex::new(30, 90, None),
            Point::new(9., 8.),
        );
        review.commit(text);
    }

    fn attach(review: &mut Review, path: &Path) -> PathBuf {
        let frame = surfaces::raster_n32_premul((64, 36)).unwrap();
        let Mode::Draft(note) = &mut review.mode else {
            unreachable!()
        };
        note.attach(frame, path).unwrap();
        note.image_path.clone().unwrap()
    }

    #[test]
    fn archive_is_private_and_plain_even_with_colored_terminal_output() {
        let (mut review, path) = session();
        review.output = OutputFormat::Terminal { color: true };
        let log = path.join("review.jsonl");
        draft(&mut review, "discard");
        review.close();
        assert_eq!(fs::read(&log).unwrap(), b"");
        let mut terminal = Vec::new();
        draft(&mut review, "first\nsecond");
        review.send(&mut terminal);
        assert!(terminal.contains(&0x1b));
        let entry: Value = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
        assert_eq!(entry["text"], "first\nsecond");
        assert!(entry.get("image_path").is_none());
        assert!(Archive::create(&path).is_err());
        assert!(Archive::create(&log).is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for p in [&path, &log] {
                assert_eq!(fs::metadata(p).unwrap().permissions().mode() & 0o077, 0);
            }
        }
        drop(review);
        fs::remove_file(log).unwrap();
        fs::remove_dir(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_unicode_paths_before_creating_a_directory() {
        use std::os::unix::ffi::OsStrExt;
        let path = std::env::temp_dir().join(std::ffi::OsStr::from_bytes(b"fframes-\xff"));
        assert!(
            matches!(Archive::create(&path), Err(e) if e.kind() == io::ErrorKind::InvalidInput)
        );
    }

    #[test]
    fn failed_rollback_keeps_the_image_for_recovery_and_prevents_resubmission() {
        let (mut review, path) = session();
        let log = path.join("review.jsonl");
        draft(&mut review, "keep");
        let image = attach(&mut review, &path);
        // This handle permits neither a write nor a truncate.
        review.archive.as_mut().unwrap().log = File::open(&log).unwrap();
        let mut output = Vec::new();
        review.send(&mut output);
        assert_eq!(output, b"");
        assert!(review.archive.as_ref().unwrap().incomplete);
        assert!(matches!(
            review.feedback,
            Some((Feedback::Input(STOPPED), _))
        ));
        review.expire_feedback(review.feedback_until().unwrap());
        review.submit(12, None, None);
        assert!(matches!(
            review.feedback,
            Some((Feedback::Input(STOPPED), _))
        ));
        assert!(review.editing());
        assert!(image.is_file());
        assert_eq!(review.sent_count(), 0);
        drop(review);
        fs::remove_file(image).unwrap();
        fs::remove_file(log).unwrap();
        fs::remove_dir(path).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn log_is_readable_but_cannot_be_moved_during_a_session() {
        let (review, path) = session();
        let log = path.join("review.jsonl");
        assert_eq!(fs::read(&log).unwrap(), b"");
        assert!(fs::rename(&log, path.join("moved.jsonl")).is_err());
        drop(review);
        fs::remove_file(log).unwrap();
        fs::remove_dir(path).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn moving_or_replacing_the_log_does_not_silently_lose_notes() {
        let (mut review, path) = session();
        let log = path.join("review.jsonl");
        let moved = path.join("moved.jsonl");
        draft(&mut review, "");
        review.right_press(Point::new(9., 8.), true);
        review.move_to(Some(Point::new(26., 24.)));
        review.release(MouseButton::Right);
        fs::rename(&log, &moved).unwrap();
        review.submit(12, None, None);
        assert!(review.editing());
        assert!(matches!(
            review.feedback,
            Some((Feedback::Input("Not sent. Restore the folder."), _))
        ));
        // A user can switch windows to recover the file before retrying.
        assert_eq!(review.focus_lost(), None);
        fs::write(&log, "other session").unwrap();
        review.submit(12, None, None);
        assert!(review.editing());
        assert_eq!(fs::read_to_string(&log).unwrap(), "other session");
        assert_eq!(fs::read(&moved).unwrap(), b"");
        fs::rename(moved, &log).unwrap();
        review.archive.as_ref().unwrap().check().unwrap();
        let image = attach(&mut review, &path);
        review.send(io::sink());
        assert_eq!(review.sent_count(), 1);
        let row: Value = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
        assert_eq!(row["annotations"].as_array().unwrap().len(), 1);
        drop(review);
        fs::remove_file(image).unwrap();
        fs::remove_file(log).unwrap();
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn late_stdout_failure_rolls_back_the_log_and_keeps_the_draft() {
        struct FlushError(Vec<u8>);
        impl Write for FlushError {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.0.write(bytes)
            }

            fn flush(&mut self) -> io::Result<()> {
                Err(io::ErrorKind::BrokenPipe.into())
            }
        }
        let (mut review, path) = session();
        draft(&mut review, "retry");
        let mut output = FlushError(Vec::new());
        review.send(&mut output);
        // Bytes already handed to an external reader cannot be retracted.
        assert!(output.0.ends_with(b"\n"));
        assert_eq!(review.sent_count(), 0);
        assert_eq!(review.active().unwrap().text, "retry");
        let log = path.join("review.jsonl");
        assert_eq!(fs::read(&log).unwrap(), b"");
        review.send(io::sink());
        assert_eq!(fs::read(&log).unwrap(), output.0);
        drop(review);
        fs::remove_file(log).unwrap();
        fs::remove_dir(path).unwrap();
    }

    #[test]
    fn failed_send_rolls_back_only_the_new_row_and_image_then_allows_retry() {
        let (mut review, path) = session();
        let log = path.join("review.jsonl");
        let mut stream = Vec::new();
        draft(&mut review, "first");
        review.send(&mut stream);
        let first = fs::read(&log).unwrap();
        assert_eq!(first, stream);
        draft(&mut review, "second");
        review.right_press(Point::new(9., 8.), true);
        review.move_to(Some(Point::new(26., 24.)));
        review.release(MouseButton::Right);
        let image = attach(&mut review, &path);
        review.send(&mut [0u8; 0][..]);
        assert!(!image.exists());
        assert!(review.editing());
        assert_eq!(review.sent_count(), 1);
        assert_eq!(fs::read(&log).unwrap(), first);

        let retry = attach(&mut review, &path);
        review.send(&mut stream);
        assert_eq!(stream, review.export().as_bytes());
        let mut expected: Vec<Value> = review
            .export()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(expected[1]["image_path"], retry.to_str().unwrap());
        expected[1]["image_path"] = retry.file_name().unwrap().to_str().unwrap().into();
        let actual: Vec<Value> = fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(actual[1]["id"], 2);
        assert!(
            path.join(actual[1]["image_path"].as_str().unwrap())
                .is_file()
        );
        drop(review);
        fs::remove_file(retry).unwrap();
        fs::remove_file(log).unwrap();
        fs::remove_dir(path).unwrap();
    }
}
