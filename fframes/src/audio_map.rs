use crate::{
    Compressor, Effect, FFramesContext, ResolvedScenesTimeline, ScenesWithAudio, TimeBase, error,
};
use serde::Serialize;
use std::{
    iter::FromIterator,
    ops::{Add, Range, Sub},
    rc::Rc,
};

#[derive(Debug, Clone)]
pub enum AudioTimestamp<'a> {
    /// It is a **very specific** timestamp value. When used as end of audio range will be decoded as a whole duration of audio + start timestamp.
    /// So in case of range like `Second(10)..Eof` audio will be played from second 10 to the end of audio file.
    Eof,
    /// A flat frame within a video.
    Frame(usize),
    /// A second within a video timeline.
    Second(f32),
    Time {
        minutes: f32,
        seconds: f32,
    },
    /// Represents a flat duration of audio file. It is different from `Eof` in a way that it will always be decoded as a whole duration of audio file.
    /// So in case of range like `Second(10)..DurationOfAudio("audio20seconds.mp3")`, where audio20seconds's duration is 20 seconds, audio will be played only **10 seconds**.
    /// Because `DurationOfAudio` will always be resolved to 20 seconds.
    DurationOfAudio(&'a str),
    /// Represents a sum of two timestamps. Can be constructed using `+` operator.
    __Add(Rc<(AudioTimestamp<'a>, AudioTimestamp<'a>)>),
    /// Represents a subtraction of two timestamps. Can be constructed using `-` operator.
    __Subtract(Rc<(AudioTimestamp<'a>, AudioTimestamp<'a>)>),
}

impl<'a> Add for AudioTimestamp<'a> {
    type Output = AudioTimestamp<'a>;

    fn add(self, rhs: Self) -> Self::Output {
        Self::__Add(Rc::new((self, rhs)))
    }
}

impl<'a> Sub for AudioTimestamp<'a> {
    type Output = AudioTimestamp<'a>;

    fn sub(self, rhs: Self) -> Self::Output {
        Self::__Subtract(Rc::new((self, rhs)))
    }
}

pub trait AudioTimelineUnit {
    fn from_frames(frames: usize, tb: &TimeBase) -> Self;
    /// Converts an exact timestamp. Frames are truncated like frame indexes, samples rounded.
    fn from_seconds(seconds: f64, tb: &TimeBase) -> Self;
    fn from_usize(val: usize) -> Self;
    fn as_usize(&self) -> usize;
    fn to_frames(&self, tb: &TimeBase) -> usize;
    fn to_seconds(&self, tb: &TimeBase) -> f64;
}

#[derive(PartialEq, PartialOrd, Debug, Copy, Clone)]
pub struct AudioTimelineFrames(usize);

impl AudioTimelineUnit for AudioTimelineFrames {
    fn from_frames(frames: usize, _: &TimeBase) -> Self {
        AudioTimelineFrames(frames)
    }
    fn from_seconds(seconds: f64, tb: &TimeBase) -> Self {
        AudioTimelineFrames(tb.seconds_to_frames(seconds))
    }
    fn as_usize(&self) -> usize {
        self.0
    }
    fn from_usize(val: usize) -> Self {
        AudioTimelineFrames(val)
    }
    fn to_frames(&self, _: &TimeBase) -> usize {
        self.0
    }
    fn to_seconds(&self, tb: &TimeBase) -> f64 {
        self.0 as f64 / tb.fps as f64
    }
}

#[derive(PartialEq, PartialOrd, Debug, Clone, Copy)]
pub struct AudioTimelineSamples(pub(crate) usize);

