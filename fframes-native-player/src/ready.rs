//! The line the player prints once the first frame of the video is on screen.

use std::fmt::Write as _;
use std::io::Write as _;
use std::time::UNIX_EPOCH;

use crate::ReadySignal;

/// What the window shows at the first presented frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ready<'a> {
    pub title: &'a str,
    pub frame: usize,
    pub fps: usize,
    pub duration_in_frames: usize,
    pub paused: bool,
    /// `metal`, `vulkan` or `cpu`.
    pub backend: &'static str,
}

impl Ready<'_> {
    /// Prints the line to stdout and flushes it. A closed stdout is not an error of the
    /// preview.
    pub(crate) fn announce(&self, signal: ReadySignal) {
        let Some(line) = self.line(signal, std::process::id(), executable_built_at()) else {
            return;
        };
        let mut stdout = std::io::stdout().lock();
        let _ = writeln!(stdout, "{line}");
        let _ = stdout.flush();
    }

    fn seconds(&self) -> f64 {
        self.frame as f64 / self.fps.max(1) as f64
    }

    /// `built_at` is the modification time of the executable in unix seconds: a caller
    /// compares it with its build to know the window shows the binary it just built.
    fn line(&self, signal: ReadySignal, pid: u32, built_at: Option<u64>) -> Option<String> {
        let seconds = self.seconds();
        match signal {
            ReadySignal::None => None,
            ReadySignal::Text => Some(format!(
                "preview ready: {} pid={pid} frame={} ({seconds:.3}s) backend={}",
                self.title, self.frame, self.backend
            )),
            ReadySignal::Json => {
                let mut line = String::from("{\"event\":\"preview_ready\"");
                let _ = write!(line, ",\"pid\":{pid},\"title\":");
                write_json_string(&mut line, self.title);
                let _ = write!(
                    line,
                    ",\"frame\":{},\"seconds\":{seconds:.3},\"duration_frames\":{},\"fps\":{},\
                     \"paused\":{},\"backend\":\"{}\"",
                    self.frame, self.duration_in_frames, self.fps, self.paused, self.backend
                );
                if let Some(built_at) = built_at {
                    let _ = write!(line, ",\"built_at\":{built_at}");
                }
                line.push('}');
                Some(line)
            }
        }
    }
}

fn executable_built_at() -> Option<u64> {
    let modified = std::fs::metadata(std::env::current_exe().ok()?)
        .ok()?
        .modified()
        .ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_secs())
}

/// A JSON string literal (RFC 8259): quotes, backslashes and control characters are
/// escaped, everything else is written as is.
fn write_json_string(out: &mut String, value: &str) {
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    const READY: Ready<'static> = Ready {
        title: "hello_world_example_bin",
        frame: 36,
        fps: 30,
        duration_in_frames: 300,
        paused: true,
        backend: "metal",
    };

    #[test]
    fn text_line_names_the_process_frame_and_backend() {
        assert_eq!(
            READY.line(ReadySignal::Text, 4242, Some(1)).as_deref(),
            Some("preview ready: hello_world_example_bin pid=4242 frame=36 (1.200s) backend=metal")
        );
    }

    #[test]
    fn json_line_is_one_object_on_one_line() {
        assert_eq!(
            READY
                .line(ReadySignal::Json, 4242, Some(1_800_000_000))
                .as_deref(),
            Some(
                "{\"event\":\"preview_ready\",\"pid\":4242,\"title\":\"hello_world_example_bin\",\
                 \"frame\":36,\"seconds\":1.200,\"duration_frames\":300,\"fps\":30,\
                 \"paused\":true,\"backend\":\"metal\",\"built_at\":1800000000}"
            )
        );
    }

    #[test]
    fn json_line_leaves_out_an_unknown_build_time() {
        let line = READY.line(ReadySignal::Json, 1, None).unwrap();
        assert!(!line.contains("built_at"));
        assert!(line.ends_with("\"backend\":\"metal\"}"));
    }

    #[test]
    fn no_signal_prints_nothing() {
        assert_eq!(READY.line(ReadySignal::None, 1, Some(1)), None);
    }

    #[test]
    fn json_title_is_escaped() {
        let ready = Ready {
            title: "my \"video\"\\take\n\u{1}\u{e9}",
            ..READY
        };
        let line = ready.line(ReadySignal::Json, 1, None).unwrap();
        assert!(line.contains("\"title\":\"my \\\"video\\\"\\\\take\\n\\u0001\u{e9}\","));
        assert!(!line.contains('\n'));
    }
}
