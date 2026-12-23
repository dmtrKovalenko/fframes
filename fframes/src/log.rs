//! The log of fframes, of libav and of your video.
//!
//! ```ignore
//! fframes::log::warn!("no cover for {title}");   // also error!, info!, debug!, trace!
//! fframes::log!("loaded {} photos", photos.len()); // info, shown with `-v`
//! ```
//!
//! `fframes::cli` prints warnings and errors on stderr, a repeated one once. `-v` adds the
//! debug log of fframes, `-vv` the info log of libav (target `libav`), `-vvv` traces.
//! `RUST_LOG` and `FFRAMES_LOG` set levels per target, see [`init`]. With the `tracing`
//! feature the records are `tracing` events and fframes prints nothing.
pub use fframes_media::log::*;

/// The target of [`log!`](crate::log!): shown with `-v` like the debug log of fframes.
#[doc(hidden)]
pub const VIDEO_TARGET: &str = "fframes::video";

/// Logs a message of your video at the info level: `fframes::log!("{} photos", count)`.
/// On stderr with `-v` (or `FFRAMES_LOG=info`), in the browser console in the editor.
#[macro_export]
macro_rules! log {
    ($($arg:tt)+) => {
        $crate::log::info!(target: $crate::log::VIDEO_TARGET, $($arg)+)
    };
}
