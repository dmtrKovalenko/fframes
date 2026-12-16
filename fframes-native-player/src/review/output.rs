//! Keep the machine stream independent of terminal styling.

use std::fmt::Write;
use std::io::{self, IsTerminal};

use serde::{Serialize, Serializer};

use super::Comment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OutputFormat {
    Json,
    Terminal { color: bool },
}

impl OutputFormat {
    pub(crate) fn stdout(json: bool) -> Self {
        Self::select(
            json,
            io::stdout().is_terminal(),
            std::env::var_os("NO_COLOR").is_none()
                && std::env::var("TERM").as_deref() != Ok("dumb"),
        )
    }

    fn select(json: bool, terminal: bool, color: bool) -> Self {
        if json || !terminal {
            Self::Json
        } else {
            Self::Terminal { color }
        }
    }

    pub(super) fn format(self, note: &Comment) -> String {
        let Self::Terminal { color } = self else {
            return note.json();
        };
        let (accent, bold, frame, muted, reset) = if color {
            (
                "\x1b[38;5;208m",
                "\x1b[1m",
                "\x1b[38;5;117m",
                "\x1b[2m",
                "\x1b[0m",
            )
        } else {
            ("", "", "", "", "")
        };
        let label = format!("Review {}  ", note.id);
        let mut out = format!("{accent}{label}{reset}{bold}");
        let mut lines = note.text.trim().lines();
        let first = lines.next().unwrap_or("Annotation");
        append_text(&mut out, first);
        // Short notes line up when several reviews arrive together.
        let gap = 22_usize.saturating_sub(first.chars().count()).max(2);
        write!(out, "{reset}{:gap$}{frame}frame {}{reset}", "", note.frame).unwrap();
        for line in lines {
            write!(out, "\n{:width$}{bold}", "", width = label.len()).unwrap();
            append_text(&mut out, line);
            out.push_str(reset);
        }
        write!(out, "\n  {muted}").unwrap();
        append_text(&mut out, &note.video);
        for scene in &note.scenes {
            out.push_str(" / ");
            append_text(&mut out, &scene.name);
            write!(out, " (local {})", scene.local_frame).unwrap();
        }
        write!(
            out,
            "  {}  pin ({}, {}){reset}",
            note.timecode, note.anchor[0], note.anchor[1]
        )
        .unwrap();
        if let Some(path) = &note.image_path {
            write!(out, "\n  {accent}PNG{reset}  ").unwrap();
            append_text(&mut out, &path.to_string_lossy());
        }
        out
    }
}

// Pasted terminal commands, carriage returns and embedded escapes are display text.
fn append_text(out: &mut String, text: &str) {
    for ch in text.chars() {
        if ch.is_control() {
            out.extend(ch.escape_default());
        } else {
            out.push(ch);
        }
    }
}

pub(super) fn stroke_bounds<S: Serializer>(
    points: &[[u32; 2]],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    #[derive(Serialize)]
    struct Bounds {
        x: u32,
        y: u32,
        width: u32,
        height: u32,
    }
    let Some(&[mut x, mut y]) = points.first() else {
        return serializer.serialize_none();
    };
    let (mut right, mut bottom) = (x, y);
    for &[px, py] in points {
        x = x.min(px);
        y = y.min(py);
        right = right.max(px);
        bottom = bottom.max(py);
    }
    Bounds {
        x,
        y,
        width: (right - x).max(1),
        height: (bottom - y).max(1),
    }
    .serialize(serializer)
}

#[cfg(test)]
mod tests {
    use super::OutputFormat;

    #[test]
    fn redirected_or_explicit_json_is_never_styled() {
        assert_eq!(OutputFormat::select(true, true, true), OutputFormat::Json);
        assert_eq!(OutputFormat::select(false, false, true), OutputFormat::Json);
        for color in [true, false] {
            assert_eq!(
                OutputFormat::select(false, true, color),
                OutputFormat::Terminal { color }
            );
        }
    }
}
