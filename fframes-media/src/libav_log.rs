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
    AV_LOG_DEBUG, AV_LOG_ERROR, AV_LOG_INFO, AV_LOG_QUIET, AV_LOG_TRACE, AV_LOG_WARNING,
    av_log_format_line2, av_log_get_level, av_log_set_callback, av_log_set_level,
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

fn set_av_level(level: c_int) {
    LEVEL.store(level, Ordering::Relaxed);
    install();
    unsafe { av_log_set_level(level) };
}

struct Line {
    text: Vec<u8>,
    level: c_int,
    // State of `av_log_format_line2`: whether the next part starts a line.
    print_prefix: c_int,
    // The last error line of this thread, for `take_last_error`.
    last_error: Option<String>,
    // The lines of a `capture_warnings` that runs on this thread.
    captured: Option<Vec<String>>,
}

/// Forgets the error lines libav logged on this thread. Call it before a libav function
/// whose failure [`take_last_error`] explains.
pub fn clear_last_error() {
    let _ = LINE.try_with(|line| {
        if let Ok(mut line) = line.try_borrow_mut() {
            line.last_error = None;
        }
    });
}

/// The last error line libav logged on this thread since [`clear_last_error`], whatever the
/// log level is: the cause of a failed call (`[libx264 @ 0x..] Error setting preset/tune ..`).
pub fn take_last_error() -> Option<String> {
    LINE.try_with(|line| line.try_borrow_mut().ok()?.last_error.take())
        .ok()
        .flatten()
}

/// Runs `f` and returns the warnings libav logged on this thread while it ran, whatever the
/// log level is. They are not logged: the caller says what they belong to.
///
/// Encoders report a setting they do not support at the info level (`This device does not
/// support the qmax option. Value ignored.`): such info lines are returned as well.
pub fn capture_warnings<R>(f: impl FnOnce() -> R) -> (R, Vec<String>) {
    install();
    let mut capture = Capture {
        outer: replace_captured(Some(Vec::new())),
        finished: false,
    };
    let result = f();
    (result, capture.finish())
}

fn replace_captured(captured: Option<Vec<String>>) -> Option<Vec<String>> {
    LINE.try_with(|line| {
        line.try_borrow_mut()
            .map(|mut line| std::mem::replace(&mut line.captured, captured))
            .ok()
            .flatten()
    })
    .ok()
    .flatten()
}

/// Gives the capture back to the caller of `capture_warnings`, also when its closure panics.
struct Capture {
    outer: Option<Vec<String>>,
    finished: bool,
}

impl Capture {
    fn finish(&mut self) -> Vec<String> {
        if std::mem::replace(&mut self.finished, true) {
            return Vec::new();
        }
        replace_captured(self.outer.take()).unwrap_or_default()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.finish();
    }
}

const MAX_LINE: usize = 16 * 1024;

thread_local! {
    static LINE: RefCell<Line> = const {
        RefCell::new(Line {
            text: Vec::new(),
            level: AV_LOG_INFO,
            print_prefix: 1,
            last_error: None,
            captured: None,
        })
    };
}

unsafe extern "C" fn callback(ptr: *mut c_void, level: c_int, fmt: *const c_char, args: VaListArg) {
    // The low byte is the level, the rest is a tint of the terminal output.
    let level = level & 0xff;
    // Errors are kept for `take_last_error` and warnings for `capture_warnings` at any level.
    let logged = level <= unsafe { av_log_get_level() };
    if fmt.is_null() || !(logged || level <= AV_LOG_INFO) {
        return;
    }

    // Not available while the thread exits, and libav never logs from the logger.
    let _ = LINE.try_with(|line| {
        let Ok(mut line) = line.try_borrow_mut() else {
            return;
        };
        if !logged && level > AV_LOG_ERROR && line.captured.is_none() {
            return;
        }

        let mut part = [0u8; 4096];
        let written = unsafe {
            av_log_format_line2(
                ptr,
                level,
                fmt,
                args,
                part.as_mut_ptr().cast(),
                part.len() as c_int,
                &raw mut line.print_prefix,
            )
        };
        let Ok(written) = usize::try_from(written) else {
            return;
        };
        // The return value is the full length, the buffer keeps a terminating zero.
        let part = &part[..written.min(part.len() - 1)];

        if line.text.is_empty() {
            line.level = level;
        }
        // libav builds a line from several calls. A line that never ends is cut.
        let room = MAX_LINE.saturating_sub(line.text.len());
        line.text.extend_from_slice(&part[..part.len().min(room)]);
        // `print_prefix` says that the line ended, also when its end did not fit `part`.
        if line.print_prefix == 0 && room > 0 {
            return;
        }

        let text = std::mem::take(&mut line.text);
        let text = String::from_utf8_lossy(&text);
        let (level, text) = (line.level, text.trim_end());
        if text.is_empty() {
            return;
        }
        if level <= AV_LOG_ERROR {
            line.last_error = Some(text.to_owned());
        } else if let Some(captured) = line.captured.as_mut() {
            if level <= AV_LOG_WARNING {
                captured.push(text.to_owned());
                return;
            }
            if level <= AV_LOG_INFO && says_ignored(text) {
                captured.push(text.to_owned());
            }
        }
        drop(line);
        if level <= unsafe { av_log_get_level() } {
            emit(level, text);
        }
    });
}

/// Whether an info line says that libav dropped a setting.
fn says_ignored(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    ["ignored", "ignoring", "not support"]
        .iter()
        .any(|phrase| line.contains(phrase))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_lines_about_dropped_settings_are_warnings() {
        assert!(says_ignored(
            "[hevc_videotoolbox @ 0x1] This device does not support the qmax option. Value ignored."
        ));
        assert!(says_ignored("[libx264 @ 0x1] Ignoring the level"));
        assert!(!says_ignored(
            "[libx264 @ 0x1] profile Main, level 4.0, 4:2:0, 8-bit"
        ));
    }
}
