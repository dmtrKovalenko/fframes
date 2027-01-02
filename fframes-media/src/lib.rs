#![allow(unsafe_op_in_unsafe_fn)]
mod audio;
mod error;
mod font;
mod images;
pub mod log;
mod raw_file;
pub mod subtitles;
mod subtitles_data;
mod video_types;

pub use audio::*;
pub use bytemuck;
pub use error::*;
pub use font::*;
pub use images::*;
pub use raw_file::*;
pub use subtitles::*;
pub use video_types::*;

#[cfg(target_arch = "wasm32")]
thread_local! {
    pub static IS_PREVIEW_RENDERING: std::sync::atomic::AtomicBool = const { std::sync::atomic::AtomicBool::new(false) };
    /// Downsampling factor for expensive 3D layers during playback and filmstrip rendering.
    #[doc(hidden)]
    pub static WEB_IMAGE_DIVISOR: std::cell::Cell<u32> = const { std::cell::Cell::new(1) };
}

#[cfg(not(target_arch = "wasm32"))]
mod audio_decoder;
#[cfg(not(target_arch = "wasm32"))]
mod directory_audio;
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub use directory_audio::DirectoryAudio;
#[cfg(not(target_arch = "wasm32"))]
mod gpu_frames;
#[cfg(not(target_arch = "wasm32"))]
pub mod libav_log;
#[cfg(not(target_arch = "wasm32"))]
mod video_decoder;
#[cfg(all(feature = "vulkan", not(target_arch = "wasm32")))]
mod vulkan_device;
#[cfg(not(target_arch = "wasm32"))]
pub use ffmpeg_sys_fframes;
#[cfg(not(target_arch = "wasm32"))]
pub use gpu_frames::{
    GpuVideoFrame, gpu_video_image, release_unused_gpu_frames, resolve_gpu_video_frame,
    set_gpu_frame_budget,
};
#[cfg(not(target_arch = "wasm32"))]
pub use video_decoder::*;
#[cfg(all(feature = "vulkan", not(target_arch = "wasm32")))]
pub use vulkan_device::shared_vulkan_device;
// For fframes shaders and wgpu layers, not public API.
#[cfg(not(target_arch = "wasm32"))]
#[doc(hidden)]
pub mod markers;
#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
pub use wgpu;
#[cfg(all(feature = "wgpu", not(target_arch = "wasm32")))]
pub mod wgpu_layer;

#[cfg(feature = "exif")]
pub use exif;
