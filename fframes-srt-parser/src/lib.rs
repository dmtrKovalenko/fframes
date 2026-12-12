//! `SubRip` (`.srt`) subtitle parsing, used by `fframes` for `CaptionTrack::from_srt`.
//!
//! A cue is an optional number line, a `00:00:01,000 --> 00:00:02,500` timing line and its
//! text lines. Text is kept raw, like `WebVTT` payloads: inline tags such as `<i>` are left
//! for a renderer to interpret.

use std::fmt;

/// A malformed line in a `SubRip` document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrtError {
    /// The 1-based line the error occurs on.
    pub line: usize,
    pub message: String,
}

impl fmt::Display for SrtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SRT line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for SrtError {}

/// One cue of a `SubRip` document.
#[derive(Debug, Clone, PartialEq)]
pub struct SrtCue {
    /// The cue number as written. `SubRip` numbers are not guaranteed to be unique.
    pub number: Option<String>,
    /// Start time in seconds.
    pub start: f64,
    /// End time in seconds.
    pub end: f64,
    /// The cue's text lines joined with `\n`, markup kept as written.
    pub text: String,
}

/// Whether a document without a `WEBVTT` header or JSON object looks like `SubRip`:
/// its first line is a cue number or a timing line.
pub fn looks_like_srt(content: &str) -> bool {
    lines(content)
        .into_iter()
        .map(clean)
        .find(|line| !line.is_empty())
        .is_some_and(|line| is_cue_number(line) || is_timing(line))
}

/// Parse every cue in document order. Errors name the 1-based line they occur on.
/// Cues without text are dropped, as `WebVTT` spacer cues are. Blank lines inside the text
/// of a cue are dropped too: real files have them, and players read on to the next cue.
pub fn parse(content: &str) -> Result<Vec<SrtCue>, SrtError> {
    let lines = lines(content);
    let mut cues = Vec::new();
    let mut index = 0;
    while index < lines.len() {
        let line = clean(lines[index]);
        if line.is_empty() {
            index += 1;
            continue;
        }
        let number = if is_timing(line) {
            None
        } else if is_cue_number(line) {
            index += 1;
            if !lines.get(index).is_some_and(|next| is_timing(next)) {
                return Err(error(
                    index + 1,
                    "expected a timing line such as `00:00:01,000 --> 00:00:02,000` after the cue number",
                ));
            }
            Some(line.to_owned())
        } else {
            return Err(error(
                index + 1,
                format!("expected a cue number or a timing line, found `{line}`"),
            ));
        };
        let (start, end) = parse_timing(clean(lines[index]), index + 1)?;
        index += 1;

        let mut text = String::new();
        while index < lines.len() && !starts_cue(&lines, index) {
            let text_line = lines[index].trim_end();
            if !clean(text_line).is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(text_line);
            }
            index += 1;
        }
        if !text.is_empty() {
            cues.push(SrtCue {
                number,
                start,
                end,
                text,
            });
        }
    }
    Ok(cues)
}

/// Whether the line at `index`, which follows a timing line, ends the text of that cue: a cue
/// number followed by a timing line, or a timing line after a blank line. Any other line is
/// text, so a missing blank line between cues does not merge them and a number is valid text.
fn starts_cue(lines: &[&str], index: usize) -> bool {
    let timing = |index: usize| lines.get(index).is_some_and(|line| is_timing(line));
    (is_cue_number(clean(lines[index])) && timing(index + 1))
        || (timing(index) && clean(lines[index - 1]).is_empty())
}

/// Split on `\n`, `\r\n` or a lone `\r`. Line `n` of the document is at index `n - 1`.
fn lines(content: &str) -> Vec<&str> {
    content
        .split("\r\n")
        .flat_map(|part| part.split(['\r', '\n']))
        .collect()
}

