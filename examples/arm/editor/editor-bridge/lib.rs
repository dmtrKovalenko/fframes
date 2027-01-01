#![cfg(target_arch = "wasm32")]
use std::sync::LazyLock;

use arm_example::{ArmMedia, Show};
use fframes_editor_controller::prelude::*;

impl_wasm_bridge_for!(Show, ArmMedia);

#[wasm_bindgen]
pub fn create_wasm_bridge(soundtrack: Option<bool>) -> WasmBridge {
    static MEDIA: LazyLock<ArmMedia> = LazyLock::new(|| ArmMedia::prepare().expect("Arm media"));
    console_error_panic_hook::set_once();
    let film = Show::new().on_cpu();
    let film = if soundtrack.unwrap_or(false) {
        film
    } else {
        film.without_soundtrack()
    };
    WasmBridge::new(film, &MEDIA)
}
