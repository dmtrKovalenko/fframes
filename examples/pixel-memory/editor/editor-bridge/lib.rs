#![cfg(target_arch = "wasm32")]
use std::sync::LazyLock;

use fframes_editor_controller::prelude::*;
use pixel_memory_example::{
    rand::{rngs::StdRng, SeedableRng},
    PixelVideo, RandomPhotos,
};

impl_wasm_bridge_for!(PixelVideo<'static>);

static PHOTOS: LazyLock<Vec<String>> = LazyLock::new(|| filenames("jpg"));
static VIDEOS: LazyLock<Vec<String>> = LazyLock::new(|| filenames("mp4"));

fn filenames(extension: &str) -> Vec<String> {
    include_str!(concat!(env!("OUT_DIR"), "/filenames.txt"))
        .lines()
        .filter(|name| {
            name.rsplit_once('.')
                .is_some_and(|(_, ext)| ext == extension)
        })
        .map(String::from)
        .collect()
}

#[wasm_bindgen]
pub fn create_wasm_bridge(include_clips: Option<bool>) -> WasmBridge {
    console_error_panic_hook::set_once();
    // Match the seed and inputs used by the native snapshot suite.
    let mut rng = StdRng::seed_from_u64(48);
    let photos = RandomPhotos::new_from_static_list(&mut rng, &PHOTOS, &VIDEOS);
    WasmBridge::new(PixelVideo::new_random_scenes(
        "revenge.mp3",
        "They say dogs live shorter lives because they already know how to love unconditionally",
        &mut rng,
        // The native example skips clips with no static duration. Opt in to
        // planning those scenes before the browser loads their metadata.
        if include_clips.unwrap_or(false) {
            None
        } else {
            Some(&())
        },
        photos,
    ))
}
