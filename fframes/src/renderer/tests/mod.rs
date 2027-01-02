#[cfg(feature = "cpu_renderer")]
mod alpha_render_tests;
#[cfg(all(feature = "cpu_renderer", feature = "vpx"))]
mod container_tests;
#[cfg(feature = "cpu_renderer")]
mod decoder_tests;
#[cfg(feature = "cpu_renderer")]
mod gif_render_tests;
#[cfg(all(feature = "cpu_renderer", feature = "lottie"))]
mod lottie_tests;
mod preview_tests;
#[cfg(feature = "cpu_renderer")]
mod svgr_image_tests;
#[cfg(feature = "cpu_renderer")]
mod text_motion_tests;
#[cfg(all(feature = "cpu_renderer", feature = "lottie"))]
mod track_matte_tests;
#[cfg(feature = "cpu_renderer")]
mod wrapped_text_tests;
mod yuv420_conversion_tests;
#[cfg(feature = "cpu_renderer")]
mod yuv_matrix_render_tests;
