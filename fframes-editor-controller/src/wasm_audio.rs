use std::{collections::HashMap, rc::Rc};

use fframes::error::FFramesError;
use fframes::{
    AudioMixer, AudioTimelineFrames, AudioTimelineSamples, Duration, DynamicMediaProvider,
    ResolvedAudioMap, ResolvedRenderingTimeline, ResolvedScenesTimeline, Scenes, ScenesWithAudio,
    StaticMediaProvider, TimeBase, Video,
};
use futures::future::join_all;
use wasm_bindgen::{JsValue, prelude::wasm_bindgen};

// The native mixer borrows the input channels. Keep their immutable snapshot
// alive across JS calls without copying a project's media for every render.
self_cell::self_cell! {
    struct Mixer {
        owner: Rc<DynamicMediaProvider<'static>>,
        #[covariant]
        dependent: AudioMixer,
    }
}

/// An independent stereo mix with its own effect and lookahead limiter state.
#[wasm_bindgen]
pub struct WebAudioMixer(Mixer);

impl WebAudioMixer {
    pub(crate) fn new(
        media: Rc<DynamicMediaProvider<'static>>,
        map: &ResolvedAudioMap<AudioTimelineSamples>,
        rate: usize,
        samples: usize,
        skip_missing: bool,
    ) -> Result<Self, JsValue> {
        let mixer = Mixer::new(media, |media| {
            AudioMixer::new(
                Some(map),
                Some(media.as_ref()),
                rate,
                0..samples,
                samples,
                fframes::AudioMixOptions::default(),
            )
        });
        if !skip_missing && let Some(file) = mixer.borrow_dependent().missing_files().first() {
            return Err(JsValue::from_str(&format!("Missing audio: {file}")));
        }
        Ok(Self(mixer))
    }
}

#[wasm_bindgen]
impl WebAudioMixer {
    /// Write a block at an absolute sample offset. A seek resets the limiter.
    pub fn mix(&mut self, start: usize, left: &mut [f32], right: &mut [f32]) {
        self.0
            .with_dependent_mut(|_, mixer| mixer.render(start, left, right));
    }
}

#[wasm_bindgen(module = "@fframes/editor")]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn load_audio_wasm_callback(path: &str) -> Result<JsValue, JsValue>;
}

#[wasm_bindgen]
pub struct AudioData {
    pub sample_rate: u32,
    name: &'static str,
    fltp_data: js_sys::Float32Array,
}

impl AudioData {
    pub fn new(audio: &fframes::AudioData, name: &'static str) -> Self {
        let preloaded_data = match audio {
            fframes::AudioData::Preloaded(data) => data,
            fframes::AudioData::Lazy => panic!("Lazy audio is not supported in wasm"),
        };

        // The media panel uses mono waveforms. The mixer keeps both original channels.
        let fltp_data = match &preloaded_data.right {
            Some(right) => {
                let mixed: Vec<f32> = preloaded_data
                    .samples
                    .iter()
                    .zip(right.iter())
                    .map(|(left, right)| (left + right) * 0.5)
                    .collect();
                js_sys::Float32Array::from(mixed.as_slice())
            }
            None => js_sys::Float32Array::from(preloaded_data.samples.as_ref()),
        };

        Self {
            name,
            fltp_data,
            sample_rate: preloaded_data.sample_rate,
        }
    }

    /// One peak per source frame for the timeline. Keep the ordinary PCM
    /// downmix available to bridges that also use it for playback.
    pub(crate) fn waveform(audio: &fframes::AudioData, name: &'static str) -> Self {
        if let fframes::AudioData::Preloaded(data) = audio
            && let Some(right) = &data.right
        {
            let peaks: Vec<f32> = data
                .samples
                .iter()
                .zip(right.iter())
                .map(|(l, r)| l.abs().max(r.abs()))
                .collect();
            Self {
                name,
                sample_rate: data.sample_rate,
                fltp_data: js_sys::Float32Array::from(peaks.as_slice()),
            }
        } else {
            Self::new(audio, name)
        }
    }
}

