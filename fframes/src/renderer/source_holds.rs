//! The long frames of video files that `inspect` reports: one picture of the file that
//! stays for many frame times, in a part of the file the video plays.

use std::collections::HashMap;
use std::fmt::Write as _;

use fframes_media::FrameHold;

use crate::MediaProvider;
use crate::diagnostics::{SourceUse, VideoApi};

/// The long frames of one file `inspect` lists.
const LISTED_PER_FILE: usize = 10;

/// A long frame of a file and the frames of the video that show it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ShownHold {
    pub file: String,
    pub hold: FrameHold,
    pub first_frame: usize,
    pub last_frame: usize,
    /// Checked frames, or pairs of them, the long frame was found at.
    pub seen: usize,
    /// More long frames of the file that are shown and not listed.
    pub left_out: usize,
}

impl ShownHold {
    pub(crate) fn message(&self) -> String {
        let mut message = format!(
            "\"{}\" holds one frame for {:.2} s at source {:.2} s; the pause is in the file, \
             not a dropped frame",
            self.file, self.hold.seconds, self.hold.start_seconds
        );
        if self.left_out > 0 {
            let _ = write!(
                message,
                " ({} more long frames of this file are shown and not listed)",
                self.left_out
            );
        }
        message
    }
}

/// Follows the video sources from one checked frame to the next. Two checked frames that
/// play the same source give the seconds of the file played between them, so a long frame
/// between two checked frames is found too.
#[derive(Default)]
pub(crate) struct SourceHolds {
    /// Empty for a file that is missing or can not be read.
    scans: HashMap<String, Vec<FrameHold>>,
    previous: Option<(usize, Vec<SourceUse>)>,
    shown: Vec<ShownHold>,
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
            let holds = self.scans.entry(file.clone()).or_insert_with(|| {
                media
                    .and_then(|media| media.resolve_video(file))
                    .and_then(|video| fframes_media::scan_frame_holds(&video.path).ok())
                    .unwrap_or_default()
            });

            let played = self
                .previous
                .as_ref()
                .and_then(|(before, sources)| played_between(*before, sources, frame, fps, source));
            // Without a frame before it that plays the same source, only the second
            // the frame shows is known.
            let (from, to) = played.unwrap_or(((frame, *source_seconds), (frame, *source_seconds)));
            let (low, high) = (from.1.min(to.1), from.1.max(to.1));
            for hold in holds {
                let end_seconds = hold.start_seconds + hold.seconds;
                if hold.start_seconds > high || end_seconds <= low {
                    continue;
                }
                let at = |seconds: f64| {
                    if to.1 == from.1 {
                        return from.0 as f64;
                    }
                    let part = (seconds.clamp(low, high) - from.1) / (to.1 - from.1);
                    from.0 as f64 + part * (to.0 - from.0) as f64
                };
                let (a, b) = (at(hold.start_seconds), at(end_seconds));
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
                    None => self.shown.push(ShownHold {
                        file: file.clone(),
                        hold: *hold,
                        first_frame,
                        last_frame,
                        seen: 1,
                        left_out: 0,
                    }),
                }
            }
        }
        self.previous = Some((frame, sources));
    }

    /// The long frames in the order the video shows them, at most ten of a file. The last
    /// one listed of a file says how many were left out.
    pub(crate) fn finish(self) -> Vec<ShownHold> {
        let mut listed: Vec<ShownHold> = Vec::new();
        for shown in self.shown {
            let mut of_file = listed.iter_mut().filter(|listed| listed.file == shown.file);
            match of_file.nth(LISTED_PER_FILE - 1) {
                Some(last) => last.left_out += 1,
                None => listed.push(shown),
            }
        }
        listed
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
    let mut a = a.clone();
    if let (
        SourceUse::Video { source_seconds, .. },
        SourceUse::Video {
            source_seconds: other,
            ..
        },
    ) = (&mut a, b)
    {
        *source_seconds = *other;
    }
    a == *b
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

    /// Checks every `step` frames of `frames` like `inspect --every`.
    fn inspect(
        holds: &[(f64, f64)],
        frames: std::ops::Range<usize>,
        step: usize,
        source: impl Fn(usize) -> SourceUse,
    ) -> Vec<ShownHold> {
        let holds = holds
            .iter()
            .map(|&(start_seconds, seconds)| FrameHold {
                start_seconds,
                seconds,
            })
            .collect();
        let mut tracker = SourceHolds {
            scans: HashMap::from([("a.mov".to_owned(), holds)]),
            ..Default::default()
        };
        for frame in frames.step_by(step) {
            tracker.visit(frame, FPS, vec![source(frame)], None);
        }
        tracker.finish()
    }

    #[test]
    fn a_hold_between_two_checked_frames_is_found_with_its_frames() {
        // the clip starts at 3.0 s of the file: 4.03 s is frame 30.9, 4.58 s is frame 47.4
        let source = |frame| clip("a.mov", 3.0, frame, 1.0, false);
        for step in [1, 7, 30, 60] {
            let found = inspect(&[(4.03, 0.55)], 0..300, step, source);
            assert_eq!(found.len(), 1, "every {step} frames");
            assert_eq!(
                found[0].message(),
                "\"a.mov\" holds one frame for 0.55 s at source 4.03 s; the pause is in the \
                 file, not a dropped frame"
            );
            assert_eq!(
                (found[0].first_frame, found[0].last_frame),
                (30, 48),
                "every {step} frames"
            );
        }
    }

    #[test]
    fn speed_and_reverse_map_the_hold_to_the_frames_that_show_it() {
        // at 2x from 0 s, the hold 4.0..5.0 s of the file is on frames 60..75
        let fast = |frame| clip("a.mov", 0.0, frame, 2.0, false);
        let found = inspect(&[(4.0, 1.0)], 0..200, 8, fast);
        assert_eq!((found[0].first_frame, found[0].last_frame), (60, 75));

        // backwards from 20 s: 5.0 s is frame 450, 4.0 s is frame 480
        let reversed = |frame| clip("a.mov", 0.0, frame, 1.0, true);
        let found = inspect(&[(4.0, 1.0)], 0..600, 8, reversed);
        assert_eq!((found[0].first_frame, found[0].last_frame), (450, 480));
    }

    #[test]
    fn holds_the_video_does_not_play_are_not_reported() {
        // the video plays 10..13 s of the file
        let source = |frame| clip("a.mov", 10.0, frame, 1.0, false);
        assert_eq!(inspect(&[(4.0, 1.0), (13.5, 1.0)], 0..90, 8, source), []);

        // a loop of 2 s: between frame 56 (1.87 s) and frame 64 (0.13 s) the file is not
        // played from 0.13 s to 1.87 s
        let source = |frame: usize| clip("a.mov", 0.0, frame % 60, 1.0, false);
        assert_eq!(inspect(&[(1.0, 0.5)], 56..72, 8, source), []);
    }

    #[test]
    fn a_file_with_many_holds_lists_ten_and_counts_the_rest() {
        // a screen recording: a long frame every second, 20 of them are played in 20 s
        let recorded: Vec<(f64, f64)> = (0..25).map(|second| (f64::from(second), 0.3)).collect();
        let source = |frame| clip("a.mov", 0.0, frame, 1.0, false);
        let found = inspect(&recorded, 0..600, 8, source);

        assert_eq!(found.len(), LISTED_PER_FILE);
        assert_eq!(found[8].left_out, 0);
        assert!(
            found[9]
                .message()
                .ends_with("(10 more long frames of this file are shown and not listed)")
        );
    }
}