impl AudioTimelineUnit for AudioTimelineSamples {
    fn from_frames(frames: usize, tb: &TimeBase) -> Self {
        // The product can exceed 32 bits for ordinary videos on wasm32.
        let samples = frames as u64 * tb.sample_rate as u64 / tb.fps as u64;
        AudioTimelineSamples(usize::try_from(samples).unwrap_or(usize::MAX))
    }
    fn from_seconds(seconds: f64, tb: &TimeBase) -> Self {
        AudioTimelineSamples((seconds.max(0.) * tb.sample_rate as f64).round() as usize)
    }
    fn as_usize(&self) -> usize {
        self.0
    }
    fn from_usize(val: usize) -> Self {
        AudioTimelineSamples(val)
    }
    fn to_frames(&self, tb: &TimeBase) -> usize {
        (self.0 as u64 * tb.fps as u64 / tb.sample_rate as u64) as usize
    }
    fn to_seconds(&self, tb: &TimeBase) -> f64 {
        self.0 as f64 / tb.sample_rate as f64
    }
}

impl AudioTimestamp<'_> {
    fn infer_relying_on_dynamic_duration_audio_files<'a>(
        &'a self,
        name: &'a str,
    ) -> Option<Vec<&'a str>> {
        match self {
            AudioTimestamp::Eof => Some(vec![name]),
            AudioTimestamp::DurationOfAudio(file) => Some(vec![file]),
            AudioTimestamp::__Subtract(add) | AudioTimestamp::__Add(add) => {
                let (a, b) = &**add;
                let a = a.infer_relying_on_dynamic_duration_audio_files(name);
                let b = b.infer_relying_on_dynamic_duration_audio_files(name);

                match (a, b) {
                    (Some(mut a), Some(mut b)) => {
                        a.append(&mut b);
                        Some(a)
                    }
                    (Some(a), None) => Some(a),
                    (None, Some(b)) => Some(b),
                    (None, None) => None,
                }
            }
            AudioTimestamp::Frame(_) | AudioTimestamp::Second(_) | AudioTimestamp::Time { .. } => {
                None
            }
        }
    }

    /// The timestamp in exact seconds. For `Eof` it is the file duration divided by
    /// `eof_rate` (the playback rate) plus `eof_base` (the start of the range minus the
    /// timeline time of the part of the file that is skipped).
    pub(crate) fn to_seconds(
        &self,
        filename: &str,
        fps: usize,
        eof_base: Option<f64>,
        eof_rate: f64,
        resolve_audio_duration: &impl Fn(&str) -> error::Result<f64>,
    ) -> error::Result<f64> {
        Ok(match self {
            AudioTimestamp::Frame(frame) => *frame as f64 / fps as f64,
            AudioTimestamp::Second(seconds) => f64::from(*seconds),
            AudioTimestamp::Eof => {
                resolve_audio_duration(filename)? / eof_rate + eof_base.unwrap_or(0.)
            }
            AudioTimestamp::DurationOfAudio(filename) => resolve_audio_duration(filename)?,
            AudioTimestamp::Time { minutes, seconds } => {
                f64::from(*minutes) * 60. + f64::from(*seconds)
            }
            AudioTimestamp::__Add(add) => {
                let (a, b) = &**add;
                a.to_seconds(filename, fps, eof_base, eof_rate, resolve_audio_duration)?
                    + b.to_seconds(filename, fps, eof_base, eof_rate, resolve_audio_duration)?
            }
            AudioTimestamp::__Subtract(sub) => {
                let (a, b) = &**sub;
                a.to_seconds(filename, fps, eof_base, eof_rate, resolve_audio_duration)?
                    - b.to_seconds(filename, fps, eof_base, eof_rate, resolve_audio_duration)?
            }
        }
        .max(0.))
    }
}

type AudioDuration<'a> = Range<AudioTimestamp<'a>>;

/// Shape of a fade.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeCurve {
    /// Amplitude changes linearly. Good for very short de-click fades.
    Linear,
    /// `sin(t * PI / 2)`: constant power, the default for music fades and crossfades of
    /// different material.
    #[default]
    EqualPower,
    /// Raised cosine: gentle start and end.
    SCurve,
    /// Linear in decibels (-60 dB to 0 dB): perceptually even, for long music fade outs.
    Exponential,
}

