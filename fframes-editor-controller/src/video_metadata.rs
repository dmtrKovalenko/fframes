use std::hash::{Hash, Hasher};

use fframes::{
    AudioTimelineSamples, AudioTimelineUnit, NamedRange, ResolvedAudioMap, ResolvedScenesTimeline,
    TimeBase, TimelineMarker,
};
use wasm_bindgen::{JsValue, prelude::wasm_bindgen};

#[wasm_bindgen(typescript_custom_section)]
const TIMELINE_RANGE: &str = r#"
// wasm-bindgen emits Symbol.dispose even for callers using TypeScript < 5.2.
declare global {
    interface SymbolConstructor {
        readonly dispose: unique symbol;
    }
}

/** Zero-based frame interval, including start and excluding end. */
export interface TimelineRange {
    readonly name: string;
    readonly start: number;
    readonly end: number;
}

/** The sample boundaries can fall between frames. */
export interface AudioRange extends TimelineRange {
    /** Source seconds skipped before the clip starts. */
    readonly offset: number;
    /** Source seconds played per second of timeline. */
    readonly rate: number;
}

/** A named cue point from `Video::markers`. */
export interface TimelineMarker {
    readonly name: string;
    readonly frame: number;
    readonly seconds: number;
}
"#;

#[derive(fframes::serde::Serialize)]
#[serde(crate = "fframes::serde")]
struct AudioRange {
    name: String,
    start: f64,
    end: f64,
    offset: f32,
    rate: f32,
}

#[wasm_bindgen]
pub struct VideoMetadata {
    pub width: f64,
    pub height: f64,
    #[wasm_bindgen(js_name = durationInFrames)]
    pub duration: i32,
    pub fps: f64,
    #[wasm_bindgen(js_name = originalFps)]
    pub original_fps: Option<f64>,
    name: &'static str,
    background_color: fframes::Color,
    audio_map: Option<Vec<AudioRange>>,
    audio_key: Option<String>,
    scenes: Option<Vec<NamedRange>>,
    markers: Vec<TimelineMarker>,
}

impl VideoMetadata {
    pub fn new<TVideo: fframes::Video>(
        duration: i32,
        tb: TimeBase,
        audio_map: Option<&ResolvedAudioMap<AudioTimelineSamples>>,
        scenes: Option<&ResolvedScenesTimeline>,
        markers: Vec<TimelineMarker>,
    ) -> Self {
        Self {
            width: TVideo::WIDTH as f64,
            height: TVideo::HEIGHT as f64,
            duration,
            fps: tb.fps as f64,
            original_fps: (tb.fps != TVideo::FPS).then_some(TVideo::FPS as f64),
            name: std::any::type_name::<TVideo>(),
            background_color: TVideo::BACKGROUND_COLOR,
            audio_map: audio_map.map(|map| {
                map.tracks()
                    .iter()
                    .map(|track| AudioRange {
                        name: track.file.clone(),
                        start: track.range.start.as_usize() as f64 * tb.fps as f64
                            / tb.sample_rate as f64,
                        end: track.range.end.as_usize() as f64 * tb.fps as f64
                            / tb.sample_rate as f64,
                        offset: track.mix.offset,
                        rate: track.mix.rate,
                    })
                    .collect()
            }),
            audio_key: audio_map.map(|map| {
                // Frame ranges miss level, fade and effect edits.
                let mut hasher = std::hash::DefaultHasher::new();
                format!("{:?}", map.tracks()).hash(&mut hasher);
                format!("{:x}", hasher.finish())
            }),
            scenes: scenes.map(Into::into),
            markers,
        }
    }
}

/// Timeline metadata exposed to the browser after preparation.
#[wasm_bindgen]
impl VideoMetadata {
    /// The color the native renderer clears the frame to, in CSS syntax.
    #[wasm_bindgen(getter, js_name = backgroundColor)]
    pub fn background_color(&self) -> String {
        self.background_color.to_string()
    }

    #[wasm_bindgen(getter, js_name=hasAudio)]
    pub fn has_audio(&self) -> bool {
        self.audio_map.is_some()
    }

    /// Audio filenames and their resolved intervals on the video timeline.
    #[wasm_bindgen(getter, js_name = audioMap, unchecked_return_type = "AudioRange[] | undefined")]
    pub fn audio_map(&self) -> JsValue {
        serde_wasm_bindgen::to_value(&self.audio_map).unwrap()
    }

    /// Identifies the resolved mix, including levels, fades and effects.
    #[wasm_bindgen(getter, js_name = audioKey)]
    pub fn audio_key(&self) -> Option<String> {
        self.audio_key.clone()
    }

    /// Scene names and resolved frame intervals, including single-scene projects.
    #[wasm_bindgen(getter, js_name = scenesTimeline, unchecked_return_type = "TimelineRange[] | undefined")]
    pub fn scenes(&self) -> JsValue {
        serde_wasm_bindgen::to_value(&self.scenes).unwrap()
    }

    /// Named cue points from `Video::markers`, resolved to frames.
    #[wasm_bindgen(getter, unchecked_return_type = "TimelineMarker[]")]
    pub fn markers(&self) -> JsValue {
        serde_wasm_bindgen::to_value(&self.markers).unwrap()
    }

    #[wasm_bindgen(getter)]
    pub fn name(&self) -> String {
        self.name.to_string()
    }
}
