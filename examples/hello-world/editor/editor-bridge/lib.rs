#![cfg(target_arch = "wasm32")]
use std::sync::LazyLock;

use fframes_editor_controller::prelude::*;
use hello_world_example::{HelloWorldArgs, HelloWorldMedia, HelloWorldVideo};

impl_wasm_bridge_for!(HelloWorldVideo<'static>, HelloWorldMedia; params = HelloWorldArgs, build = build_video);

static MEDIA: LazyLock<HelloWorldMedia> = LazyLock::new(|| {
    HelloWorldMedia::prepare().expect("Failed static media processing for wasm bridge")
});

fn build_video(args: HelloWorldArgs) -> HelloWorldVideo<'static> {
    HelloWorldVideo {
        media: &MEDIA,
        args,
    }
}

#[wasm_bindgen]
pub fn create_wasm_bridge() -> Result<WasmBridge, JsValue> {
    console_error_panic_hook::set_once();
    WasmBridge::from_params(&MEDIA)
}
