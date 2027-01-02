#![cfg(not(target_arch = "wasm32"))]

use fframes_media::ImageData;

#[test]
fn a_sideways_jpeg_decodes_upright() {
    // Stored as 32×16 with a white square at bottom left. EXIF 6 rotates it clockwise.
    let jpeg = include_bytes!("fixtures/portrait.jpg");
    let photo = ImageData::new_from_bytes("portrait.jpg", jpeg).unwrap();

    assert_eq!((photo.metadata.width, photo.metadata.height), (16, 32));
    assert!(photo.image.data[0] > 240, "expected white at top left");
}
