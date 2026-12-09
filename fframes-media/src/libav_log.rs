//! Sends the log of libav (`FFmpeg`) to `fframes::log` with the target `libav`.

use std::{
    cell::RefCell,
    ffi::{c_char, c_int, c_void},
    sync::{
        Once,
        atomic::{AtomicI32, Ordering},
    },
};

use ffmpeg_sys_fframes::{
    AV_LOG_DEBUG, AV_LOG_ERROR, AV_LOG_INFO, AV_LOG_QUIET, AV_LOG_TRACE, AV_LOG_VERBOSE,
    AV_LOG_WARNING, av_log_format_line2, av_log_get_level, av_log_set_callback, av_log_set_level,
};

// The `va_list` of a C function parameter. On x86-64 (System V) `va_list` is an array, and an
// array parameter is a pointer to its element.
#[cfg(all(target_arch = "x86_64", not(target_os = "windows")))]
type VaListArg = *mut ffmpeg_sys_fframes::__va_list_tag;
#[cfg(not(all(target_arch = "x86_64", not(target_os = "windows"))))]
type VaListArg = ffmpeg_sys_fframes::va_list;
use log::LevelFilter;

use crate::log::LIBAV_TARGET;

// Until `log::init` sets it: the reason of a failure, nothing else.
static LEVEL: AtomicI32 = AtomicI32::new(AV_LOG_ERROR);

/// Routes the log of libav through `fframes::log`. The decoders and the encoder call it
/// before they use libav. libav prints on stderr itself until then.
pub fn install() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| unsafe {
        av_log_set_callback(Some(callback));
        av_log_set_level(LEVEL.load(Ordering::Relaxed));
    });
}

/// The most verbose level libav logs. libav has one level for the process.
pub fn set_level(level: LevelFilter) {
    set_av_level(match level {
        LevelFilter::Off => AV_LOG_QUIET,
        LevelFilter::Error => AV_LOG_ERROR,
        LevelFilter::Warn => AV_LOG_WARNING,
        LevelFilter::Info => AV_LOG_INFO,
        // `AV_LOG_VERBOSE` and `AV_LOG_DEBUG` are both debug records.
        LevelFilter::Debug => AV_LOG_DEBUG,
        LevelFilter::Trace => AV_LOG_TRACE,
    });
}

/// The level of `fframes::log` that shows what libav logs at `av_level` (`AV_LOG_INFO`, ..).
/// Levels below `AV_LOG_ERROR` (fatal, panic, quiet) are [`LevelFilter::Off`]: `fframes::log`
/// has no level between the errors and nothing.
pub fn level_filter(av_level: c_int) -> LevelFilter {
    match av_level {
        level if level < AV_LOG_ERROR => LevelFilter::Off,
        level if level < AV_LOG_WARNING => LevelFilter::Error,
        level if level < AV_LOG_INFO => LevelFilter::Warn,
        level if level < AV_LOG_VERBOSE => LevelFilter::Info,
        level if level <= AV_LOG_DEBUG => LevelFilter::Debug,
        _ => LevelFilter::Trace,
    }
}

fn set_av_level(level: c_int) {
    LEVEL.store(level, Ordering::Relaxed);
    install();
    unsafe { av_log_set_level(level) };
}

thread_local! {
    // libav builds a line from several calls: the parts of the line this thread logs now.
    static PARTIAL: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    // The last error line of this thread, for `take_last_error`.
    static LAST_ERROR: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Forgets the error lines libav logged on this thread. Call it before a libav function
/// whose failure [`take_last_error`] explains.
pub fn clear_last_error() {
    take_last_error();
}

/// The last error line libav logged on this thread since [`clear_last_error`], whatever the
/// log level is: the cause of a failed call (`[libx264 @ 0x..] Error setting preset/tune ..`).
pub fn take_last_error() -> Option<String> {
    LAST_ERROR
        .try_with(|error| error.try_borrow_mut().ok()?.take())
        .ok()
        .flatten()
}

const MAX_LINE: usize = 16 * 1024;

unsafe extern "C" fn callback(ptr: *mut c_void, level: c_int, fmt: *const c_char, args: VaListArg) {
    // The low byte is the level, the rest is a tint of the terminal output.
    let level = level & 0xff;
    let logged = level <= unsafe { av_log_get_level() };
    // An error is kept for `take_last_error` at any level.
    if fmt.is_null() || !(logged || level <= AV_LOG_ERROR) {
        return;
    }

    // Not available while the thread exits.
    let line = PARTIAL.try_with(|partial| {
        let mut partial = partial.try_borrow_mut().ok()?;
        // libav sets it to whether this part ended the line.
        let mut print_prefix = c_int::from(partial.is_empty());
        let mut part = [0u8; 4096];
        let written = unsafe {
            av_log_format_line2(
                ptr,
                level,
                fmt,
                args,
                part.as_mut_ptr().cast(),
                part.len() as c_int,
                &raw mut print_prefix,
            )
        };
        // The return value is the full length, the buffer keeps a terminating zero. A line
        // that never ends is cut at `MAX_LINE`.
        let room = MAX_LINE.saturating_sub(partial.len());
        let written = usize::try_from(written).ok()?.min(part.len() - 1);
        partial.extend_from_slice(&part[..written.min(room)]);
        if print_prefix == 0 && room > 0 {
            return None;
        }
        let line = std::mem::take(&mut *partial);
        Some(String::from_utf8_lossy(&line).trim_end().to_owned())
    });
    let Some(line) = line.ok().flatten().filter(|line| !line.is_empty()) else {
        return;
    };

    if logged {
        emit(level, &line);
    }
    if level <= AV_LOG_ERROR {
        let _ = LAST_ERROR.try_with(|error| {
            if let Ok(mut error) = error.try_borrow_mut() {
                *error = Some(line);
            }
        });
    }
}

fn emit(level: c_int, message: &str) {
    if level <= AV_LOG_ERROR {
        crate::log::error!(target: LIBAV_TARGET, "{message}");
    } else if level <= AV_LOG_WARNING {
        crate::log::warn!(target: LIBAV_TARGET, "{message}");
    } else if level <= AV_LOG_INFO {
        crate::log::info!(target: LIBAV_TARGET, "{message}");
    } else if level <= AV_LOG_DEBUG {
        crate::log::debug!(target: LIBAV_TARGET, "{message}");
    } else {
        crate::log::trace!(target: LIBAV_TARGET, "{message}");
    }
}