#[wasm_bindgen]
impl AudioData {
    /// An expensive cloning of the whole audio buffer, should be called once per
    /// the app lifetime.
    #[wasm_bindgen(getter)]
    pub fn fltp_data(&self) -> js_sys::Float32Array {
        self.fltp_data.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn name(&self) -> String {
        self.name.to_string()
    }
}

/// Durations (in frames) of every media file the video and scene timelines
/// are resolved from.
///
/// Audio comes from static media or is decoded through the browser; video
/// durations come from the metadata the editor registered for the file
/// (`resolve_video_duration`, in seconds), falling back to the audio track
/// when the metadata is not registered yet.
async fn resolve_used_media_durations<'a, 'media: 'a, TStaticMedia: StaticMediaProvider<'media>>(
    duration: &'a Duration<'a>,
    scene_audios: &'a ScenesWithAudio<'media>,
    global_audio_map: &'a fframes::AudioMap<'a>,
    static_media: &'media TStaticMedia,
    resolve_video_duration: impl Fn(&str) -> Option<f32>,
) -> fframes::error::Result<HashMap<String, f64>> {
    // Durations in seconds, the timeline converts them to frames or samples.
    let mut duration_map: HashMap<String, f64> = HashMap::new();

    let mut all_used_files = global_audio_map
        .used_audio_files::<Vec<&str>>()
        .unwrap_or_default();

    if let Some(duration_audios) = duration.used_audio_files() {
        all_used_files.extend(duration_audios);
    }
    if let Some(duration_audios) = scene_audios.used_audio_files() {
        all_used_files.extend(duration_audios);
    }

    // The editor registers video metadata while `prepare` is already
    // running, so a video that is not registered yet is measured through
    // its audio track instead (like any audio file).
    let mut video_durations: HashMap<String, f64> = HashMap::new();
    for file in duration
        .used_video_files()
        .into_iter()
        .chain(scene_audios.used_video_files())
        .flatten()
    {
        match resolve_video_duration(file) {
            Some(seconds) => {
                video_durations.insert(file.to_string(), f64::from(seconds));
            }
            None => all_used_files.push(file),
        }
    }

    if all_used_files.is_empty() {
        return Ok(video_durations);
    }

    all_used_files.sort_unstable();
    all_used_files.dedup();

    let all_used_files = all_used_files
        .into_iter()
        .filter(|file| {
            let static_audio = static_media.resolve_audio(file);

            // if audio is not static than we need to fetch and load it through the browser xhr
            static_audio
                .map(|audio| {
                    duration_map.insert(file.to_string(), f64::from(audio.duration_in_seconds()));
                })
                .is_none()
        })
        .collect::<Vec<_>>();

    if all_used_files.is_empty() {
        duration_map.extend(video_durations);
        return Ok(duration_map);
    }

    join_all(
        all_used_files
            .iter()
            .map(|file| load_audio_wasm_callback(file)),
    )
    .await
    .into_iter()
    .zip(all_used_files)
    .try_for_each(|(js_value, file)| match js_value {
        Ok(val) => val
            .as_f64()
            .map(|seconds| {
                duration_map.insert(file.to_string(), seconds);
            })
            .ok_or_else(|| FFramesError::CanNotProcessAudioDuration(file.to_string())),
        Err(_) => Err(FFramesError::CanNotProcessAudioDuration(file.to_string())),
    })?;

    // A video file's own duration wins over its audio track, as in the renderer.
    duration_map.extend(video_durations);
    Ok(duration_map)
}

/// Legacy timeline resolver for bridges that fetch audio through the editor
/// callback. New bridges should register media and use [`crate::WasmEditor::prepare`].
pub async fn prepare_video_with_audio<TVideo: Video, TStaticMedia: StaticMediaProvider<'static>>(
    video: &TVideo,
    tb: &TimeBase,
    static_media: &'static TStaticMedia,
    scenes: &Scenes<'static>,
    resolve_video_duration: impl Fn(&str) -> Option<f32>,
) -> (
    usize,
    Option<ResolvedScenesTimeline<'static>>,
    Option<ResolvedAudioMap<AudioTimelineFrames>>,
) {
    let video_duration = video.duration();

    let audio_map = video.audio();
    let scene_audios = ScenesWithAudio::new(scenes);

    let audio_durations = resolve_used_media_durations(
        &video_duration,
        &scene_audios,
        &audio_map,
        static_media,
        resolve_video_duration,
    )
    .await
    .unwrap();

    let resolve_audio_duration_in_frames = |val: &str| {
        audio_durations
            .get(val)
            .copied()
            .ok_or_else(|| FFramesError::CanNotProcessAudioDuration(val.to_string()))
    };

    let ResolvedRenderingTimeline {
        duration_in_frames: duration,
        scenes,
        audio_map,
    } = fframes::resolve_timeline::<AudioTimelineFrames, _>(
        &video_duration,
        &scene_audios,
        tb,
        &audio_map,
        resolve_audio_duration_in_frames,
    )
    .unwrap();

    (duration, scenes, audio_map)
}
