//! A clip uses a different decoder when the caller asks for the original mosaic.

use std::path::Path;

use fframes::{Clip, FFramesContext, FFramesMode, Frame, MediaDirectory, TimeBase, VideoSize};

#[test]
fn retained_raw_clip_survives_seeks_and_decoder_drop() {
    // Older linked libraries are covered by the unsupported-build test in fframes-media.
    use fframes::ffmpeg_sys_fframes::{avcodec_find_decoder_by_name, avcodec_version};
    if unsafe { avcodec_version() } >> 16 < 63
        || unsafe { avcodec_find_decoder_by_name(c"prores_raw".as_ptr()) }.is_null()
    {
        return;
    }
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../fframes-media/tests/fixtures/prores_raw");
    let (directory, _) = MediaDirectory::read_folder_with_report(dir).unwrap();
    let media = directory.process_media_source().unwrap();
    let ctx = FFramesContext {
        time_base: TimeBase {
            fps: 25,
            sample_rate: 48_000,
        },
        current_video_size: VideoSize {
            width: 30,
            height: 14,
        },
        duration_in_frames: 5,
        mode: FFramesMode::Renderer,
        scenes: None,
        media_source: Some(&media),
        font_source: None,
        abort_signal: None,
    };
    let clip = Clip::new("prores_raw.mov", 0.0..0.12).at(0.04);
    let mut frame = Frame::new(0, 0, 25);
    assert!(clip.prores_raw_frame(&frame, &ctx).unwrap().is_none());
    frame.index = 1;
    assert!(clip.frame(&frame, &ctx).is_some());
    let first = clip.prores_raw_frame(&frame, &ctx).unwrap().unwrap();
    frame.index = 3;
    let last = clip.prores_raw_frame(&frame, &ctx).unwrap().unwrap();
    frame.index = 1;
    let again = clip.prores_raw_frame(&frame, &ctx).unwrap().unwrap();
    frame.index = 4;
    assert!(clip.prores_raw_frame(&frame, &ctx).unwrap().is_none());
    drop(frame);

    let first = first.develop(0.).unwrap();
    let last = last.develop(0.).unwrap();
    assert_eq!(first.metadata.width, 30);
    assert_eq!(last.metadata.width, 27);
    // Only the last frame of the trim has a matrix that swaps red and blue.
    assert!(last.image.data[0] > last.image.data[2]);
    assert_eq!(first.image.data, again.develop(0.).unwrap().image.data);
    assert_ne!(first.image.id, last.image.id);
}