impl FadeCurve {
    /// Gain for the fade progress `t` in `0..=1` (0 silent, 1 full level).
    pub fn gain(self, t: f32) -> f32 {
        let t = t.clamp(0., 1.);
        match self {
            FadeCurve::Linear => t,
            FadeCurve::EqualPower => (t * std::f32::consts::FRAC_PI_2).sin(),
            FadeCurve::SCurve => (1. - (t * std::f32::consts::PI).cos()) * 0.5,
            FadeCurve::Exponential => {
                if t <= 0. {
                    0.
                } else {
                    10f32.powf(-60. * (1. - t) / 20.)
                }
            }
        }
    }
}

/// Lowers a track while voice tracks (see `AudioTrack::voice`) play. Driven by the timeline,
/// not the signal: the level drops before the voice starts and comes back after it ends.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Ducking {
    /// Attenuation while a voice plays, e.g. `-12.0`.
    pub depth_db: f32,
    /// Seconds before the voice starts over which the level goes down.
    pub attack: f32,
    /// Seconds the level stays down after the voice ends.
    pub hold: f32,
    /// Seconds over which the level comes back.
    pub release: f32,
    /// Voice ranges closer than this (seconds) are merged so the music does not pump
    /// between phrases.
    pub merge_gap: f32,
}

impl Default for Ducking {
    fn default() -> Self {
        Self {
            depth_db: -12.,
            attack: 0.2,
            hold: 0.3,
            release: 0.8,
            merge_gap: 0.8,
        }
    }
}

/// How a track is mixed. Everything defaults to "play the file as is".
///
/// Order: the mixer reads the file at `rate`, runs `effects` in order, then applies
/// `gain_db`, pan, fades and ducking.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TrackMix {
    /// Level in decibels, `0.0` is the file's level.
    pub gain_db: f32,
    /// `-1.0` left .. `1.0` right. Mono files are centered at unity gain.
    pub pan: f32,
    /// Seconds.
    pub fade_in: f32,
    /// Seconds, ending at the end of the track's range.
    pub fade_out: f32,
    pub fade_curve: FadeCurve,
    /// Seconds of the file skipped before the track starts playing.
    pub offset: f32,
    /// Duck this track under voice tracks.
    pub duck: Option<Ducking>,
    /// This track is a voice: other tracks with `duck` get quieter while it plays.
    pub voice: bool,
    /// Playback speed of the file, `1.0` is the original speed and pitch.
    pub rate: f32,
    /// Processing steps in order, see `Effect`.
    pub effects: Vec<Effect>,
}

impl Default for TrackMix {
    fn default() -> Self {
        Self {
            gain_db: 0.,
            pan: 0.,
            fade_in: 0.,
            fade_out: 0.,
            fade_curve: FadeCurve::default(),
            offset: 0.,
            duck: None,
            voice: false,
            rate: 1.,
            effects: Vec::new(),
        }
    }
}

/// One audio file placed on the timeline, with its mix settings.
///
/// ```ignore
/// use fframes::{AudioTrack, AudioTimestamp::*};
///
/// AudioMap::from([
///     AudioTrack::new("music.mp3", Second(0.)..Eof).gain_db(-14.).fade_out(2.).duck_under_voice(),
///     AudioTrack::new("voice.wav", Second(1.5)..Eof).voice(),
///     AudioTrack::new("whoosh.wav", Second(4.2)..Eof).pan(-0.5),
/// ])
/// ```
#[derive(Debug, Clone)]
pub struct AudioTrack<'a> {
    pub file: &'a str,
    pub range: AudioDuration<'a>,
    pub mix: TrackMix,
}

impl<'a> AudioTrack<'a> {
    pub fn new(file: &'a str, range: AudioDuration<'a>) -> Self {
        Self {
            file,
            range,
            mix: TrackMix::default(),
        }
    }

