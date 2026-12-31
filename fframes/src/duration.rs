use crate::AudioTimelineFrames;
use crate::AudioTimelineUnit;
use crate::audio_map::AudioMap;
use crate::diagnostics::MediaKind;
use std::ops::Add;
use std::ops::Sub;
use std::rc::Rc;

#[derive(Debug)]
pub enum Duration<'a> {
    /// Resolves duration from the audio file, the string is the file name in the media folder.
    FromAudio(&'a str),
    /// Resolves duration from the video file metadata.
    FromVideo(&'a str),
    /// Duration in seconds
    Seconds(f32),
    /// Duration in pure frames, not recommended to use because the value must keep in sync with FPS.
    Frames(usize),
    /// Use the total duration of the video's scenes, including inside `+` and `-`
    /// expressions. With no scenes, use the latest audio track end.
    /// A scene's own `Auto` uses that scene's audio map. If neither source
    /// provides a duration, timeline resolution fails.
    Auto,
    /// Sum of two durations.
    /// Do not use directly, use the `+` operator instead.
    __Add(Rc<(Duration<'a>, Duration<'a>)>),
    /// Subtraction of two durations.
    /// Do not use directly, use the `-` operator instead.
    __Subtract(Rc<(Duration<'a>, Duration<'a>)>),
}

impl<'a> Add for Duration<'a> {
    type Output = Duration<'a>;

    fn add(self, rhs: Self) -> Self::Output {
        Self::__Add(Rc::new((self, rhs)))
    }
}

impl<'a> Sub for Duration<'a> {
    type Output = Duration<'a>;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::__Subtract(Rc::new((self, rhs)))
    }
}

impl<'a> Duration<'a> {
    /// Audio files this duration is resolved from.
    pub fn used_audio_files(&self) -> Option<Vec<&'a str>> {
        self.used_files(|duration| match duration {
            Duration::FromAudio(audio) => Some(audio),
            _ => None,
        })
    }

    /// Video files whose metadata this duration is resolved from.
    pub fn used_video_files(&self) -> Option<Vec<&'a str>> {
        self.used_files(|duration| match duration {
            Duration::FromVideo(video) => Some(video),
            _ => None,
        })
    }

    fn used_files(
        &self,
        pick: impl Fn(&Duration<'a>) -> Option<&'a str> + Copy,
    ) -> Option<Vec<&'a str>> {
        match self {
            Duration::__Subtract(alt) | Duration::__Add(alt) => {
                let (left, right) = alt.as_ref();
                match (left.used_files(pick), right.used_files(pick)) {
                    (Some(mut left), Some(mut right)) => {
                        left.append(&mut right);
                        Some(left)
                    }
                    (Some(start), None) => Some(start),
                    (None, Some(end)) => Some(end),
                    (None, None) => None,
                }
            }
            duration => pick(duration).map(|file| vec![file]),
        }
    }

    /// Resolve the requested stream, since one file can contain both audio and video.
    pub(super) fn to_frames_async<TFun: Fn(MediaKind, &str) -> super::error::Result<f64>>(
        &'a self,
        fps: usize,
        related_audio_map: &AudioMap,
        resolve_duration: &'a TFun,
    ) -> crate::error::Result<usize> {
        self.to_frames_with_scenes(fps, related_audio_map, resolve_duration, None)
    }

    pub(super) fn to_frames_with_scenes<TFun: Fn(MediaKind, &str) -> super::error::Result<f64>>(
        &'a self,
        fps: usize,
        related_audio_map: &AudioMap,
        resolve_duration: &'a TFun,
        scene_frames: Option<usize>,
    ) -> crate::error::Result<usize> {
        let frames = |duration: &'a Self| {
            duration.to_frames_with_scenes(fps, related_audio_map, resolve_duration, scene_frames)
        };
        match self {
            Duration::FromAudio(file) => Ok(crate::time_base::seconds_to_frames(
                resolve_duration(MediaKind::Audio, file)?,
                fps,
            )),
            Duration::FromVideo(file) => Ok(crate::time_base::seconds_to_frames(
                resolve_duration(MediaKind::Video, file)?,
                fps,
            )),
            Duration::Seconds(seconds) => Ok(crate::time_base::seconds_to_frames(
                f64::from(*seconds),
                fps,
            )),
            Duration::Frames(frames) => Ok(*frames),
            Duration::Auto => {
                if let Some(total) = scene_frames {
                    return Ok(total);
                }
                let resolved_audio_map = related_audio_map
                    .resolve::<AudioTimelineFrames>(
                        AudioTimelineFrames::from_usize(0),
                        &crate::TimeBase {
                            fps,
                            sample_rate: 44100,
                        },
                        usize::MAX,
                        |file| resolve_duration(MediaKind::Audio, file),
                    )?
                    .ok_or(crate::error::FFramesError::MissingDurationOrScenes)?;

                let max_frame = resolved_audio_map
                    .into_iter()
                    .map(|track| track.range.end.as_usize())
                    .max()
                    .ok_or(crate::error::FFramesError::MissingDurationOrScenes)?;

                Ok(max_frame)
            }
            Duration::__Add(sum) => {
                let (left, right) = sum.as_ref();
                let (left, right) = (frames(left)?, frames(right)?);
                left.checked_add(right).ok_or_else(|| {
                    crate::error::FFramesError::Overflow(
                        "duration in frames".to_owned(),
                        right - (usize::MAX - left),
                    )
                })
            }
            Duration::__Subtract(sub) => {
                let (left, right) = sub.as_ref();
                Ok(frames(left)?.saturating_sub(frames(right)?))
            }
        }
    }
}
