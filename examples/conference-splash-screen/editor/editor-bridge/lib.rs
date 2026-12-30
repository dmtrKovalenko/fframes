#![cfg(target_arch = "wasm32")]

use std::sync::LazyLock;

use conference_splash_screen::{talks, ConferenceMedia, ConferenceVideo};
use fframes::params::clap;
use fframes_editor_controller::prelude::*;

static MEDIA: LazyLock<ConferenceMedia> =
    LazyLock::new(|| ConferenceMedia::prepare().expect("Conference media"));

#[derive(Debug, clap::Args)]
struct Selection {
    /// Speaker
    #[arg(long, default_value = talks::TALKS[0].speaker_name.as_str(),
        value_parser = clap::builder::PossibleValuesParser::new(
            talks::TALKS.iter().map(|talk| talk.speaker_name.as_str())
        ))]
    speaker: String,
}

impl_wasm_bridge_for!(ConferenceVideo<'static>, ConferenceMedia; params = Selection, build = build_video);

fn build_video(selection: Selection) -> ConferenceVideo<'static> {
    let talk = talks::TALKS
        .iter()
        .find(|talk| talk.speaker_name == selection.speaker)
        .expect("validated speaker");
    talks::video(&MEDIA, talk)
}

#[wasm_bindgen]
pub fn create_wasm_bridge() -> Result<WasmBridge, JsValue> {
    console_error_panic_hook::set_once();
    WasmBridge::from_params(&MEDIA)
}