    /// Level in decibels. It applies after the effects, so it adds to `normalize_lufs`.
    pub fn gain_db(mut self, gain_db: f32) -> Self {
        self.mix.gain_db = gain_db;
        self
    }

    /// Linear level, `0.5` is about -6 dB.
    pub fn volume(mut self, volume: f32) -> Self {
        self.mix.gain_db = 20. * volume.max(1e-6).log10();
        self
    }

    pub fn pan(mut self, pan: f32) -> Self {
        self.mix.pan = pan.clamp(-1., 1.);
        self
    }

    pub fn fade_in(mut self, seconds: f32) -> Self {
        self.mix.fade_in = seconds.max(0.);
        self
    }

    pub fn fade_out(mut self, seconds: f32) -> Self {
        self.mix.fade_out = seconds.max(0.);
        self
    }

    pub fn fade_curve(mut self, curve: FadeCurve) -> Self {
        self.mix.fade_curve = curve;
        self
    }

    /// Starts playing the file `seconds` into it.
    pub fn offset(mut self, seconds: f32) -> Self {
        self.mix.offset = seconds.max(0.);
        self
    }

    /// Marks the track as a voice that ducks tracks created with `duck_under_voice`.
    pub fn voice(mut self) -> Self {
        self.mix.voice = true;
        self
    }

    /// Lowers this track by 12 dB while voice tracks play.
    pub fn duck_under_voice(self) -> Self {
        self.duck(Ducking::default())
    }

    pub fn duck(mut self, ducking: Ducking) -> Self {
        self.mix.duck = Some(ducking);
        self
    }

    /// Plays the file faster (`2.0`) or slower (`0.5`), with speed and pitch together like a
    /// tape. `rate(1.06)` is one semitone up. The track's length on the timeline follows: a
    /// range that ends at `Eof` ends when the file ends at this rate. `offset` stays in
    /// seconds of the file. The rate applies first, when the file is read, so the effects see
    /// the changed pitch. Values are clamped to `0.05..=20.0`.
    pub fn rate(mut self, rate: f32) -> Self {
        self.mix.rate = rate.clamp(0.05, 20.);
        self
    }

    /// Adds an effect after the effects that are already on the track.
    ///
    /// The mixer renders a track with effects once per render. It reads the played part of
    /// the file at the mix rate, then runs the effects in the order of the calls. Gain, pan,
    /// fades and ducking apply after the effects. Filters run at the mix rate, after `rate`.
    pub fn effect(mut self, effect: Effect) -> Self {
        self.mix.effects.push(effect);
        self
    }

    /// Changes the level so that the integrated loudness (EBU R128, the value of
    /// `audio analyze`) of the track is `lufs`. The measurement is on the part of the file
    /// that plays, after the effects before this one. `gain_db` adds to the result. A track
    /// shorter than 400 ms or silent does not change. A mono track is measured as it plays,
    /// on both sides. Usual targets: `-16.0` for voice, `-23.0` for background music.
    pub fn normalize_lufs(self, lufs: f32) -> Self {
        self.effect(Effect::NormalizeLufs { lufs })
    }

    /// Removes the sound below `hz`: 12 dB per octave, Butterworth (-3 dB at `hz`). Call it
    /// twice for 24 dB per octave (Linkwitz-Riley, -6 dB at `hz`). For another Q, use
    /// `effect(Effect::Highpass { hz, q })`. Typical: 80 Hz removes rumble from a voice.
    pub fn highpass(self, hz: f32) -> Self {
        self.effect(Effect::Highpass {
            hz,
            q: std::f32::consts::FRAC_1_SQRT_2,
        })
    }

    /// Removes the sound above `hz`: 12 dB per octave, Butterworth (-3 dB at `hz`). Call it
    /// twice for 24 dB per octave. For another Q, use `effect(Effect::Lowpass { hz, q })`.
    pub fn lowpass(self, hz: f32) -> Self {
        self.effect(Effect::Lowpass {
            hz,
            q: std::f32::consts::FRAC_1_SQRT_2,
        })
    }

