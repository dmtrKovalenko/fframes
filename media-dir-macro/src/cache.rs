//! Decoded media on disk.
//!
//! Decoding runs once per file content. The result is written into the build directory and
//! the generated code pulls it in with `include_bytes!`, so a rebuild of the crate neither
//! decodes the media again nor sends the decoded bytes through the token stream.
//!
//! ```text
//! <build directory>/fframes-media/<struct>-<invocation>/<build of the macro>/<file>-<len>-<hash>.rgba
//! ```
//!
//! An entry is only read by the build of the macro that wrote it: other decoders can give
//! other bytes for the same file.

use std::{
    collections::HashSet,
    fs,
    hash::{Hash, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

/// Part of every key. Change it when the layout of the cached files changes.
const FORMAT: &str = concat!("1:", env!("CARGO_PKG_VERSION"));

const TEMPORARY_PREFIX: &str = ".tmp-";
/// What another compiler touched less than this ago can belong to a build that still runs.
const MAYBE_IN_USE: Duration = Duration::from_hours(1);

/// Written into the directory of a build of the macro each time that build uses it.
const USED_MARKER: &str = ".used";
/// `cargo build`, `cargo check` and `cargo clippy` can each compile the macro on its own
/// (other debug info, other wrapper), and all of them can share one directory. The entries
/// of that many builds are kept, those of older builds of the macro are removed.
const KEPT_BUILDS: usize = 3;

#[derive(Debug)]
pub struct MediaCache {
    dir: PathBuf,
    /// The directory below `OUT_DIR`, when the cache is there.
    out_dir_suffix: Option<String>,
    /// The entries of the files this invocation embeds.
    keys: Mutex<HashSet<String>>,
}

/// How generated code names a cached file.
#[derive(Debug)]
pub enum IncludePath {
    /// `concat!(env!("OUT_DIR"), <suffix>)`: the tokens do not depend on the machine.
    OutDir(String),
    Absolute(String),
}

impl MediaCache {
    /// The cache of one macro invocation, or `None` when there is no build directory to
    /// write to. `scope` tells the invocations of a crate apart.
    ///
    /// The directory is `OUT_DIR` if the crate has a build script. Otherwise it is the
    /// directory rustc writes this crate to (`--out-dir`), which Cargo keeps for a
    /// profile and target as well. Below it, each build of the macro has its own directory.
    pub fn locate(label: &str, scope: &impl Hash) -> Option<Self> {
        let mut hasher = std::hash::DefaultHasher::new();
        scope.hash(&mut hasher);
        std::env::var("CARGO_MANIFEST_DIR").ok().hash(&mut hasher);
        std::env::var("CARGO_CRATE_NAME").ok().hash(&mut hasher);
        let mut build = std::hash::DefaultHasher::new();
        decoders().hash(&mut build);
        let scope_dir = format!(
            "fframes-media/{label}-{:016x}/{:016x}",
            hasher.finish(),
            build.finish()
        );

        let (base, out_dir_suffix) = match std::env::var_os("OUT_DIR") {
            Some(out_dir) if out_dir.to_str().is_some() => {
                (PathBuf::from(out_dir), Some(format!("/{scope_dir}")))
            }
            _ => (rustc_out_dir()?, None),
        };
        let dir = base.join(scope_dir);
        fs::create_dir_all(&dir).ok()?;
        // `include_bytes!` gets the path as a string.
        dir.to_str()?;
        fs::write(dir.join(USED_MARKER), []).ok()?;

        Some(Self {
            dir,
            out_dir_suffix,
            keys: Mutex::new(HashSet::new()),
        })
    }

    /// The name of the cache entry for a source file. It changes with the content. The
    /// files of the entry are `<key>.<extension>`, and `prune` keeps them.
    ///
    /// `stem` must not contain a dot.
    pub fn key(&self, stem: &str, kind: &str, options: &impl Hash, source: &[u8]) -> String {
        let mut hasher = std::hash::DefaultHasher::new();
        FORMAT.hash(&mut hasher);
        kind.hash(&mut hasher);
        options.hash(&mut hasher);
        hasher.write(source);
        let key = format!("{stem}-{:x}-{:016x}", source.len(), hasher.finish());
        self.keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(key.clone());
        key
    }

    /// The content of a small file of an entry.
    pub fn read_to_string(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(name)).ok()
    }

    /// Whether the file is there with this size.
    pub fn has(&self, name: &str, len: usize) -> bool {
        fs::metadata(self.dir.join(name))
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == len as u64)
    }

    /// Writes a file of the entry. Another compiler process may write the same file at the
    /// same time, so the content goes to a temporary file that is renamed into place.
    ///
    /// Cargo rebuilds a crate when a file it included is newer than the build. The file
    /// gets the time of the source (`modified`), not the time of this build.
    pub fn write(
        &self,
        name: &str,
        content: &[u8],
        modified: Option<SystemTime>,
    ) -> io::Result<()> {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        // The name tells `prune` the age: the file itself gets the time of the source.
        let temporary = self.dir.join(format!(
            "{TEMPORARY_PREFIX}{}-{}-{}-{name}",
            seconds_since_epoch(),
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        let result = (|| {
            let mut file = fs::File::create(&temporary)?;
            file.write_all(content)?;
            if let Some(modified) = modified {
                file.set_modified(modified)?;
            }
            drop(file);
            fs::rename(&temporary, self.dir.join(name))
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    pub fn include_path(&self, name: &str) -> IncludePath {
        match &self.out_dir_suffix {
            Some(suffix) => IncludePath::OutDir(format!("{suffix}/{name}")),
            None => IncludePath::Absolute(
                self.dir
                    .join(name)
                    .to_str()
                    .expect("the cache directory is UTF-8")
                    .to_owned(),
            ),
        }
    }

    /// Removes the entries of files that changed or are gone, and those of builds of the
    /// macro that are not in use any more.
    ///
    /// Another compiler process can work in this directory at the same time (the library
    /// and its tests share `OUT_DIR`). It embeds the same files, so its entries have the
    /// keys of this invocation and stay, whichever of the two wrote them.
    pub fn prune(&self) {
        self.prune_other_builds();

        let keys = self
            .keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let keep = match name.strip_prefix(TEMPORARY_PREFIX) {
                Some(temporary) => !is_abandoned(temporary),
                None => {
                    name == USED_MARKER
                        || name.split('.').next().is_some_and(|key| keys.contains(key))
                }
            };
            if !keep {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Keeps the `KEPT_BUILDS` directories used last. One that was used a moment ago can
    /// belong to a compiler that is still running, so it stays as well.
    ///
    /// Only a directory with the marker of this cache is removed, whatever else is there.
    fn prune_other_builds(&self) {
        let Some(entries) = self.dir.parent().and_then(|scope| fs::read_dir(scope).ok()) else {
            return;
        };
        let mut others = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| *path != self.dir)
            .filter_map(|path| Some((modified(&path.join(USED_MARKER))?, path)))
            .collect::<Vec<_>>();
        others.sort_unstable_by(|a, b| b.cmp(a));
        for (used, path) in others.into_iter().skip(KEPT_BUILDS - 1) {
            if used.elapsed().is_ok_and(|age| age > MAYBE_IN_USE) {
                let _ = fs::remove_dir_all(path);
            }
        }
    }
}

/// What tells this build of the macro, and so its decoders, from another build.
///
/// The `TypeId` of a type of `fframes-media` follows the versions and features of that crate
/// and of everything below it: Cargo passes them to rustc as the identity of the crate. A path
/// or patched dependency keeps its version when its source changes, so the size and the
/// build time of the library of this macro count as well (not on Windows).
fn decoders() -> &'static (std::any::TypeId, Option<(u64, SystemTime)>) {
    static DECODERS: OnceLock<(std::any::TypeId, Option<(u64, SystemTime)>)> = OnceLock::new();
    DECODERS.get_or_init(|| {
        let library = library_path()
            .and_then(|path| fs::metadata(path).ok())
            .and_then(|metadata| Some((metadata.len(), metadata.modified().ok()?)));
        (
            std::any::TypeId::of::<fframes_media::PreloadedAudioData<'static>>(),
            library,
        )
    })
}

/// The dynamic library of this macro, as the compiler loaded it.
#[cfg(unix)]
fn library_path() -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;

    /// An address inside this library.
    static ANCHOR: u8 = 0;

    let mut info = std::mem::MaybeUninit::<libc::Dl_info>::zeroed();
    // SAFETY: `dladdr` looks the address up and reads nothing behind it. `info` is plain
    // data that the call fills; all zeroes is a valid value of it.
    let info = unsafe {
        if libc::dladdr(std::ptr::from_ref(&ANCHOR).cast(), info.as_mut_ptr()) == 0 {
            return None;
        }
        info.assume_init()
    };
    if info.dli_fname.is_null() {
        return None;
    }
    // SAFETY: the loader owns the name, a C string that lives as long as the library.
    let name = unsafe { std::ffi::CStr::from_ptr(info.dli_fname) };
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(name.to_bytes())))
}

#[cfg(not(unix))]
fn library_path() -> Option<PathBuf> {
    None
}

fn seconds_since_epoch() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Whether a temporary file, named without the prefix, was left by a build that is over.
fn is_abandoned(temporary: &str) -> bool {
    let created = temporary.split('-').next().and_then(|s| s.parse().ok());
    created.is_none_or(|created: u64| {
        seconds_since_epoch().saturating_sub(created) > MAYBE_IN_USE.as_secs()
    })
}

/// The macro runs inside rustc, so the arguments of the process are those of rustc.
fn rustc_out_dir() -> Option<PathBuf> {
    out_dir_argument(std::env::args_os().filter_map(|arg| arg.into_string().ok()))
        .filter(|dir| dir.is_absolute() && dir.is_dir())
}

fn out_dir_argument(mut args: impl Iterator<Item = String>) -> Option<PathBuf> {
    while let Some(arg) = args.next() {
        if arg == "--out-dir" {
            return args.next().map(PathBuf::from);
        }
        if let Some(dir) = arg.strip_prefix("--out-dir=") {
            return Some(PathBuf::from(dir));
        }
    }
    None
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cache_in(dir: &Path) -> MediaCache {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join(USED_MARKER), []).unwrap();
        MediaCache {
            dir: dir.to_owned(),
            out_dir_suffix: None,
            keys: Mutex::new(HashSet::new()),
        }
    }

    /// A directory for one cache. `prune` looks at the directories next to it, so it has
    /// a parent of its own.
    fn temporary_dir(name: &str) -> PathBuf {
        let parent = std::env::temp_dir().join(format!(
            "fframes-media-cache-test-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&parent);
        parent.join("cache")
    }

    fn remove_temporary_dir(dir: &Path) {
        fs::remove_dir_all(dir.parent().unwrap()).unwrap();
    }

    #[test]
    fn key_follows_content_and_options() {
        let dir = temporary_dir("key");
        let cache = cache_in(&dir);
        let key = cache.key("a_png", "image", &(), b"pixels");
        assert_eq!(key, cache.key("a_png", "image", &(), b"pixels"));
        assert_ne!(key, cache.key("a_png", "image", &(), b"pixelz"));
        assert_ne!(key, cache.key("a_png", "audio", &(), b"pixels"));
        assert_ne!(
            cache.key("a_mp3", "audio", &false, b"samples"),
            cache.key("a_mp3", "audio", &true, b"samples")
        );
        remove_temporary_dir(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn finds_its_own_library() {
        // In a test the code is in the test executable.
        let path = library_path().expect("the loader knows the image of this code");
        assert!(path.is_file(), "{}", path.display());
        assert!(decoders().1.is_some());
    }

    #[test]
    fn prune_keeps_the_builds_used_last() {
        let scope = temporary_dir("builds");
        let long_ago = |hours: u64| SystemTime::now() - Duration::from_hours(hours);
        let build = |name: &str, used: SystemTime| {
            let cache = cache_in(&scope.join(name));
            cache.write("a.rgba", &[0], None).unwrap();
            fs::File::options()
                .write(true)
                .open(scope.join(name).join(USED_MARKER))
                .unwrap()
                .set_modified(used)
                .unwrap();
            cache
        };
        build("oldest", long_ago(30));
        build("old", long_ago(20));
        build("older", long_ago(25));
        // Not one of the last used, but too fresh to be sure that nothing reads it.
        build("running", SystemTime::now());
        let current = build("current", SystemTime::now());
        fs::write(scope.join("file"), [0]).unwrap();
        // Not a directory of this cache.
        fs::create_dir(scope.join("foreign")).unwrap();

        current.prune();

        let mut left = fs::read_dir(&scope)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        left.sort();
        assert_eq!(left, ["current", "file", "foreign", "old", "running"]);
        remove_temporary_dir(&scope);
    }

    #[test]
    fn written_files_are_found_with_their_size_and_time() {
        let dir = temporary_dir("write");
        let cache = cache_in(&dir);
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000);

        cache
            .write("a.rgba", &[1, 2, 3, 4], Some(modified))
            .unwrap();

        assert!(cache.has("a.rgba", 4));
        assert!(!cache.has("a.rgba", 8));
        assert!(!cache.has("b.rgba", 4));
        assert_eq!(super::modified(&dir.join("a.rgba")), Some(modified));
        remove_temporary_dir(&dir);
    }

    #[test]
    fn prune_keeps_the_entries_of_the_invocation_and_running_writes() {
        let dir = temporary_dir("prune");
        let cache = cache_in(&dir);
        let now = seconds_since_epoch();
        let running = format!("{TEMPORARY_PREFIX}{now}-1-0-other.rgba");
        let abandoned = format!("{TEMPORARY_PREFIX}{}-1-0-other.rgba", now - 7200);
        fs::write(dir.join("old-1-00.rgba"), [0]).unwrap();
        fs::write(dir.join("old-1-00.meta"), "1 1").unwrap();
        fs::write(dir.join(&running), [0]).unwrap();
        fs::write(dir.join(&abandoned), [0]).unwrap();

        let key = cache.key("new", "image", &(), b"source");
        // Written by another process: the same file has the same key there.
        fs::write(dir.join(format!("{key}.meta")), "1 1").unwrap();
        cache.write(&format!("{key}.rgba"), &[0], None).unwrap();
        cache.write(&format!("{key}.left.f32"), &[0], None).unwrap();
        cache.prune();

        let mut left = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>();
        left.sort();
        let mut expected = vec![
            running,
            USED_MARKER.to_owned(),
            format!("{key}.left.f32"),
            format!("{key}.meta"),
            format!("{key}.rgba"),
        ];
        expected.sort();
        assert_eq!(left, expected);
        remove_temporary_dir(&dir);
    }

    /// Compiler processes that embed the same files in one directory, as the library and
    /// the test build of a crate do with `OUT_DIR`.
    #[test]
    fn concurrent_invocations_keep_the_entries_of_each_other() {
        let dir = temporary_dir("concurrent");
        // The time of a source file is far in the past.
        let modified = SystemTime::now() - Duration::from_hours(5);
        let failed_writes = AtomicUsize::new(0);
        let missing = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for round in 0..100 {
                        let cache = cache_in(&dir);
                        let names = (0..8)
                            .map(|i| {
                                let key = cache.key(&format!("file{i}"), "image", &(), b"source");
                                format!("{key}.rgba")
                            })
                            .collect::<Vec<_>>();
                        for name in &names {
                            if (round % 3 == 0 || !cache.has(name, 4096))
                                && cache.write(name, &[7; 4096], Some(modified)).is_err()
                            {
                                failed_writes.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                        cache.prune();
                        // The compiler reads the files after the macro returned.
                        for name in &names {
                            if !cache.has(name, 4096) {
                                missing.fetch_add(1, Ordering::Relaxed);
                            }
                        }
                    }
                });
            }
        });
        assert_eq!((failed_writes.into_inner(), missing.into_inner()), (0, 0));
        remove_temporary_dir(&dir);
    }

    #[test]
    fn finds_the_out_dir_of_rustc() {
        let args = |args: &[&str]| args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            out_dir_argument(
                args(&["rustc", "--crate-name", "a", "--out-dir", "/t/deps"]).into_iter()
            ),
            Some(PathBuf::from("/t/deps"))
        );
        assert_eq!(
            out_dir_argument(args(&["rustc", "--out-dir=/t/deps"]).into_iter()),
            Some(PathBuf::from("/t/deps"))
        );
        assert_eq!(
            out_dir_argument(args(&["rustc", "-o", "a"]).into_iter()),
            None
        );
    }
}