/// Trim whitespace and byte order marks, which some tools write after leading blank lines.
fn clean(line: &str) -> &str {
    line.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn is_cue_number(line: &str) -> bool {
    !line.is_empty() && line.bytes().all(|byte| byte.is_ascii_digit())
}

/// A timing line has an arrow after something that starts like a timestamp.
fn is_timing(line: &str) -> bool {
    line.split_once("-->")
        .is_some_and(|(start, _)| clean(start).starts_with(|c: char| c.is_ascii_digit()))
}

fn parse_timing(line: &str, line_number: usize) -> Result<(f64, f64), SrtError> {
    let (start, rest) = line
        .split_once("-->")
        .expect("timing lines contain an arrow");
    // Anything after the end time is legacy SubRip positioning (`X1:… Y1:…`), ignored here.
    let end = rest.split_whitespace().next().unwrap_or_default();
    let start = parse_timestamp(start.trim(), line_number)?;
    let end = parse_timestamp(end, line_number)?;
    if end < start {
        return Err(error(line_number, "cue ends before it starts"));
    }
    Ok((start, end))
}

/// `HH:MM:SS,mmm`. Also accepts `.` before the fraction, one to three fraction digits or no
/// fraction at all, any number of hour digits, and `MM:SS,mmm` without hours.
fn parse_timestamp(value: &str, line_number: usize) -> Result<f64, SrtError> {
    let invalid = || {
        error(
            line_number,
            format!("invalid timestamp `{value}`, expected `HH:MM:SS,mmm`"),
        )
    };
    let (clock, fraction) = value.split_once([',', '.']).unwrap_or((value, "0"));
    if fraction.is_empty()
        || fraction.len() > 3
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(invalid());
    }
    let fraction_milliseconds =
        fraction.parse::<u64>().map_err(|_| invalid())? * 10u64.pow(3 - fraction.len() as u32);

    let parts = clock.split(':').collect::<Vec<_>>();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [hours, minutes, seconds] => (*hours, *minutes, *seconds),
        [minutes, seconds] => ("0", *minutes, *seconds),
        _ => return Err(invalid()),
    };
    let number = |part: &str, two_digits: bool| -> Result<u64, SrtError> {
        if part.is_empty()
            || (two_digits && part.len() != 2)
            || !part.bytes().all(|byte| byte.is_ascii_digit())
        {
            return Err(invalid());
        }
        part.parse().map_err(|_| invalid())
    };
    let hours = number(hours, false)?;
    let minutes = number(minutes, true)?;
    let seconds = number(seconds, true)?;
    if minutes >= 60 || seconds >= 60 {
        return Err(invalid());
    }
    let milliseconds = hours
        .checked_mul(3_600_000)
        .and_then(|value| {
            value.checked_add((minutes * 60 + seconds) * 1000 + fraction_milliseconds)
        })
        .ok_or_else(invalid)?;
    Ok(milliseconds as f64 / 1000.0)
}

