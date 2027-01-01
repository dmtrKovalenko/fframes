#![cfg(target_arch = "wasm32")]
use std::sync::LazyLock;

use fframes_editor_controller::prelude::*;
use shaders_example::{ShaderArgs, ShadersMedia, ShadersVideo};

impl_wasm_bridge_for!(ShadersVideo<'static>, ShadersMedia; params = ShaderArgs, build = build_video);

static MEDIA: LazyLock<ShadersMedia> =
    LazyLock::new(|| ShadersMedia::prepare().expect("Shader media"));

fn build_video(args: ShaderArgs) -> ShadersVideo<'static> {
    ShadersVideo::new(&MEDIA, args)
}

#[wasm_bindgen]
pub fn create_wasm_bridge() -> Result<WasmBridge, JsValue> {
    console_error_panic_hook::set_once();
    WasmBridge::from_params(&MEDIA)
}