    /// Changes the level below `hz` by `db` decibels. At `hz` the change is half of `db`.
    pub fn low_shelf(self, hz: f32, db: f32) -> Self {
        self.effect(Effect::LowShelf { hz, db })
    }

    /// Changes the level above `hz` by `db` decibels. At `hz` the change is half of `db`.
    pub fn high_shelf(self, hz: f32, db: f32) -> Self {
        self.effect(Effect::HighShelf { hz, db })
    }

    /// Bell filter: changes the level at `hz` by `db` decibels. A larger `q` makes the band
    /// narrower (bandwidth `hz / q`): `0.7` is wide, `4.0` is narrow.
    pub fn peak(self, hz: f32, db: f32, q: f32) -> Self {
        self.effect(Effect::Peak { hz, db, q })
    }

    /// Makes loud parts quieter, see `Compressor`. Put it before `normalize_lufs` to
    /// normalize the compressed sound.
    pub fn compress(self, compressor: Compressor) -> Self {
        self.effect(Effect::Compress(compressor))
    }

    /// Stereo width through mid/side: `0.0` is mono, `1.0` is unchanged, `2.0` doubles the
    /// side. The mono sum (left + right) does not change. A mono file becomes stereo: the
    /// side is the sound delayed by 12 ms, without the bass below 250 Hz, at `0.3 * width`.
    pub fn width(self, width: f32) -> Self {
        self.effect(Effect::Width {
            width: width.max(0.),
        })
    }
}

impl<'a> From<(&'a str, AudioDuration<'a>)> for AudioTrack<'a> {
    fn from((file, range): (&'a str, AudioDuration<'a>)) -> Self {
        AudioTrack::new(file, range)
    }
}

#[derive(Debug, Clone)]
/// Audio map represents when and how long each audio file should be played within a video or a scene.
/// In case of scene audio map is always relative to the scene timestamp (which is resolved based on
/// the `Video::define_scenes()`).
///
/// @example
/// ```rust
/// use fframes::AudioTimestamp::*;
///
/// AudioMap::from([
///     (
///        "audio1.mp3",
///        Second(10)..Second(20)
///     )
///     (
///        "audio2.mp3",
///        Second(5)..Eof
///     )
/// ])
/// ```
///
/// In this case audio 1 will be playing from second 10 to second 20 and audio 2 will be playing from second 5 to the end of file.
/// Use `AudioTrack` entries instead of tuples for gain, pan, fades, offsets, ducking, rate and
/// effects.
pub struct AudioMap<'a>(pub Option<Vec<AudioTrack<'a>>>);

/// A track with its position on the timeline resolved.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedAudioTrack<TUnit: AudioTimelineUnit> {
    pub file: String,
    pub range: Range<TUnit>,
    pub mix: TrackMix,
}

type AudioTimeline<TUnit> = Vec<ResolvedAudioTrack<TUnit>>;

/// The resolved `audio_map` contain each audio file position and duration in specified units.
#[derive(Debug)]
pub struct ResolvedAudioMap<TUnit: AudioTimelineUnit>(pub(crate) AudioTimeline<TUnit>);

impl<TUnit: AudioTimelineUnit + Copy> ResolvedAudioMap<TUnit> {
    pub fn calc_stream_duration(&self) -> usize {
        self.0
            .iter()
            .map(|track| track.range.end.as_usize())
            .max()
            .unwrap_or(0)
    }

    pub fn tracks(&self) -> &[ResolvedAudioTrack<TUnit>] {
        &self.0
    }
}

impl<'a> AudioMap<'a> {
    /// Creates a new empty audio map. It means that no audio files will be played within the video/scene.
    /// If scene or video duration that defines this audio map uses `fframes::Duration::FromAudioMap` – rendering won't be possible.
    pub fn none() -> Self {
        AudioMap(None)
    }

