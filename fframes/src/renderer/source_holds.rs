//! The long frames of video files that `inspect` reports: one picture of the file that
//! stays for many frame times, in a part of the file the video plays.

use std::collections::HashMap;

use fframes_media::{FrameHold, FrameHoldScan};

use crate::MediaProvider;
use crate::diagnostics::{Diagnostic, SourceUse, VideoApi};

/// The findings of one file `inspect` lists before it sums up the rest.
const LISTED_PER_FILE: usize = 10;

/// A long frame of a file and the frames of the video that show it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HoldFinding {
    pub key: String,
    pub message: String,
    pub first_frame: usize,
    pub last_frame: usize,
    /// Checked frames, or pairs of them, the long frame was found at.
    pub seen: usize,
}

struct Shown {
    file: String,
    hold: FrameHold,
    nominal_seconds: f64,
    first_frame: usize,
    last_frame: usize,
    seen: usize,
}

/// Follows the video sources from one checked frame to the next. Two checked frames that
/// play the same source give the seconds of the file played between them, so a long frame
/// between two checked frames is found too.
#[derive(Default)]
pub(crate) struct SourceHolds {
    /// `None` for a file that is missing or can not be read.
    scans: HashMap<String, Option<FrameHoldScan>>,
    previous: Option<(usize, Vec<SourceUse>)>,
    shown: Vec<Shown>,
}

impl SourceHolds {
    /// The sources of the next checked frame. Frames come in rising order.
    pub(crate) fn visit<'m>(
        &mut self,
        frame: usize,
        fps: usize,
        sources: Vec<SourceUse>,
        media: Option<&'m dyn MediaProvider<'m>>,
    ) {
        for source in &sources {
            let SourceUse::Video {
                file,
                source_seconds,
                api,
                ..
            } = source
            else {
                continue;
            };
            // A fixed second of a file is a still: how long the file shows it is not seen.
            if *api == VideoApi::At {
                continue;
            }
            let scan = self.scans.entry(file.clone()).or_insert_with(|| {
                let path = &media?.resolve_video(file)?.path;
                fframes_media::scan_frame_holds(path)
                    .inspect_err(|error| {
                        crate::log!("Can not read the frame times of {file}: {error:?}");
                    })
                    .ok()
            });
            let Some(scan) = scan.as_ref().filter(|scan| !scan.holds.is_empty()) else {
                continue;
            };

            let played = self
                .previous
                .as_ref()
                .and_then(|(before, sources)| played_between(*before, sources, frame, fps, source));
            // Without a frame before it that plays the same source, only the second
            // the frame shows is known.
            let (from, to) = played.unwrap_or(((frame, *source_seconds), (frame, *source_seconds)));
            let (low, high) = (from.1.min(to.1), from.1.max(to.1));
            for hold in scan.between(low, high) {
                let at = |seconds: f64| {
                    if to.1 == from.1 {
                        return from.0 as f64;
                    }
                    let part = (seconds.clamp(low, high) - from.1) / (to.1 - from.1);
                    from.0 as f64 + part * (to.0 - from.0) as f64
                };
                let (a, b) = (at(hold.start_seconds), at(hold.end_seconds()));
                let first_frame = a.min(b).floor() as usize;
                let last_frame = (a.max(b).ceil() as usize).max(first_frame);
                match self
                    .shown
                    .iter_mut()
                    .find(|shown| shown.file == *file && shown.hold == *hold)
                {
                    Some(shown) => {
                        shown.first_frame = shown.first_frame.min(first_frame);
                        shown.last_frame = shown.last_frame.max(last_frame);
                        shown.seen += 1;
                    }
                    None => self.shown.push(Shown {
                        file: file.clone(),
                        hold: *hold,
                        nominal_seconds: scan.nominal_seconds,
                        first_frame,
                        last_frame,
                        seen: 1,
                    }),
                }
            }
        }
        self.previous = Some((frame, sources));
    }

    /// One finding for each long frame, the longest ten of a file. A file with more gets
    /// one finding for the rest.
    pub(crate) fn finish(mut self) -> Vec<HoldFinding> {
        let mut findings = Vec::new();
        let mut files: Vec<String> = self.shown.iter().map(|shown| shown.file.clone()).collect();
        files.sort_unstable();
        files.dedup();

        for file in files {
            let (mut shown, rest): (Vec<Shown>, Vec<Shown>) = std::mem::take(&mut self.shown)
                .into_iter()
                .partition(|shown| shown.file == file);
            self.shown = rest;
            shown.sort_by(|a, b| b.hold.seconds.total_cmp(&a.hold.seconds));

            let more = shown.split_off(shown.len().min(LISTED_PER_FILE));
            let many = !more.is_empty();
            for shown in &shown {
                let diagnostic = Diagnostic::SourceFrameHold {
                    file: file.clone(),
                    source_seconds: shown.hold.start_seconds,
                    hold_seconds: shown.hold.seconds,
                    nominal_seconds: shown.nominal_seconds,
                };
                let mut message = diagnostic.to_string();
                if many {
                    message.push_str(" (one of many, see the summary of this file)");
                }
                findings.push(HoldFinding {
                    key: diagnostic.group_key(),
                    message,
                    first_frame: shown.first_frame,
                    last_frame: shown.last_frame,
                    seen: shown.seen,
                });
            }
            if let (Some(first), Some(last), Some(longest)) = (
                more.iter().map(|shown| shown.first_frame).min(),
                more.iter().map(|shown| shown.last_frame).max(),
                more.first(),
            ) {
                let total = self.scans.get(&file).and_then(Option::as_ref);
                findings.push(HoldFinding {
                    key: format!("source_frame_holds:{file}"),
                    message: format!(
                        "\"{file}\" holds +{} more frames in the parts the video plays, up to \
                         {:.2} s each ({} long frames in the whole file). A file with this \
                         many has a variable frame rate, like a screen recording: the pauses \
                         are in the file",
                        more.len(),
                        longest.hold.seconds,
                        total.map_or(0, |scan| scan.holds.len()),
                    ),
                    first_frame: first,
                    last_frame: last,
                    seen: more.iter().map(|shown| shown.seen).sum(),
                });
            }
        }
        findings
    }
}

