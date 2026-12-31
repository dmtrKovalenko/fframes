//! Photos with an EXIF orientation decode upright.
#![cfg(not(target_arch = "wasm32"))]

use fframes_media::ImageData;
use image::{ImageFormat, Rgb, RgbImage};

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255; 3];

/// A 64x32 JPEG, red and green over blue and white, with an EXIF `orientation`.
fn photo(orientation: u8) -> Vec<u8> {
    let pixels = RgbImage::from_fn(64, 32, |x, y| {
        Rgb(match (x < 32, y < 16) {
            (true, true) => RED,
            (false, true) => GREEN,
            (true, false) => BLUE,
            (false, false) => WHITE,
        })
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
    // The size and the colors of the top left, top right, bottom left and bottom right corners.
    for (orientation, size, corners) in [
        (1, (64, 32), [RED, GREEN, BLUE, WHITE]),
        (3, (64, 32), [WHITE, BLUE, GREEN, RED]),
        (6, (32, 64), [BLUE, RED, WHITE, GREEN]),
        (8, (32, 64), [GREEN, WHITE, RED, BLUE]),
    ] {
        let photo = photo(orientation);
        let image = ImageData::new_from_bytes("photo.jpg", &photo).unwrap();
        assert_eq!(
            (image.metadata.width, image.metadata.height),
            size,
            "orientation {orientation}"
        );

        let (right, bottom) = (size.0 - 1, size.1 - 1);
        let decoded = [(0, 0), (right, 0), (0, bottom), (right, bottom)].map(|(x, y)| {
            let pixel = ((y * size.0 + x) * 4) as usize;
            // JPEG is lossy: round every channel to 0 or 255.
            [0, 1, 2].map(|channel| {
                if image.image.data[pixel + channel] > 127 {
                    255
                } else {
                    0
                }
            })
        });
        assert_eq!(decoded, corners, "orientation {orientation}");
    }
}