    pub fn unstable_flatten_with_scenes(self, scene_audios: &'a ScenesWithAudio) -> Self {
        if self.0.is_none() && scene_audios.0.is_none() {
            return Self(None);
        }

        let mut map = self.0.unwrap_or_default();

        if let Some(scenes) = scene_audios.0.as_ref() {
            for audio_map in scenes {
                if let Some(scene_audio_map) = audio_map.audio_map.0.as_ref() {
                    map.extend(scene_audio_map.iter().cloned());
                }
            }
        }

        Self(Some(map))
    }

    pub fn used_audio_files<T: FromIterator<&'a str>>(&'a self) -> Option<T> {
        self.0.as_ref().map(|map| {
            map.iter()
                .filter_map(|AudioTrack { file, range, .. }| {
                    let start = range
                        .start
                        .infer_relying_on_dynamic_duration_audio_files(file);

                    let end = range
                        .end
                        .infer_relying_on_dynamic_duration_audio_files(file);

                    match (start, end) {
                        (Some(mut start), Some(mut end)) => {
                            start.append(&mut end);
                            Some(start)
                        }
                        (Some(start), None) => Some(start),
                        (None, Some(end)) => Some(end),
                        (None, None) => None,
                    }
                })
                .flatten()
                .collect::<T>()
        })
    }

    /// `resolve_audio_duration` returns the duration of a file in seconds.
    pub(crate) fn resolve<TUnit: AudioTimelineUnit + std::fmt::Debug>(
        &self,
        offset: TUnit,
        tb: &TimeBase,
        limit: usize,
        resolve_audio_duration: impl Fn(&str) -> error::Result<f64>,
    ) -> error::Result<Option<AudioTimeline<TUnit>>> {
        let Some(tracks) = &self.0 else {
            return Ok(None);
        };
        if offset.as_usize() >= limit {
            return Ok(Some(Vec::new()));
        }
        let offset = offset.to_seconds(tb);
        let mut timeline = Vec::with_capacity(tracks.len());
        for AudioTrack { file, range, mix } in tracks {
            let start = range
                .start
                .to_seconds(file, tb.fps, None, 1., &resolve_audio_duration)?;
            let first = TUnit::from_seconds(start + offset, tb);
            // An Eof beyond the picture does not depend on a playable source.
            if first.as_usize() >= limit {
                continue;
            }
            let rate = f64::from(mix.rate);
            let end = range.end.to_seconds(
                file,
                tb.fps,
                Some(start - f64::from(mix.offset) / rate),
                rate,
                &resolve_audio_duration,
            )?;
            let mut last = TUnit::from_seconds(end.max(start) + offset, tb);
            if last.as_usize() > limit {
                last = TUnit::from_usize(limit);
            }
            timeline.push(ResolvedAudioTrack {
                file: file.to_string(),
                range: first..last,
                mix: mix.clone(),
            });
        }
        Ok(Some(timeline))
    }

    pub fn resolve_with_scenes<TUnit: AudioTimelineUnit + std::fmt::Debug>(
        &'a self,
        scenes: Option<&ResolvedScenesTimeline>,
        tb: &TimeBase,
        resolve_audio_duration: impl Fn(&str) -> error::Result<f64>,
    ) -> error::Result<Option<ResolvedAudioMap<TUnit>>> {
        self.resolve_until(scenes, tb, usize::MAX, resolve_audio_duration)
    }

    pub(crate) fn resolve_until<TUnit: AudioTimelineUnit + std::fmt::Debug>(
        &'a self,
        scenes: Option<&ResolvedScenesTimeline>,
        tb: &TimeBase,
        limit: usize,
        resolve_audio_duration: impl Fn(&str) -> error::Result<f64>,
    ) -> error::Result<Option<ResolvedAudioMap<TUnit>>> {
        let global_resolved_map =
            self.resolve(TUnit::from_usize(0), tb, limit, &resolve_audio_duration)?;

        let scenes_resolved_map = scenes
            .map(|scenes| -> crate::error::Result<_> {
                Ok(scenes
                    .iter()
                    .map(|(range, _, scene)| {
                        scene.audio().resolve(
                            TUnit::from_frames(range.start, tb),
                            tb,
                            limit,
                            &resolve_audio_duration,
                        )
                    })
                    .collect::<error::Result<Vec<_>>>()?
                    .into_iter()
                    .flatten()
                    .flatten()
                    .collect::<Vec<_>>())
            })
            .transpose()?;

        Ok(match (scenes_resolved_map, global_resolved_map) {
            (Some(scenes_resolved_map), Some(mut global_resolved_map)) => {
                global_resolved_map.extend(scenes_resolved_map);
                Some(ResolvedAudioMap(global_resolved_map))
            }
            (Some(scene_maps), None) => Some(ResolvedAudioMap(scene_maps)),
            (None, Some(global_maps)) => Some(ResolvedAudioMap(global_maps)),
            (None, None) => None,
        })
    }
}