/// The frame and the second of the file of the checked frame before `frame` and of
/// `frame`, when both play `now` and the file ran from one to the other without a jump (a
/// loop that starts again, a scene that shows the same clip twice).
fn played_between(
    before: usize,
    sources: &[SourceUse],
    frame: usize,
    fps: usize,
    now: &SourceUse,
) -> Option<((usize, f64), (usize, f64))> {
    let SourceUse::Video {
        source_seconds: to,
        speed,
        reverse,
        ..
    } = now
    else {
        return None;
    };
    let from = sources.iter().find_map(|source| match source {
        SourceUse::Video { source_seconds, .. } if same_player(source, now) => {
            Some(*source_seconds)
        }
        _ => None,
    })?;

    let frame_seconds = speed.max(0.001) / fps.max(1) as f64;
    let expected = (frame - before) as f64 * frame_seconds;
    let moved = if *reverse { from - to } else { to - from };
    // A reversed clip stays on its first second at the end, the decoder of a looping one
    // wraps at the length of the file: a few frames of difference are the same play.
    ((moved - expected).abs() <= 2.0 * frame_seconds + expected * 0.01)
        .then_some(((before, from), (frame, *to)))
}

/// The same clip or synced source at another second of the file.
fn same_player(a: &SourceUse, b: &SourceUse) -> bool {
    match (a, b) {
        (
            SourceUse::Video {
                file,
                speed,
                api,
                clip_start,
                clip_end,
                at,
                looping,
                reverse,
                source_seconds: _,
            },
            SourceUse::Video {
                file: other_file,
                speed: other_speed,
                api: other_api,
                clip_start: other_clip_start,
                clip_end: other_clip_end,
                at: other_at,
                looping: other_looping,
                reverse: other_reverse,
                source_seconds: _,
            },
        ) => {
            file == other_file
                && speed == other_speed
                && api == other_api
                && clip_start == other_clip_start
                && clip_end == other_clip_end
                && at == other_at
                && looping == other_looping
                && reverse == other_reverse
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FPS: usize = 30;

    fn clip(file: &str, start: f64, frame: usize, speed: f64, reverse: bool) -> SourceUse {
        let played = frame as f64 / FPS as f64 * speed;
        SourceUse::Video {
            file: file.to_owned(),
            source_seconds: if reverse {
                start + 20.0 - played
            } else {
                start + played
            },
            speed,
            api: VideoApi::Clip,
            clip_start: Some(start),
            clip_end: reverse.then_some(start + 20.0),
            at: Some(0.0),
            looping: false,
            reverse,
        }
    }

    fn holds(file: &str, holds: &[(f64, f64)]) -> SourceHolds {
        let scan = FrameHoldScan {
            nominal_seconds: 1.0 / 30.0,
            frames: 900,
            holds: holds
                .iter()
                .map(|&(start_seconds, seconds)| FrameHold {
                    start_seconds,
                    seconds,
                })
                .collect(),
        };
        SourceHolds {
            scans: HashMap::from([(file.to_owned(), Some(scan))]),
            ..Default::default()
        }
    }

    /// Checks every `step` frames of `frames` like `inspect --every`.
    fn inspect(
        mut tracker: SourceHolds,
        frames: std::ops::Range<usize>,
        step: usize,
        source: impl Fn(usize) -> Vec<SourceUse>,
    ) -> Vec<HoldFinding> {
        for frame in frames.step_by(step) {
            tracker.visit(frame, FPS, source(frame), None);
        }
        tracker.finish()
    }

    #[test]
    fn a_hold_between_two_checked_frames_is_found_with_its_frames() {
        // the clip starts at 3.0 s of the file: 4.03 s is frame 30.9, 4.58 s is frame 47.4
        let source = |frame| vec![clip("IMG_1495.MOV", 3.0, frame, 1.0, false)];
        for step in [1, 7, 30, 60] {
            let findings = inspect(holds("IMG_1495.MOV", &[(4.03, 0.55)]), 0..300, step, source);
            assert_eq!(findings.len(), 1, "every {step} frames");
            let finding = &findings[0];
            assert_eq!(
                finding.message,
                "\"IMG_1495.MOV\" holds one frame for 0.55 s at source 4.03 s (a normal frame \
                 is 0.033 s); the pause is in the file, not a dropped frame"
            );
            assert_eq!(
                (finding.first_frame, finding.last_frame),
                (30, 48),
                "every {step} frames"
            );
        }
    }

    #[test]
    fn speed_and_reverse_map_the_hold_to_the_frames_that_show_it() {
        // at 2x from 0 s, the hold 4.0..5.0 s of the file is on frames 60..75
        let fast = |frame| vec![clip("a.mov", 0.0, frame, 2.0, false)];
        let findings = inspect(holds("a.mov", &[(4.0, 1.0)]), 0..200, 8, fast);
        assert_eq!((findings[0].first_frame, findings[0].last_frame), (60, 75));

        // backwards from 20 s: 5.0 s is frame 450, 4.0 s is frame 480
        let reversed = |frame| vec![clip("a.mov", 0.0, frame, 1.0, true)];
        let findings = inspect(holds("a.mov", &[(4.0, 1.0)]), 0..600, 8, reversed);
        assert_eq!(
            (findings[0].first_frame, findings[0].last_frame),
            (450, 480)
        );
    }

    #[test]
    fn holds_outside_the_played_part_are_not_reported() {
        let source = |frame| vec![clip("a.mov", 10.0, frame, 1.0, false)];
        // the video plays 10..13 s of the file
        let findings = inspect(holds("a.mov", &[(4.0, 1.0), (13.5, 1.0)]), 0..90, 8, source);
        assert_eq!(findings, []);
    }

    #[test]
    fn a_jump_of_the_source_is_not_a_played_part() {
        // a loop of 2 s: between frame 56 (1.87 s) and frame 64 (0.13 s) the file is not
        // played from 0.13 s to 1.87 s
        let source = |frame: usize| vec![clip("a.mov", 0.0, frame % 60, 1.0, false)];
        let findings = inspect(holds("a.mov", &[(1.0, 0.5)]), 56..72, 8, source);
        assert_eq!(findings, []);

        // a still of a long frame is a still
        let still = |_| {
            vec![SourceUse::Video {
                file: "a.mov".to_owned(),
                source_seconds: 1.2,
                speed: 0.0,
                api: VideoApi::At,
                clip_start: None,
                clip_end: None,
                at: None,
                looping: false,
                reverse: false,
            }]
        };
        assert_eq!(inspect(holds("a.mov", &[(1.0, 0.5)]), 0..60, 8, still), []);
    }

    #[test]
    fn a_file_with_many_holds_lists_the_longest_and_sums_up_the_rest() {
        // a screen recording: a long frame every second, the one at 7 s is the longest
        let recorded: Vec<(f64, f64)> = (0..25)
            .map(|second| (f64::from(second), if second == 7 { 0.9 } else { 0.3 }))
            .collect();
        let source = |frame| vec![clip("screen.mov", 0.0, frame, 1.0, false)];
        let findings = inspect(holds("screen.mov", &recorded), 0..600, 8, source);

        assert_eq!(findings.len(), LISTED_PER_FILE + 1);
        assert!(findings[0].message.contains("for 0.90 s at source 7.00 s"));
        assert!(
            findings[0]
                .message
                .ends_with("(one of many, see the summary of this file)")
        );
        let summary = findings.last().unwrap();
        // 20 of the 25 are played in 20 s
        assert!(
            summary.message.starts_with(
                "\"screen.mov\" holds +10 more frames in the parts the video plays, up to 0.30 s \
                 each (25 long frames in the whole file)"
            ),
            "{}",
            summary.message
        );
        assert!(summary.message.contains("variable frame rate"));
    }
}
