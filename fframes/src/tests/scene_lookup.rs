use std::sync::Mutex;

use crate::{
    AudioMap, AudioTimelineSamples, Duration, FFramesContext, FFramesMode, Frame, Overlap, Scene,
    Scenes, ScenesWithAudio, Svgr, TimeBase, TimelineIndex, VideoSize, resolve_timeline,
};

#[derive(Debug)]
struct Shot<'a> {
    index: usize,
    timing: (usize, usize, usize),
    draws: &'a Mutex<Vec<(usize, usize)>>,
}

impl Scene for Shot<'_> {
    fn duration(&self) -> Duration<'_> {
        Duration::Frames(self.timing.0)
    }

    fn overlap(&self) -> Overlap {
        Overlap::PreviousAndNext {
            previous: self.timing.1 as f32,
            next: self.timing.2 as f32,
        }
    }

    fn render_frame(&self, frame: Frame, _: &FFramesContext) -> Svgr<'_> {
        self.draws.lock().unwrap().push((self.index, frame.index));
        Svgr::empty()
    }
}

fn check(schedule: &[(usize, usize, usize)], trailing: usize, narrowed: bool) {
    let draws = Mutex::new(Vec::new());
    let shots: Vec<_> = schedule
        .iter()
        .copied()
        .chain(std::iter::repeat_n((1, 0, 0), trailing))
        .enumerate()
        .map(|(index, timing)| Shot {
            index,
            timing,
            draws: &draws,
        })
        .collect();
    let scenes = Scenes::from(shots.iter().map(|s| s as &dyn Scene).collect::<Vec<_>>());
    let time_base = TimeBase {
        fps: 1,
        sample_rate: 48_000,
    };
    let resolved = resolve_timeline::<AudioTimelineSamples, _>(
        &Duration::Auto,
        &ScenesWithAudio::new(&scenes),
        &time_base,
        &AudioMap::none(),
        |_| unreachable!(),
    )
    .unwrap();
    let ctx = FFramesContext {
        time_base,
        duration_in_frames: resolved.duration_in_frames,
        current_video_size: VideoSize {
            width: 8,
            height: 8,
        },
        mode: FFramesMode::Renderer,
        scenes: resolved.scenes.as_ref(),
        media_source: None,
        font_source: None,
        abort_signal: None,
    };
    // The public timeline index scans all declarations, independently of the render lookup.
    let index = TimelineIndex::new(1, ctx.duration_in_frames, ctx.scenes);
    for i in (0..=ctx.duration_in_frames).rev().chain([0, 3, usize::MAX]) {
        let expected: Vec<_> = index
            .scenes_at(i)
            .map(|s| (s.index, i - s.frames.start))
            .collect();
        let candidates = ctx.scenes.unwrap().candidates_at(i);
        let count = if narrowed {
            expected.len()
        } else {
            shots.len()
        };
        assert_eq!(candidates.len(), count, "frame {i}");
        let active: Vec<_> = ctx
            .scenes_at(i)
            .map(|(s, _)| (s.index, i - s.start_frame))
            .collect();
        assert_eq!(active, expected, "query at frame {i}");
        let _ = ctx.render_scenes(&Frame::new(i, i, 1));
        let mut calls = draws.lock().unwrap();
        assert_eq!(*calls, expected, "draw at frame {i}");
        calls.clear();
    }
}

#[test]
fn ordered_scenes_only_visit_the_active_window() {
    // Equal starts, equal ends and an empty scene at a cut.
    let schedule = [(2, 0, 1), (2, 1, 0), (0, 0, 0), (2, 0, 0), (0, 1, 0)];
    check(&schedule, 0, false);
    check(&schedule, 64, true);
}

#[test]
fn out_of_order_overlaps_keep_declaration_order() {
    // The fourth scene starts before the third. In the other schedule the
    // first scene ends after the second.
    check(&[(5, 0, 0), (1, 0, 0), (1, 0, 0), (2, 4, 0)], 64, false);
    check(&[(4, 0, 2), (1, 0, 0)], 64, false);
}