// A temporary map can be borrowed for less than the scene lifetime. Keep the
// borrow on the impl so callers can still specify just 'media on the method.
impl<'a, 'borrow> AudioMap<'a> {
    /// Resolves this map and the context's scene tracks in frames or output samples.
    /// File durations use the source sample count and rate, as in the renderer.
    /// A source with a sample rate of zero contributes zero seconds here.
    /// The returned ranges can extend past the end of the video.
    ///
    /// ```
    /// use fframes::{AudioTimelineFrames, FFramesContext, Video};
    ///
    /// fn audio_end<'a>(video: &'a impl Video, ctx: &FFramesContext<'a, '_>)
    ///     -> fframes::error::Result<usize>
    /// {
    ///     let map = video.audio().resolve_with_ctx::<AudioTimelineFrames>(ctx)?;
    ///     Ok(map.map_or(0, |tracks| tracks.calc_stream_duration()))
    /// }
    /// ```
    pub fn resolve_with_ctx<'media: 'a, TUnit: AudioTimelineUnit + std::fmt::Debug>(
        &'borrow self,
        ctx: &'borrow FFramesContext<'a, 'media>,
    ) -> error::Result<Option<ResolvedAudioMap<TUnit>>> {
        self.resolve_with_scenes(ctx.scenes, &ctx.time_base, |filename| {
            let audio_data = ctx.get_audio(filename).ok_or_else(|| {
                crate::error::FFramesError::RequiredAudioNotFound(filename.to_string())
            })?;
            let rate = audio_data.sample_rate();
            if rate == 0 {
                return Ok(0.);
            }
            Ok(audio_data.duration_in_samples() as f64 / f64::from(rate))
        })
    }
}

impl<'a, const N: usize> From<[(&'a str, AudioDuration<'a>); N]> for AudioMap<'a> {
    fn from(arr: [(&'a str, AudioDuration<'a>); N]) -> Self {
        AudioMap(Some(arr.into_iter().map(AudioTrack::from).collect()))
    }
}

impl<'a, const N: usize> From<[AudioTrack<'a>; N]> for AudioMap<'a> {
    fn from(arr: [AudioTrack<'a>; N]) -> Self {
        AudioMap(Some(arr.to_vec()))
    }
}

impl<'a> From<Vec<AudioTrack<'a>>> for AudioMap<'a> {
    fn from(tracks: Vec<AudioTrack<'a>>) -> Self {
        AudioMap(Some(tracks))
    }
}

impl<'a> FromIterator<(&'a str, AudioDuration<'a>)> for AudioMap<'a> {
    fn from_iter<T: IntoIterator<Item = (&'a str, AudioDuration<'a>)>>(iter: T) -> Self {
        AudioMap(Some(iter.into_iter().map(AudioTrack::from).collect()))
    }
}

