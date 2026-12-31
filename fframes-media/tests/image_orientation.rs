//! Photos with an EXIF orientation decode upright.
#![cfg(not(target_arch = "wasm32"))]

use fframes_media::ImageData;
use image::{ImageFormat, Rgb, RgbImage};

/// A 32x16 JPEG, the left half red and the right half blue, with an EXIF `orientation`.
fn photo(orientation: u8) -> Vec<u8> {
    let pixels = RgbImage::from_fn(32, 16, |x, _| {
        Rgb(if x < 16 { [255, 0, 0] } else { [0, 0, 255] })
    });
    let mut jpeg = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut jpeg, ImageFormat::Jpeg).unwrap();
    let mut jpeg = jpeg.into_inner();

    // An APP1 segment with one big-endian TIFF directory that holds only the orientation.
    let mut exif = b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01".to_vec();
    exif.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation, 0, 0]);
    exif.extend([0; 4]);
    jpeg.splice(2..2, exif);
    jpeg
}

#[test]
fn photos_decode_upright() {
    // The size and the corner that shows the red half of the stored picture.
    for (orientation, size, red) in [
        (1, (32, 16), (0, 0)),
        (3, (32, 16), (31, 0)),
        (6, (16, 32), (0, 0)),
        (8, (16, 32), (0, 31)),
    ] {
        let photo = photo(orientation);
        let image = ImageData::new_from_bytes("photo.jpg", &photo).unwrap();
        assert_eq!(
            (image.metadata.width, image.metadata.height),
            size,
            "orientation {orientation}"
        );

        let is_red = |(x, y): (u32, u32)| {
            let pixel = ((y * size.0 + x) * 4) as usize;
            image.image.data[pixel] > 200
        };
        let opposite = (size.0 - 1 - red.0, size.1 - 1 - red.1);
        assert!(is_red(red), "orientation {orientation}");
        assert!(!is_red(opposite), "orientation {orientation}");
    }
}
