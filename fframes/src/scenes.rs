use crate::{AudioMap, Svgr};
use std::fmt::Debug;

pub enum Overlap {
    Previous(f32),
    Next(f32),
    PreviousAndNext { previous: f32, next: f32 },
    None,
}

/// The number of whole frames in `seconds` at `fps`.
pub fn seconds_to_frames(seconds: &f32, fps: usize) -> usize {
    crate::time_base::seconds_to_frames(f64::from(*seconds), fps)
}

impl Overlap {
    pub(crate) fn to_frames(&self, fps: usize) -> (usize, usize) {
        match self {
            Overlap::Previous(sec) => (seconds_to_frames(sec, fps), 0),
            Overlap::Next(sec) => (0, seconds_to_frames(sec, fps)),
            Overlap::PreviousAndNext { previous, next } => (
                seconds_to_frames(previous, fps),
                seconds_to_frames(next, fps),
            ),
            Overlap::None => (0, 0),
        }
    }
}

#[derive(Debug, Clone, Copy)]
/// Represents current scene position and duration within a video.
pub struct SceneInfo {
    /// Resolved duration of scene in frames. The `frame.index` is always < `frame.scene_info.duration_in_frames`
    pub duration_in_frames: usize,
    /// The index of the scene in a video
    pub index: usize,
    /// The total amount of scenes in a video
    pub total_scenes_in_video: usize,
    /// If `true` then this scene is defined last in the video.
    pub is_last: bool,
    /// The start frame index of the scene
    pub start_frame: usize,
    /// The end frame index of the scene
    pub end_frame: usize,
}

#[allow(unused_variables)]
pub trait Scene: Debug + Sync + Send {
    fn duration(&self) -> crate::Duration<'_>;

    /// Share fractional frames with adjacent scenes that also return `true`.
    ///
    /// For a run of scenes with finite, nonnegative [`crate::Duration::Seconds`],
    /// the timeline adds their seconds before converting each cut to a frame.
    /// For example, two 0.25 s cards at 30 fps last 7 and 8 frames instead of
    /// 7 each. A positive infinite duration or a total that cannot fit the
    /// frame counter returns an error. Other duration variants, negative or
    /// NaN seconds and scenes that return `false` end the run.
    /// A short scene can still receive zero frames. Overlap lengths and audio
    /// clips keep their own timing.
    ///
    /// Use this for visuals timed to a continuous soundtrack. Keep the default
    /// for a finite [`crate::Clip`] that has no image for an extra frame.
    ///
    /// ```
    /// use fframes::{Duration, Scene};
    /// # #[derive(Debug)]
    /// # struct Card;
    /// impl Scene for Card {
    ///     fn duration(&self) -> Duration<'_> { Duration::Seconds(0.25) }
    ///     fn use_cumulative_seconds(&self) -> bool { true }
    /// #   fn render_frame(&self, _: fframes::Frame, _: &fframes::FFramesContext)
    /// #       -> fframes::Svgr<'_> { unimplemented!() }
    /// }
    /// ```
    fn use_cumulative_seconds(&self) -> bool {
        false
    }

    fn render_frame<'a>(
        &'a self,
        frame: crate::Frame,
        ctx: &crate::FFramesContext<'a, '_>,
    ) -> Svgr<'a>;

    fn overlap(&self) -> Overlap {
        Overlap::None
    }

    fn audio(&self) -> crate::audio_map::AudioMap<'_> {
        crate::audio_map::AudioMap::none()
    }

    fn name(&self) -> &'static str {
        std::any::type_name::<Self>()
    }
}

#[derive(Debug, Clone)]
pub struct Scenes<'a>(pub(crate) Option<Vec<&'a (dyn Scene + 'a)>>);

impl Scenes<'_> {
    pub const fn empty() -> Self {
        Self(None)
    }

    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, std::vec::Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<'a> From<Vec<&'a dyn Scene>> for Scenes<'a> {
    fn from(arr: Vec<&'a dyn Scene>) -> Self {
        Self(Some(arr))
    }
}

impl<'a, T: AsRef<dyn Scene + 'a>> From<&'a [T]> for Scenes<'a> {
    fn from(arr: &'a [T]) -> Self {
        Self(Some(arr.iter().map(std::convert::AsRef::as_ref).collect()))
    }
}

#[derive(Debug)]
pub struct SceneWithAudio<'a> {
    pub audio_map: AudioMap<'a>,
    pub scene: &'a (dyn Scene + 'a),
}

#[derive(Debug)]
pub struct ScenesWithAudio<'a>(pub(crate) Option<Vec<SceneWithAudio<'a>>>);

impl<'a> ScenesWithAudio<'a> {
    pub fn new(scenes: &Scenes<'a>) -> Self {
        Self(scenes.0.as_ref().map(|s| {
            s.iter()
                .map(|s| SceneWithAudio {
                    audio_map: s.audio(),
                    scene: *s,
                })
                .collect::<Vec<_>>()
        }))
    }

    pub fn len(&self) -> usize {
        self.0.as_ref().map_or(0, std::vec::Vec::len)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl<'a> ScenesWithAudio<'a> {
    /// Audio files referenced by the scenes' audio maps and durations.
    pub fn used_audio_files(&self) -> Option<Vec<&str>> {
        self.0.as_ref().map(|scenes| {
            scenes
                .iter()
                .flat_map(|scene| {
                    let from_audio_map = scene.audio_map.used_audio_files::<Vec<&str>>();
                    let scene: &'a dyn Scene = scene.scene;
                    let from_duration = scene.duration().used_audio_files();
                    from_audio_map
                        .into_iter()
                        .flatten()
                        .chain(from_duration.into_iter().flatten())
                })
                .collect()
        })
    }

    /// Video files whose metadata the scenes' durations are resolved from.
    pub fn used_video_files(&self) -> Option<Vec<&str>> {
        self.0.as_ref().map(|scenes| {
            scenes
                .iter()
                .filter_map(|scene| {
                    let scene: &'a dyn Scene = scene.scene;
                    scene.duration().used_video_files()
                })
                .flatten()
                .collect()
        })
    }
}
