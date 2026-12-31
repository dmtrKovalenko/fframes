//! Decoded media on disk.
//!
//! Decoding runs once per file content. The result is written into the build directory and
//! the generated code pulls it in with `include_bytes!`, so a rebuild of the crate neither
//! decodes the media again nor sends the decoded bytes through the token stream.
//!
//! ```text
//! <build directory>/fframes-media/<struct>-<invocation>/<file>-<len>-<hash>-<decoders>.<what>.<extension>
//! ```
//!
//! `<what>` is what the generated code needs besides the bytes (the size of an image, the
//! sample rate, frame count and channel count of audio).

use std::{
    collections::{BTreeMap, HashSet},
    fs,
    hash::{Hash, Hasher},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

/// Part of every key. Change it when the layout of the cached files changes, or when a
/// decoder gives other bytes for the same file.
const FORMAT: &str = concat!("2:", env!("CARGO_PKG_VERSION"));

/// Read by the macro and tracked in the consuming crate's generated code.
pub const CACHE_ENV: &str = "FFRAMES_MEDIA_CACHE";

const TEMPORARY_PREFIX: &str = ".tmp-";
/// A temporary file younger than this can belong to a compiler that still runs.
const MAYBE_IN_USE: Duration = Duration::from_hours(1);

#[derive(Debug)]
pub struct MediaCache {
    dir: PathBuf,
    /// The directory below `OUT_DIR`, when the cache is there.
    out_dir_suffix: Option<String>,
    /// The files that were there when the invocation started, with their sizes.
    existing: BTreeMap<String, u64>,
    /// The `<content>` part of the keys of the files this invocation embeds.
    contents: Mutex<HashSet<String>>,
}

/// How generated code names a cached file.
#[derive(Debug)]
pub enum IncludePath {
    /// `concat!(env!("OUT_DIR"), <suffix>)`: the tokens do not depend on the machine.
    OutDir(String),
    Absolute(String),
}

impl MediaCache {
    /// The cache of one macro invocation, or `None` when disabled or unavailable.
    /// `scope` tells the invocations of a crate apart.
    ///
    /// The directory is `OUT_DIR` if the crate has a build script. Otherwise it is the
    /// directory rustc writes this crate to (`--out-dir`), which Cargo keeps for a
    /// profile and target as well.
    pub fn locate(label: &str, scope: &impl Hash) -> Option<Self> {
        let mut hasher = std::hash::DefaultHasher::new();
        scope.hash(&mut hasher);
        std::env::var("CARGO_MANIFEST_DIR").ok().hash(&mut hasher);
        std::env::var("CARGO_CRATE_NAME").ok().hash(&mut hasher);
        let scope_dir = format!("fframes-media/{label}-{:016x}", hasher.finish());

        let (base, out_dir_suffix) = match std::env::var_os("OUT_DIR") {
            Some(out_dir) if out_dir.to_str().is_some() => {
                (PathBuf::from(out_dir), Some(format!("/{scope_dir}")))
            }
            _ => (rustc_out_dir()?, None),
        };
        let dir = base.join(scope_dir);
        let setting = std::env::var(CACHE_ENV).ok();
        Self::open(dir, out_dir_suffix, setting.as_deref())
    }

    fn open(dir: PathBuf, out_dir_suffix: Option<String>, setting: Option<&str>) -> Option<Self> {
        // A diagnostic build must leave even a suspect cache intact, including during pruning.
        if setting == Some("0") {
            return None;
        }
        fs::create_dir_all(&dir).ok()?;
        // `include_bytes!` gets the path as a string.
        dir.to_str()?;
        let existing = fs::read_dir(&dir)
            .ok()?
            .flatten()
            .filter_map(|entry| {
                Some((
                    entry.file_name().into_string().ok()?,
                    entry.metadata().ok()?.len(),
                ))
            })
            .collect();

        Some(Self {
            dir,
            out_dir_suffix,
            existing,
            contents: Mutex::new(HashSet::new()),
        })
    }

    /// The name of the cache entry for a source file: `<content>-<decoders>`. `<content>`
    /// changes with the file, `<decoders>` with the build of the decoders. The files of
    /// the entry are `<key>.<rest>`.
    ///
    /// `prune` keeps every entry of the current content, also those of other decoders:
    /// builds with other features (`cargo build -p one` and `cargo build --workspace`)
    /// share this directory and would decode again after each other otherwise.
    ///
    /// `stem` must not contain a dot.
    pub fn key(&self, stem: &str, kind: &str, options: &impl Hash, source: &[u8]) -> String {
        let mut hasher = std::hash::DefaultHasher::new();
        FORMAT.hash(&mut hasher);
        kind.hash(&mut hasher);
        options.hash(&mut hasher);
        hasher.write(source);
        let content = format!("{stem}-{:x}-{:016x}", source.len(), hasher.finish());

        // Follows the versions and features of `fframes-media` and of everything below it:
        // Cargo passes them to rustc as the identity of the crate. Other decoders can give
        // other bytes for the same file.
        let mut decoders = std::hash::DefaultHasher::new();
        std::any::TypeId::of::<fframes_media::PreloadedAudioData<'static>>().hash(&mut decoders);
        let key = format!("{content}-{:016x}", decoders.finish());

        self.contents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(content);
        key
    }

    /// The file `<key>.<what><suffix>` of an earlier invocation: its `<what>` and its size.
    pub fn find(&self, key: &str, suffix: &str) -> Option<(&str, u64)> {
        let prefix = format!("{key}.");
        self.existing
            .range::<str, _>((
                std::ops::Bound::Included(prefix.as_str()),
                std::ops::Bound::Unbounded,
            ))
            .take_while(|(name, _)| name.starts_with(&prefix))
            .find_map(|(name, size)| Some((name[prefix.len()..].strip_suffix(suffix)?, *size)))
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
        self.write_parts(name, &[content], modified)
    }

    pub fn write_parts(
        &self,
        name: &str,
        parts: &[&[u8]],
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
        let result = write_temporary(&temporary, parts, modified)
            .and_then(|()| fs::rename(&temporary, self.dir.join(name)));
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

    /// Removes the entries of files that changed or are gone.
    ///
    /// Another compiler process can work in this directory at the same time (the library
    /// and its tests share `OUT_DIR`). It embeds the same files, so its entries have the
    /// content of this invocation and stay, whichever of the two wrote them.
    pub fn prune(&self) {
        let contents = self.contents.lock().unwrap_or_else(PoisonError::into_inner);
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let keep = match name.strip_prefix(TEMPORARY_PREFIX) {
                Some(temporary) => !is_abandoned(temporary),
                None => name
                    .split('.')
                    .next()
                    .and_then(|key| key.rsplit_once('-'))
                    .is_some_and(|(content, _)| contents.contains(content)),
            };
            if !keep {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn write_temporary(path: &Path, parts: &[&[u8]], modified: Option<SystemTime>) -> io::Result<()> {
    let mut file = fs::File::create(path)?;
    for part in parts {
        file.write_all(part)?;
    }
    if let Some(modified) = modified {
        file.set_modified(modified)?;
    }
    Ok(())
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
    let mut args = std::env::args_os().filter_map(|arg| arg.into_string().ok());
    let dir = loop {
        let arg = args.next()?;
        if arg == "--out-dir" {
            break PathBuf::from(args.next()?);
        }
        if let Some(dir) = arg.strip_prefix("--out-dir=") {
            break PathBuf::from(dir);
        }
    };
    (dir.is_absolute() && dir.is_dir()).then_some(dir)
}

pub fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

#[cfg(test)]
mod audio_cache_tests {
    use super::*;
    use crate::{Embedded, Prepared, prepare_audio};

    fn check(source: &str, expect_stereo: bool) {
        let dir = std::env::temp_dir().join(format!(
            "fframes-audio-{}-{expect_stereo}",
            std::process::id()
        ));
        fs::create_dir(&dir).unwrap();
        let build = || {
            let cache = MediaCache::open(dir.clone(), None, None).unwrap();
            let Prepared::Audio {
                samples: Embedded::File(IncludePath::Absolute(path)),
                stereo,
                ..
            } = prepare_audio(Path::new(source), true, Some(&cache)).unwrap()
            else {
                panic!("expected cached audio");
            };
            assert_eq!(stereo, expect_stereo);
            PathBuf::from(path)
        };
        let path = build();
        let original = fs::read(&path).unwrap();
        // Rewriting a healthy entry would restore the source timestamp.
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        assert_eq!(build(), path);
        assert_eq!(modified(&path), Some(SystemTime::UNIX_EPOCH));

        let verify_repair = || {
            assert_eq!(build(), path);
            assert!(fs::read(&path).unwrap() == original);
        };
        let sample = size_of::<f32>();
        if expect_stereo {
            let (left, right) = original.split_at(original.len() / 2);
            assert_ne!(left, right);
            fs::write(&path, left).unwrap();
            verify_repair();
            fs::write(&path, &original[..original.len() - sample]).unwrap();
            verify_repair();
            // Both channels are equally short and still frame-aligned.
            fs::write(
                &path,
                [&left[..left.len() - sample], &right[..right.len() - sample]].concat(),
            )
            .unwrap();
        } else {
            fs::write(&path, &original[..original.len() - sample]).unwrap();
        }
        verify_repair();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn stereo_requires_both_complete_channels() {
        check("../fframes/test-media/stereo/tone.wav", true);
    }

    #[test]
    fn mono_stays_mono_with_stereo_requested() {
        check("../examples/marketing/media/end.mp3", false);
    }

    #[test]
    fn bypass_decodes_the_source_without_creating_or_replacing_entries() {
        let root = std::env::temp_dir().join(format!("fframes-bypass-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = root.join("cache");
        let decode = |setting| {
            let cache = MediaCache::open(dir.clone(), None, setting);
            let source = Path::new("../fframes/test-media/stereo/tone.wav");
            let Prepared::Audio { samples, .. } =
                prepare_audio(source, true, cache.as_ref()).unwrap()
            else {
                panic!("expected audio");
            };
            samples
        };

        let Embedded::Inline(original) = decode(Some("0")) else {
            panic!("expected inline audio");
        };
        assert!(!dir.exists());
        let Embedded::File(IncludePath::Absolute(path)) = decode(None) else {
            panic!("expected cached audio");
        };
        assert_eq!(fs::read(&path).unwrap(), original);

        // An entry with the right length passes the usual layout checks.
        let altered = vec![0; original.len()];
        assert_ne!(altered, original);
        fs::write(&path, &altered).unwrap();
        let Embedded::Inline(fresh) = decode(Some("0")) else {
            panic!("expected inline audio");
        };
        assert_eq!(fresh, original);
        assert_eq!(fs::read(&path).unwrap(), altered);
        assert!(matches!(decode(Some("1")), Embedded::File(_)));
        fs::remove_dir_all(root).unwrap();
    }
}
