//! Scene boundaries at rates that do not divide the length of a card.
#![cfg(not(target_arch = "wasm32"))]

use fframes::{
    AudioMap, Clip, Duration, FFramesContext, Frame, Overlap, Previewer, RenderOptions, Scene,
    Scenes, Svgr, TimelineIndex, Video,
};

#[derive(Debug, Clone, Copy)]
enum Card {
    Timed(f32),
    Independent,
    TwoFrames,
    Expression,
    Overlapping,
}

impl Scene for Card {
    fn duration(&self) -> Duration<'_> {
        match *self {
            Self::Timed(seconds) => Duration::Seconds(seconds),
            Self::Independent => Clip::new("clip.mp4", 0.0..0.25).duration(),
            Self::TwoFrames => Duration::Frames(2),
            Self::Expression => Duration::Seconds(0.5) - Duration::Seconds(0.25),
            Self::Overlapping => Duration::Seconds(0.25),
        }
    }

    fn use_cumulative_seconds(&self) -> bool {
        !matches!(self, Self::Independent)
    }

    fn overlap(&self) -> Overlap {
        if matches!(self, Self::Overlapping) {
            Overlap::Previous(0.1)
        } else {
            Overlap::None
        }
    }

    fn render_frame(&self, _: Frame, _: &FFramesContext) -> Svgr<'_> {
        unreachable!()
    }
}

struct Film<'a>(&'a [Card]);

impl Video for Film<'_> {
    const FPS: usize = 30;
    const WIDTH: usize = 64;
    const HEIGHT: usize = 48;

    fn duration(&self) -> Duration<'_> {
        Duration::Auto
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn define_scenes(&self) -> Scenes<'_> {
        Scenes::from(
            self.0
                .iter()
                .map(|card| card as &dyn Scene)
                .collect::<Vec<_>>(),
        )
    }

    fn render_frame<'a>(&'a self, _: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        unreachable!()
    }
}

fn timeline(cards: &[Card], override_fps: Option<usize>) -> TimelineIndex {
    let options = RenderOptions {
        override_fps,
        ..Default::default()
    };
    Previewer::new(&Film(cards), &options)
        .unwrap()
        .timeline()
        .clone()
}

fn lengths(cards: &[Card]) -> Vec<usize> {
    timeline(cards, None)
        .scenes
        .iter()
        .map(|scene| scene.frames.len())
        .collect()
}

#[test]
fn each_cut_follows_the_elapsed_time_at_the_effective_rate() {
    for (rate, fps) in [(None, 30), (Some(24), 24)] {
        let index = timeline(&[Card::Timed(0.512); 42], rate);
        let cut = |i| i * 512 * fps / 1000;
        for (i, scene) in index.scenes.iter().enumerate() {
            assert_eq!(scene.frames, cut(i)..cut(i + 1));
        }
        assert_eq!(index.duration_in_frames, cut(42));
    }
}

#[test]
fn only_adjacent_selected_seconds_share_fractional_frames() {
    let quarter = Card::Timed(0.25);
    for (separator, length) in [
        (Card::Independent, 7),
        (Card::TwoFrames, 2),
        (Card::Expression, 8),
        (Card::Timed(-0.25), 0),
        (Card::Timed(f32::NAN), 0),
    ] {
        assert_eq!(
            lengths(&[quarter, separator, quarter, quarter]),
            [7, length, 7, 8]
        );
    }
    assert_eq!(lengths(&[quarter, Card::Timed(0.), quarter]), [7, 0, 8]);
    assert_eq!(
        timeline(&[Card::Independent; 2], None).duration_in_frames,
        14
    );
}

#[test]
fn overlap_uses_the_same_number_of_frames_after_the_cut_is_resolved() {
    let index = timeline(&[Card::Timed(0.25), Card::Overlapping], None);
    assert_eq!(index.scenes[0].frames, 0..7);
    assert_eq!(index.scenes[1].frames, 4..15);
    assert_eq!(index.duration_in_frames, 15);
}

#[test]
fn a_run_of_subframe_scenes_can_fill_whole_frames() {
    assert_eq!(lengths(&[Card::Timed(0.02); 5]), [0, 1, 0, 1, 1]);
}

#[test]
fn the_running_total_must_fit_even_when_each_scene_fits() {
    let half = (1_u128 << (usize::BITS - 1)) as f32;
    let options = RenderOptions {
        override_fps: Some(1),
        ..Default::default()
    };
    for (cards, index) in [
        (&[Card::Timed(f32::MAX)][..], 0),
        (&[Card::Timed(f32::INFINITY)][..], 0),
        (&[Card::Timed(half); 2][..], 1),
    ] {
        let error = Previewer::new(&Film(cards), &options)
            .err()
            .expect("unrepresentable scene boundary")
            .to_string();
        assert!(error.contains(&format!("scene #{index}")), "{error}");
        assert!(error.contains("1 fps"), "{error}");
    }
}
