#![cfg(target_arch = "wasm32")]

use std::sync::LazyLock;

use fframes_editor_controller::prelude::*;
use ripple::{Ripple, RippleMedia};

impl_wasm_bridge_for!(Ripple, RippleMedia);

#[wasm_bindgen]
pub fn create_wasm_bridge() -> WasmBridge {
    static MEDIA: LazyLock<RippleMedia> = LazyLock::new(|| RippleMedia::prepare().expect("score"));
    console_error_panic_hook::set_once();
    WasmBridge::new(Ripple, &MEDIA)
}
