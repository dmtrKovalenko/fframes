use std::{
    fs, io,
    path::{Path, PathBuf},
};

use same_file::Handle;

use super::FFramesLogger;

/// The caller owns a requested directory. Only a newly created private
/// directory is eligible for cleanup, and only after concatenation succeeds.
#[doc(hidden)]
pub struct SegmentDirectory<'a> {
    path: &'a PathBuf,
    private: Option<Handle>,
}

impl<'a> SegmentDirectory<'a> {
    pub fn new(requested: Option<&'a PathBuf>, temporary: &'a PathBuf) -> io::Result<Self> {
        if let Some(path) = requested {
            if !path.is_dir() {
                fs::create_dir(path)?;
            }
            return Ok(Self {
                path,
                private: None,
            });
        }

        // Require exclusive creation, even in the event of a name collision.
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(temporary)?;
        }
        #[cfg(not(unix))]
        fs::create_dir(temporary)?;
        Ok(Self {
            path: temporary,
            private: Some(Handle::from_path(temporary)?),
        })
    }

    pub fn path(&self) -> &Path {
        self.path
    }

    /// Called only after a successful export. A cleanup error must not turn
    /// a completed video into a failed render. Report any retained directory.
    pub fn finish(self, files: &[PathBuf], logger: &dyn FFramesLogger) -> Option<&'a PathBuf> {
        if let Some(handle) = self.private {
            match remove_segments(self.path, handle, files) {
                Ok(()) => return None,
                Err(err) => logger.warn(&format!(
                    "could not clean up segments in {}: {err}",
                    self.path.display()
                )),
            }
        }
        Some(self.path)
    }
}

fn remove_segments(directory: &Path, handle: Handle, files: &[PathBuf]) -> io::Result<()> {
    let check_directory = || {
        if !directory.symlink_metadata()?.is_dir() || Handle::from_path(directory)? != handle {
            return Err(io::Error::other("segment directory was replaced"));
        }
        Ok(())
    };
    #[cfg(unix)]
    check_directory()?;

    // Only remove immediate children returned by the writer. An unrelated
    // entry makes remove_dir fail and stays available to its owner.
    for file in files {
        if file.parent() != Some(directory) {
            return Err(io::Error::other("segment outside its directory"));
        }
        #[cfg(unix)]
        {
            // Resolve each name against the original directory even if it
            // gets renamed during cleanup.
            use rustix::fs::{AtFlags, unlinkat};
            let name = file
                .file_name()
                .ok_or_else(|| io::Error::other("missing segment name"))?;
            unlinkat(handle.as_file(), name, AtFlags::empty())?;
        }
        #[cfg(not(unix))]
        {
            check_directory()?;
            fs::remove_file(file)?;
        }
    }
    check_directory()?;
    fs::remove_dir(directory)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fframes_logger::SilentLogger;

    fn scratch() -> PathBuf {
        std::env::temp_dir().join(format!("fframes-cleanup-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn cleanup_only_removes_known_segments() {
        let dir = scratch();
        let directory = SegmentDirectory::new(None, &dir).unwrap();
        let segment = dir.join("0000000000.mp4");
        let other = dir.join("other");
        fs::write(&segment, b"temporary").unwrap();
        fs::create_dir(&other).unwrap();
        fs::write(other.join("keep"), b"keep").unwrap();
        assert_eq!(
            directory.finish(std::slice::from_ref(&segment), &SilentLogger),
            Some(&dir)
        );
        assert!(!segment.exists());
        assert_eq!(fs::read(other.join("keep")).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn successful_export_removes_private_segments_and_directory() {
        let dir = scratch();
        let directory = SegmentDirectory::new(None, &dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o077, 0);
        }
        let files = [dir.join("0000000000.mp4"), dir.join("0000000024.mp4")];
        for file in &files {
            fs::write(file, b"temporary").unwrap();
        }
        assert_eq!(directory.finish(&files, &SilentLogger), None);
        assert!(!dir.exists());
    }

    #[test]
    fn caller_keeps_both_new_and_existing_directories() {
        let dir = scratch();
        let temporary = scratch();
        let segment = dir.join("0000000000.mp4");
        for _ in 0..2 {
            let directory = SegmentDirectory::new(Some(&dir), &temporary).unwrap();
            fs::write(&segment, b"keep").unwrap();
            assert_eq!(
                directory.finish(std::slice::from_ref(&segment), &SilentLogger),
                Some(&dir)
            );
            assert_eq!(fs::read(&segment).unwrap(), b"keep");
            assert!(!temporary.exists());
        }
        assert!(SegmentDirectory::new(None, &dir).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn failed_export_keeps_partial_segments() {
        let dir = scratch();
        let directory = SegmentDirectory::new(None, &dir).unwrap();
        let segment = dir.join("0000000000.mp4");
        fs::write(&segment, b"partial").unwrap();
        drop(directory);
        assert_eq!(fs::read(&segment).unwrap(), b"partial");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn foreign_file_is_preserved_and_cleanup_failure_reported() {
        struct Warnings(std::sync::Mutex<Vec<String>>);

        impl FFramesLogger for Warnings {
            fn success(&self, _: &Path, _: Option<&PathBuf>) {}

            fn warn(&self, message: &str) {
                self.0.lock().unwrap().push(message.to_owned());
            }
        }

        let dir = scratch();
        let directory = SegmentDirectory::new(None, &dir).unwrap();
        let file = scratch();
        fs::write(&file, b"keep").unwrap();
        let warnings = Warnings(std::sync::Mutex::default());
        assert_eq!(
            directory.finish(std::slice::from_ref(&file), &warnings),
            Some(&dir)
        );
        let warnings = warnings.0.into_inner().unwrap();
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains(&dir.display().to_string()));
        assert_eq!(fs::read(&file).unwrap(), b"keep");
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn cleanup_refuses_a_replaced_directory() {
        let dir = scratch();
        let directory = SegmentDirectory::new(None, &dir).unwrap();
        let original = scratch();
        fs::rename(&dir, &original).unwrap();
        fs::create_dir(&dir).unwrap();
        let file = dir.join("0000000000.mp4");
        fs::write(&file, b"keep").unwrap();
        assert_eq!(
            directory.finish(std::slice::from_ref(&file), &SilentLogger),
            Some(&dir)
        );
        assert_eq!(fs::read(file).unwrap(), b"keep");
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir(original).unwrap();
    }
}