impl<'a> FromIterator<AudioTrack<'a>> for AudioMap<'a> {
    fn from_iter<T: IntoIterator<Item = AudioTrack<'a>>>(iter: T) -> Self {
        AudioMap(Some(iter.into_iter().collect()))
    }
}

#[cfg(test)]
mod tests {
    use super::{AudioMap, AudioTimelineFrames, AudioTimelineSamples, AudioTimestamp::*, TimeBase};

    #[test]
    fn context_keeps_trimmed_eof_and_the_next_cue_on_the_same_boundary() {
        use crate::{
            AudioData, AudioTimelineUnit, AudioTrack, DynamicMediaProvider, FFramesContext,
            FFramesMode, ResolvedAudioMap, VideoSize, media::PreloadedAudioData,
        };

        // Like Video::render_frame, borrow a context and resolve a temporary map.
        fn resolve<T: AudioTimelineUnit + std::fmt::Debug>(
            ctx: &FFramesContext<'_, '_>,
        ) -> ResolvedAudioMap<T> {
            AudioMap::from([
                AudioTrack::new("long", Second(0.)..Eof).offset(599.),
                AudioTrack::new("cue", DurationOfAudio("long") - Second(599.)..Second(2.)),
                AudioTrack::new("zero-rate", Second(0.)..Eof),
            ])
            .resolve_with_ctx::<'_, T>(ctx)
            .unwrap()
            .unwrap()
        }

        // A low source rate keeps the 600.1 second fixture small. Rounding its duration
        // to f32 before trimming loses one output sample and one frame.
        let source = |len, sample_rate| {
            AudioData::Preloaded(PreloadedAudioData {
                samples: vec![0.; len].into(),
                sample_rate,
                right: None,
            })
        };
        let media = DynamicMediaProvider::default()
            .with_audio("long", source(6001, 10))
            .with_audio("zero-rate", source(1, 0));
        let ctx = FFramesContext {
            time_base: TimeBase {
                fps: 60,
                sample_rate: 48_000,
            },
            current_video_size: VideoSize {
                width: 64,
                height: 64,
            },
            duration_in_frames: 120,
            mode: FFramesMode::Renderer,
            media_source: Some(&media),
            scenes: None,
            font_source: None,
            abort_signal: None,
        };
        let samples = resolve::<AudioTimelineSamples>(&ctx);
        let frames = resolve::<AudioTimelineFrames>(&ctx);
        assert_eq!(samples.tracks()[0].range.end, AudioTimelineSamples(52_800));
        assert_eq!(
            samples.tracks()[1].range.start,
            AudioTimelineSamples(52_800)
        );
        assert_eq!(frames.tracks()[0].range.end, AudioTimelineFrames(66));
        assert_eq!(frames.tracks()[1].range.start, AudioTimelineFrames(66));
        assert!(samples.tracks()[2].range.is_empty());
        assert!(frames.tracks()[2].range.is_empty());
    }

    #[test]
    fn clip_at_the_last_sample_before_requesting_unused_media() {
        let map = AudioMap::from([
            ("short.wav", Second(0.01)..Second(0.025)),
            ("active.wav", Second(0.5)..Eof),
            ("unused.wav", Second(1.)..Eof),
        ]);
        let time = TimeBase {
            fps: 30,
            sample_rate: 48000,
        };
        let resolved = map
            .resolve_until::<AudioTimelineSamples>(None, &time, 48000, |file| {
                assert_eq!(file, "active.wav");
                Ok(2.)
            })
            .unwrap()
            .unwrap();
        let tracks = resolved.tracks();
        assert_eq!(tracks.len(), 2);
        assert_eq!(
            tracks[0].range,
            AudioTimelineSamples(480)..AudioTimelineSamples(1200)
        );
        assert_eq!(tracks[1].range.end, AudioTimelineSamples(48000));
    }
}
