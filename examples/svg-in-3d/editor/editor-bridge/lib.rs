#![cfg(target_arch = "wasm32")]
use std::sync::LazyLock;

use fframes_editor_controller::prelude::*;
use svg_in_3d_example::{Monitor, SvgIn3dMedia};

impl_wasm_bridge_for!(Monitor, SvgIn3dMedia);

#[wasm_bindgen]
pub fn create_wasm_bridge() -> WasmBridge {
    static MEDIA: LazyLock<SvgIn3dMedia> =
        LazyLock::new(|| SvgIn3dMedia::prepare().expect("Monitor media"));
    console_error_panic_hook::set_once();
    WasmBridge::new(Monitor::new().on_cpu(), &MEDIA)
}
