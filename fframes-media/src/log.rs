//! Logging of the fframes crates (`fframes::log`).
//!
//! The macros [`error!`], [`warn!`], [`info!`], [`debug!`] and [`trace!`] take the arguments of
//! the macros of the [`log`](https://docs.rs/log) crate and send the record:
//!
//! - to the `log` crate (the default),
//! - to [`tracing`](https://docs.rs/tracing) with the `tracing` feature,
//! - to the browser console in WebAssembly.
//!
//! [`init`] installs the logger that prints `log` records on stderr. `fframes::cli` and
//! `fframes::render` call it. The levels come from, later ones win:
//!
//! 1. the defaults: `warn` for everything, `error` for libav (the target `libav`),
//! 2. `RUST_LOG`, in the form the `env_logger` crate reads: `debug`, `fframes=debug,wgpu=warn`,
//! 3. `FFRAMES_LOG`, the same form, a level without a target is for the fframes crates only
//!    (`FFRAMES_LOG=debug`),
//! 4. [`Options::verbosity`], the `-v` flags of `fframes::cli`.
//!
//! An application that installed its own `log` logger keeps it: fframes then only sets the
//! level of libav.
//!
//! With the `tracing` feature the records of fframes and of libav are `tracing` events (libav
//! has the target `libav`) and fframes prints nothing: the subscriber of the application
//! filters them, and without a subscriber `tracing` drops them. The levels above still decide
//! what libav and the crates that use `log` produce. A `log` record of another crate is an
//! event of the target `log` with the field `log_target`, and is printed without a subscriber.
//!
//! libav (`FFmpeg`) logs through the same macros with the target `libav`.

#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use ::log as __log;
#[cfg(all(feature = "tracing", not(target_arch = "wasm32")))]
#[doc(hidden)]
pub use ::tracing as __tracing;

#[cfg(all(not(target_arch = "wasm32"), not(feature = "tracing")))]
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log {
    ($level:ident, $($arg:tt)+) => {
        $crate::log::__log::$level!($($arg)+)
    };
}

