#[cfg(all(
    not(test),
    feature = "dynamic-linking",
    any(target_os = "macos", target_os = "linux"),
    not(target_feature = "crt-static")
))]
use fframes_dylib as _;

use fframes::{
    CombinedMediaProvider, EncoderOptions, MediaDirectory, MediaProcessingOptions, MediaProvider,
    RenderOptions, StaticMediaProvider, cli,
};
use film::{FOOTAGE, FRAMES, FilmMedia, FilmVideo};
use std::process::ExitCode;

fn main() -> ExitCode {
    let media = FilmMedia::prepare().expect("embedded media");
    let files;
    let live;
    let combined;
    let provider: &dyn MediaProvider = if FOOTAGE.is_some() {
        files = MediaDirectory::read_folder(concat!(env!("CARGO_MANIFEST_DIR"), "/assets"))
            .expect("footage folder");
        // The clip is silent, so skip its soundtrack.
        live = files
            .process_media_source_with_options(MediaProcessingOptions {
                decode_video_audio: false,
            })
            .expect("footage");
        combined = CombinedMediaProvider::from([&media as &dyn MediaProvider, &live]);
        &combined
    } else {
        &media
    };
    cli::new(
        &FilmVideo,
        RenderOptions {
            media: Some(provider),
            video_encoder_options: EncoderOptions {
                preferred_encoder: Some("libx264"),
                // A single encoder for a short clip. Faster presets can produce larger files.
                segment_frames: Some(FRAMES),
                codec_params: Some(&[
                    ("crf", "16"),
                    ("preset", "ultrafast"),
                    ("tune", "animation"),
                    ("threads", "4"),
                ]),
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .run()
}
