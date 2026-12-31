#![cfg(not(target_arch = "wasm32"))]

use fframes_media::ImageSequence;
use image::{Rgba, RgbaImage};
use std::{fs, io, sync::Arc};

#[test]
fn a_sequence_decodes_its_files_in_order_and_names_a_broken_one() {
    let dir = std::env::temp_dir().join(format!("fframes-sequence-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let files = [10, 20].map(|value| {
        let path = dir.join(format!("{value}.png"));
        RgbaImage::from_pixel(2, 3, Rgba([value, 0, 0, 255]))
            .save(&path)
            .unwrap();
        path
    });
    let broken = dir.join("broken.png");
    fs::write(&broken, b"not an image").unwrap();

    let missing = ImageSequence::read([dir.join("missing.png")]).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    assert!(missing.to_string().contains("missing.png"));

    let sequence = ImageSequence::read([&files[1], &files[0], &files[1], &broken]).unwrap();
    // The files were read, rendering does no I/O.
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(sequence.len(), 4);
    let frame = |index| sequence.frame(index).unwrap().unwrap().href();
    let first = frame(0);
    assert_eq!((first.width, first.height, first.data[0]), (2, 3, 20));
    assert_eq!(frame(1).data[0], 10);
    assert!(Arc::ptr_eq(&first, &frame(0)));
    // The same file at another index, renderers cache by id.
    assert_ne!(first.id, frame(2).id);

    let error = sequence.frame(3).unwrap_err();
    assert!(error.to_string().contains("broken.png"));
    assert!(sequence.frame(4).unwrap().is_none());
}