#[cfg(all(not(target_arch = "wasm32"), feature = "tracing"))]
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log {
    ($level:ident, $($arg:tt)+) => {
        $crate::log::__tracing::$level!($($arg)+)
    };
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log {
    ($level:ident, target: $target:expr, $($arg:tt)+) => {
        $crate::log::__console::$level(&::std::format!($($arg)+))
    };
    ($level:ident, $($arg:tt)+) => {
        $crate::log::__console::$level(&::std::format!($($arg)+))
    };
}

/// A problem that loses a part of the result. Printed once for the same message.
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log_error {
    ($($arg:tt)+) => {{
        $crate::log::__ensure_init();
        $crate::__fframes_log!(error, $($arg)+)
    }};
}
/// A problem fframes worked around. Printed once for the same message.
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log_warn {
    ($($arg:tt)+) => {{
        $crate::log::__ensure_init();
        $crate::__fframes_log!(warn, $($arg)+)
    }};
}
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log_info {
    ($($arg:tt)+) => { $crate::__fframes_log!(info, $($arg)+) };
}
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log_debug {
    ($($arg:tt)+) => { $crate::__fframes_log!(debug, $($arg)+) };
}
#[doc(hidden)]
#[macro_export]
macro_rules! __fframes_log_trace {
    ($($arg:tt)+) => { $crate::__fframes_log!(trace, $($arg)+) };
}

pub use crate::{
    __fframes_log_debug as debug, __fframes_log_error as error, __fframes_log_info as info,
    __fframes_log_trace as trace, __fframes_log_warn as warn,
};

/// A warning or an error before `init` is not lost: it sets the logger up.
#[doc(hidden)]
#[inline]
pub fn __ensure_init() {
    #[cfg(not(target_arch = "wasm32"))]
    ensure_init();
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub mod __console {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    unsafe extern "C" {
        #[wasm_bindgen(js_namespace = console)]
        pub fn error(s: &str);
        #[wasm_bindgen(js_namespace = console)]
        pub fn warn(s: &str);
        #[wasm_bindgen(js_namespace = console, js_name = log)]
        pub fn info(s: &str);
        #[wasm_bindgen(js_namespace = console)]
        pub fn debug(s: &str);
        #[wasm_bindgen(js_namespace = console, js_name = debug)]
        pub fn trace(s: &str);
    }
}

#[cfg(not(target_arch = "wasm32"))]
pub use native::*;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::{
        collections::HashSet,
        hash::{DefaultHasher, Hash, Hasher},
        io::IsTerminal,
        sync::{
            Mutex, OnceLock, RwLock,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
    };

    use log::{Level, LevelFilter};

    /// The target of the records of libav (`FFmpeg`).
    pub const LIBAV_TARGET: &str = "libav";
    /// The prefix of the targets of the fframes crates.
    pub const FFRAMES_TARGET: &str = "fframes";

    /// How [`init`] sets the logging up.
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
    pub struct Options {
        /// The number of `-v` flags. 1: `debug` of the fframes crates. 2: also `info` of
        /// libav. 3 and more: `trace` of the fframes crates and `debug` of libav.
        pub verbosity: u8,
        /// Print a record as one JSON object per line
        /// (`{"event":"log","level":"warn","target":"..","message":".."}`).
        pub json: bool,
    }

    /// The levels of the targets, in the form of `RUST_LOG` without the regex part.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Filter {
        // Sorted by the length of the name: the longest matching prefix decides.
        directives: Vec<(String, LevelFilter)>,
    }

    impl Default for Filter {
        fn default() -> Self {
            let mut filter = Self {
                directives: Vec::new(),
            };
            filter.set("", LevelFilter::Warn);
            filter.set(LIBAV_TARGET, LevelFilter::Error);
            filter
        }
    }

    impl Filter {
        /// The defaults, then `RUST_LOG`, then `FFRAMES_LOG`, then the `-v` flags.
        pub fn from_env(verbosity: u8) -> Self {
            Self::resolve(
                std::env::var("RUST_LOG").ok().as_deref(),
                std::env::var("FFRAMES_LOG").ok().as_deref(),
                verbosity,
            )
        }

        fn resolve(rust_log: Option<&str>, fframes_log: Option<&str>, verbosity: u8) -> Self {
            let mut filter = Self::default();
            if let Some(spec) = rust_log {
                filter.parse(spec, "");
            }
            if let Some(spec) = fframes_log {
                filter.parse(spec, FFRAMES_TARGET);
            }

            let (fframes, libav) = match verbosity {
                0 => return filter,
                1 => (LevelFilter::Debug, LevelFilter::Off),
                2 => (LevelFilter::Debug, LevelFilter::Info),
                _ => (LevelFilter::Trace, LevelFilter::Debug),
            };
            // The flags only raise a level.
            filter.set(FFRAMES_TARGET, fframes.max(filter.level(FFRAMES_TARGET)));
            filter.set(LIBAV_TARGET, libav.max(filter.level(LIBAV_TARGET)));
            filter
        }

        /// Adds `target=level,target,level` directives. A level without a target is for the
        /// targets that start with `bare_target`. Parts that are not a level are skipped.
        pub fn parse(&mut self, spec: &str, bare_target: &str) {
            // `spec/regex` of env_logger filters the messages: not supported, the regex is dropped.
            let spec = spec.split('/').next().unwrap_or_default();
            for directive in spec.split(',').map(str::trim).filter(|d| !d.is_empty()) {
                match directive.split_once('=') {
                    Some((target, level)) => {
                        if let Ok(level) = level.trim().parse() {
                            self.set(target.trim(), level);
                        }
                    }
                    None => match directive.parse() {
                        Ok(level) => self.set(bare_target, level),
                        // A target alone enables everything of it.
                        Err(_) => self.set(directive, LevelFilter::Trace),
                    },
                }
            }
        }

        /// Sets the level of the targets that start with `target` (`""` is every target).
        pub fn set(&mut self, target: &str, level: LevelFilter) {
            if let Some(directive) = self.directives.iter_mut().find(|(name, _)| name == target) {
                directive.1 = level;
            } else {
                self.directives.push((target.to_owned(), level));
                self.directives.sort_by_key(|(name, _)| name.len());
            }
        }

        /// The most verbose level `target` logs.
        pub fn level(&self, target: &str) -> LevelFilter {
            self.directives
                .iter()
                .rev()
                .find(|(name, _)| target.starts_with(name.as_str()))
                .map_or(LevelFilter::Off, |(_, level)| *level)
        }

        /// Makes the level of `target` at least `level`. It never lowers a level.
        pub fn raise(&mut self, target: &str, level: LevelFilter) {
            if level > self.level(target) {
                self.set(target, level);
            }
        }

        pub fn enabled(&self, target: &str, level: Level) -> bool {
            level <= self.level(target)
        }

        /// The most verbose level of any target.
        pub fn max_level(&self) -> LevelFilter {
            self.directives
                .iter()
                .map(|(_, level)| *level)
                .max()
                .unwrap_or(LevelFilter::Off)
        }
    }

    struct State {
        filter: Filter,
        options: Options,
        json: bool,
        color: bool,
    }

    static STATE: RwLock<Option<State>> = RwLock::new(None);
    static INITIALIZED: AtomicBool = AtomicBool::new(false);
    static CAPTURE: OnceLock<fn(&str) -> bool> = OnceLock::new();
    static LOGGER: Logger = Logger;
    // The level `raise_libav_level` asked for, as `LevelFilter as usize`. An `init` keeps it.
    static LIBAV_FLOOR: AtomicUsize = AtomicUsize::new(LevelFilter::Off as usize);

    /// Sets the levels (see the [module](crate::log)) and installs the logger of fframes, unless
    /// the application has its own. Call it again to change the options.
    pub fn init(options: Options) {
        let _serialized = INIT.lock();
        configure(options);
    }

    // One at a time: a lazy `ensure_init` must not replace the options of an `init`.
    static INIT: Mutex<()> = Mutex::new(());

    fn configure(options: Options) {
        static INSTALLED: OnceLock<bool> = OnceLock::new();

        INITIALIZED.store(true, Ordering::Release);
        let mut filter = Filter::from_env(options.verbosity);
        filter.raise(LIBAV_TARGET, libav_floor());
        crate::libav_log::set_level(filter.level(LIBAV_TARGET));

        // Warnings always reach the logger, for the capture of `set_warning_capture`.
        let max_level = filter.max_level().max(LevelFilter::Warn);
        if let Ok(mut state) = STATE.write() {
            *state = Some(State {
                filter,
                options,
                json: options.json,
                color: !options.json
                    && std::io::stderr().is_terminal()
                    && std::env::var_os("NO_COLOR").is_none(),
            });
        }

        if *INSTALLED.get_or_init(|| log::set_logger(&LOGGER).is_ok()) {
            log::set_max_level(max_level);
        }
    }

    fn libav_floor() -> LevelFilter {
        LevelFilter::iter()
            .find(|level| *level as usize == LIBAV_FLOOR.load(Ordering::Relaxed))
            .unwrap_or(LevelFilter::Off)
    }

    /// Makes libav log at `level` or more verbose, whatever the variables and the flags say.
    /// It never lowers the level, and a later [`init`] keeps it. The renderer calls it with
    /// the level of `FFramesLogger::get_libav_log_level`; prefer `RUST_LOG=libav=info`.
    pub fn raise_libav_level(level: LevelFilter) {
        if level as usize <= LIBAV_FLOOR.fetch_max(level as usize, Ordering::Relaxed) {
            return;
        }
        let _serialized = INIT.lock();
        let options = STATE
            .read()
            .ok()
            .and_then(|state| state.as_ref().map(|state| state.options))
            .unwrap_or_default();
        configure(options);
    }

    /// [`init`] with the default options, unless the logging is set up already. The
    /// `warn!` and `error!` macros call it, so a warning before `init` is printed.
    pub fn ensure_init() {
        if INITIALIZED.load(Ordering::Acquire) {
            return;
        }
        let _serialized = INIT.lock();
        if !INITIALIZED.load(Ordering::Acquire) {
            configure(Options::default());
        }
    }

    /// Whether a debug record of `target` is logged. With `tracing` the subscriber decides.
    pub fn debug_enabled(target: &str) -> bool {
        cfg!(feature = "tracing") || log::log_enabled!(target: target, Level::Debug)
    }

    /// `capture` gets the warnings and errors of the other crates (the SVG converter reports
    /// missing fonts this way). A message it returns `true` for is not printed. Only the first
    /// call sets it.
    pub fn set_warning_capture(capture: fn(&str) -> bool) {
        let _ = CAPTURE.set(capture);
    }

    struct Logger;

    impl log::Log for Logger {
        fn enabled(&self, metadata: &log::Metadata) -> bool {
            metadata.level() <= Level::Warn
                || STATE.read().is_ok_and(|state| {
                    state.as_ref().is_some_and(|state| {
                        state.filter.enabled(metadata.target(), metadata.level())
                    })
                })
        }

        fn log(&self, record: &log::Record) {
            let (level, target) = (record.level(), record.target());
            let foreign = !target.starts_with(FFRAMES_TARGET) && target != LIBAV_TARGET;

            let Ok(state) = STATE.read() else { return };
            let Some(state) = state.as_ref() else { return };
            let enabled = state.filter.enabled(target, level);
            // A warning of another crate, for `set_warning_capture`.
            let capturable = foreign && level <= Level::Warn;
            if !(enabled || capturable) {
                return;
            }

            let message = record.args().to_string();
            if capturable && CAPTURE.get().is_some_and(|capture| capture(&message)) {
                return;
            }
            if !enabled || (level <= Level::Warn && repeated(level, target, &message)) {
                return;
            }

            // Without a subscriber `tracing` drops its events, or sends them back to `log`
            // (its `log` feature): the record is printed then.
            #[cfg(feature = "tracing")]
            if tracing::dispatcher::has_been_set() {
                forward_to_tracing(level, target, &message);
                return;
            }
            print(state, level, target, &message);
        }

        fn flush(&self) {}
    }

    /// Whether this warning or error was logged before: a problem of every frame is one line.
    fn repeated(level: Level, target: &str, message: &str) -> bool {
        const REMEMBERED: usize = 4096;
        static SEEN: Mutex<Option<HashSet<u64>>> = Mutex::new(None);

        let mut hasher = DefaultHasher::new();
        (level, target, message).hash(&mut hasher);
        let Ok(mut seen) = SEEN.lock() else {
            return false;
        };
        let seen = seen.get_or_insert_with(HashSet::new);
        // A full set starts again: a warning of every frame is then printed once more,
        // not for every frame.
        if seen.len() >= REMEMBERED && !seen.contains(&hasher.finish()) {
            seen.clear();
        }
        !seen.insert(hasher.finish())
    }

    fn print(state: &State, level: Level, target: &str, message: &str) {
        // Text of media files (metadata, file names) must not control the terminal.
        let sanitized;
        let message = if !state.json && message.contains(is_terminal_control) {
            sanitized = message.replace(is_terminal_control, "\u{fffd}");
            sanitized.as_str()
        } else {
            message
        };
        let line = if state.json {
            serde_json::json!({
                "event": "log",
                "level": level.as_str().to_ascii_lowercase(),
                "target": target,
                "message": message,
            })
            .to_string()
        } else if state.color {
            let color = match level {
                Level::Error => "1;31",
                Level::Warn => "1;33",
                Level::Info => "32",
                Level::Debug => "34",
                Level::Trace => "2",
            };
            format!("\x1b[{color}m{level:<5}\x1b[0m \x1b[2m{target}:\x1b[0m {message}")
        } else {
            format!("{level:<5} {target}: {message}")
        };
        // One write: lines of several threads do not mix.
        let _ = std::io::Write::write_all(
            &mut std::io::stderr().lock(),
            format!("{line}\n").as_bytes(),
        );
    }

    fn is_terminal_control(c: char) -> bool {
        c.is_control() && c != '\n' && c != '\t'
    }

    /// A `log` record of another crate as a `tracing` event of the target `log`.
    #[cfg(feature = "tracing")]
    fn forward_to_tracing(level: Level, target: &str, message: &str) {
        thread_local! {
            static FORWARDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        }
        // `tracing` with its `log-always` feature logs the event again: not twice.
        if FORWARDING.replace(true) {
            return;
        }
        match level {
            Level::Error => tracing::error!(target: "log", log_target = target, "{message}"),
            Level::Warn => tracing::warn!(target: "log", log_target = target, "{message}"),
            Level::Info => tracing::info!(target: "log", log_target = target, "{message}"),
            Level::Debug => tracing::debug!(target: "log", log_target = target, "{message}"),
            Level::Trace => tracing::trace!(target: "log", log_target = target, "{message}"),
        }
        FORWARDING.set(false);
    }
}