fn error(line: usize, message: impl Into<String>) -> SrtError {
    SrtError {
        line,
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cue(number: Option<&str>, start: f64, end: f64, text: &str) -> SrtCue {
        SrtCue {
            number: number.map(str::to_owned),
            start,
            end,
            text: text.to_owned(),
        }
    }

    fn error_message(content: &str) -> String {
        parse(content).unwrap_err().to_string()
    }

    #[test]
    fn parses_numbered_cues_and_multiline_text() {
        let cues = parse(
            "1\n00:00:01,000 --> 00:00:02,500\nFirst line\nSecond line\n\n\
             2\n00:00:03,000 --> 00:00:04,000\nNext\n",
        )
        .unwrap();
        assert_eq!(
            cues,
            [
                cue(Some("1"), 1.0, 2.5, "First line\nSecond line"),
                cue(Some("2"), 3.0, 4.0, "Next"),
            ]
        );
    }

    #[test]
    fn handles_bom_crlf_lone_cr_and_trailing_whitespace() {
        let expected = [
            cue(Some("1"), 0.5, 1.0, "Hello\nworld"),
            cue(Some("2"), 2.0, 3.0, "Again"),
        ];
        for document in [
            "\u{feff}1\r\n00:00:00,500 --> 00:00:01,000\r\nHello  \r\nworld\r\n\r\n2\r\n00:00:02,000 --> 00:00:03,000\r\nAgain\r\n",
            "1\r00:00:00,500 --> 00:00:01,000\rHello\rworld\r\r2\r00:00:02,000 --> 00:00:03,000\rAgain",
            "\n\n1\n00:00:00,500 --> 00:00:01,000\nHello\nworld\n \t\n\n\n2\n00:00:02,000 --> 00:00:03,000\nAgain\n\n\n",
            "\n\u{feff}1\n00:00:00,500 --> 00:00:01,000\nHello\nworld\n\n2\n00:00:02,000 --> 00:00:03,000\nAgain\n",
        ] {
            assert_eq!(parse(document).unwrap(), expected, "{document:?}");
        }
    }

    #[test]
    fn keeps_overlapping_and_out_of_order_cues_in_document_order() {
        let cues = parse(
            "1\n00:00:01,000 --> 00:00:05,000\nNarrator\n\n\
             2\n00:00:02,000 --> 00:00:03,000\nOverlaps\n\n\
             3\n00:00:00,000 --> 00:00:00,800\nEarlier\n",
        )
        .unwrap();
        assert_eq!(
            cues.iter().map(|cue| cue.start).collect::<Vec<_>>(),
            [1.0, 2.0, 0.0]
        );
    }

    #[test]
    fn accepts_common_timestamp_variants() {
        let cues = parse(
            "00:00:01.250 --> 00:00:02,5 X1:10 X2:20 Y1:30 Y2:40\nNo number, dot, short fraction\n\n\
             7\n01:02:03,004 --> 101:00:00,000\nLong hours\n\n\
             8\n00:05,000 --> 00:06,000\nNo hours\n\n\
             9\n00:00:07 --> 00:00:08\nNo fraction\n",
        )
        .unwrap();
        assert_eq!(
            cues[0],
            cue(None, 1.25, 2.5, "No number, dot, short fraction")
        );
        assert_eq!(cues[1].start, 3723.004);
        assert_eq!(cues[1].end, 363_600.0);
        assert_eq!((cues[2].start, cues[2].end), (5.0, 6.0));
        assert_eq!((cues[3].start, cues[3].end), (7.0, 8.0));
    }

    #[test]
    fn keeps_raw_markup_and_numeric_text_lines() {
        let cues = parse("1\n00:00:01,000 --> 00:00:02,000\n<i>The year</i>\n1984\n").unwrap();
        assert_eq!(cues, [cue(Some("1"), 1.0, 2.0, "<i>The year</i>\n1984")]);
    }

    #[test]
    fn splits_cues_that_have_no_blank_line_between_them() {
        let cues = parse(
            "1\n00:00:01,000 --> 00:00:02,000\nA\n2\n00:00:03,000 --> 00:00:04,000\n\
             3\n00:00:05,000 --> 00:00:06,000\nC\n",
        )
        .unwrap();
        assert_eq!(
            cues,
            [cue(Some("1"), 1.0, 2.0, "A"), cue(Some("3"), 5.0, 6.0, "C")]
        );
    }

    #[test]
    fn reads_over_blank_lines_inside_cue_text() {
        let cues = parse(
            "1\n00:00:01,000 --> 00:00:02,000\nA\n\nstill the first cue\n\n1984\n\n\
             00:00:03,000 --> 00:00:04,000\nA --> B\n",
        )
        .unwrap();
        assert_eq!(
            cues,
            [
                cue(Some("1"), 1.0, 2.0, "A\nstill the first cue\n1984"),
                cue(None, 3.0, 4.0, "A --> B"),
            ]
        );
    }

    #[test]
    fn drops_cues_without_text_and_allows_instant_cues() {
        let cues = parse(
            "1\n00:00:01,000 --> 00:00:02,000\n\n\
             2\n00:00:03,000 --> 00:00:03,000\nInstant\n",
        )
        .unwrap();
        assert_eq!(cues, [cue(Some("2"), 3.0, 3.0, "Instant")]);
        assert_eq!(parse("").unwrap(), []);
        assert_eq!(parse("\u{feff}\r\n\r\n").unwrap(), []);
    }

    #[test]
    fn rejects_malformed_lines_with_their_line_number() {
        for (document, expected) in [
            (
                "Hello\n",
                "SRT line 1: expected a cue number or a timing line",
            ),
            ("1\nHello\n", "SRT line 2: expected a timing line"),
            ("1\n", "SRT line 2: expected a timing line"),
            (
                "1\n\n00:00:01,000 --> 00:00:02,000\nx\n",
                "SRT line 2: expected a timing line",
            ),
            (
                "1\n00:00:01,x --> 00:00:02,000\nx\n",
                "SRT line 2: invalid timestamp `00:00:01,x`",
            ),
            (
                "1\n00:00:01,000 -->\nx\n",
                "SRT line 2: invalid timestamp ``",
            ),
            (
                "1\n00:00:01,0000 --> 00:00:02,000\nx\n",
                "invalid timestamp",
            ),
            (
                "1\n00:61:01,000 --> 00:62:02,000\nx\n",
                "invalid timestamp `00:61:01,000`",
            ),
            ("1\n00:00:1,000 --> 00:00:02,000\nx\n", "invalid timestamp"),
            (
                "1\n-00:00:01,000 --> 00:00:02,000\nx\n",
                "SRT line 2: expected a timing line",
            ),
            ("1\n0:0:0:1,000 --> 00:00:02,000\nx\n", "invalid timestamp"),
            (
                "1\n00:00:05,000 --> 00:00:02,000\nx\n",
                "SRT line 2: cue ends before it starts",
            ),
            (
                "1\n00:00:01,000 --> 00:00:02,000\nOne\n\n00:00:03,000 --> 4\nx\n",
                "SRT line 5: invalid timestamp `4`",
            ),
        ] {
            let message = error_message(document);
            assert!(message.contains(expected), "{document:?}: {message}");
        }
    }

    #[test]
    fn detects_srt_by_its_first_line() {
        assert!(looks_like_srt("\n\n1\n00:00:01,000 --> 00:00:02,000\nx"));
        assert!(looks_like_srt("00:00:01,000 --> 00:00:02,000\nx"));
        assert!(!looks_like_srt("Hello\n00:00:01,000 --> 00:00:02,000"));
        assert!(!looks_like_srt("--> not a timing line"));
        assert!(!looks_like_srt(""));
    }
}
