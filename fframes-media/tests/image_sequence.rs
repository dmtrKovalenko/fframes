#![cfg(not(target_arch = "wasm32"))]

use fframes_media::{ImageData, ImageSequence};
use image::{DynamicImage, ImageBuffer, Rgb, RgbImage, Rgba, RgbaImage};
use std::{
    fs, io,
    path::PathBuf,
    sync::{Arc, Barrier},
    thread,
};

struct Plates(PathBuf);

impl Plates {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("fframes-plates-{}-{name}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn png(&self, name: &str, value: u8) -> PathBuf {
        let path = self.0.join(name);
        RgbaImage::from_pixel(2, 3, Rgba([value, 0, 0, 255]))
            .save(&path)
            .unwrap();
        path
    }
}

impl Drop for Plates {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn explicit_order_repeats_and_live_frames_survive_seeks() {
    let files = Plates::new("order");
    let paths = (1001..=1007)
        .step_by(2)
        .map(|i| files.png(&format!("plate_{i}.png"), (i - 1000) as u8))
        .collect::<Vec<_>>();
    let sequence = ImageSequence::read([&paths[3], &paths[0], &paths[1], &paths[3]]).unwrap();
    drop(files); // No reads after construction, even when revisiting an evicted index.
    assert_eq!(sequence.len(), 4);
    assert!(!sequence.is_empty());
    let at = |i| sequence.frame(i).unwrap().unwrap().href();
    let held = at(0);
    assert_eq!(held.data[0], 7);
    let id = held.id.clone();
    let weak = Arc::downgrade(&held);
    assert_eq!(at(1).data[0], 1);
    assert!(Arc::ptr_eq(&held, &at(0)));
    assert_eq!(at(2).data[0], 3);
    drop(held);
    assert!(
        weak.upgrade().is_none(),
        "inactive pixels must be reclaimable"
    );
    assert_eq!(at(0).id, id);
    let last = Arc::downgrade(&at(3));
    assert!(Arc::ptr_eq(&last.upgrade().unwrap(), &at(3)));
    let href = at(3);
    drop(sequence);
    assert_eq!(href.data[0], 7);
}

#[test]
fn equal_names_and_new_snapshots_have_distinct_renderer_keys() {
    let a = Plates::new("a");
    let b = Plates::new("b");
    let first = a.png("frame.png", 51);
    let second = b.png("frame.png", 153);
    let original = ImageSequence::read([&first, &second]).unwrap();
    let next = ImageSequence::read([a.png("frame.png", 255)]).unwrap();
    let a = original.frame(0).unwrap().unwrap();
    let b = original.frame(1).unwrap().unwrap();
    let c = next.frame(0).unwrap().unwrap();
    assert_eq!(a.filename, "frame.png");
    assert_eq!(a.filename, b.filename);
    assert_ne!(a.image.id, b.image.id);
    assert_ne!(a.image.id, c.image.id);
    assert_eq!([a, b, c].map(|i| i.image.data[0]), [51, 153, 255]);
}

#[test]
fn gaps_and_corrupt_images_do_not_shift_later_frames() {
    let files = Plates::new("gaps");
    let valid = files.png("0003.png", 153);
    let gap = files.0.join("0002.png");
    let missing = ImageSequence::read([&valid, &gap, &valid]).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);
    assert!(missing.to_string().contains("frame 1"));
    assert!(missing.to_string().contains("0002.png"));

    fs::write(&gap, b"\x89PNG\r\n\x1a\n").unwrap();
    let wrong = files.0.join("0001.png");
    fs::write(&wrong, b"BM unsupported bitmap").unwrap();
    let seq = ImageSequence::read([wrong, gap, valid]).unwrap();
    for (i, name) in [(0, "0001.png"), (1, "0002.png")] {
        let error = seq.frame(i).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(error.to_string().contains(&format!("frame {i}")));
        assert!(error.to_string().contains(name));
    }
    assert_eq!(seq.frame(2).unwrap().unwrap().image.data[0], 153);
    assert!(seq.frame(3).unwrap().is_none());
    assert!(seq.frame(usize::MAX).unwrap().is_none());
    let empty = ImageSequence::read(Vec::<PathBuf>::new()).unwrap();
    assert!(empty.is_empty());
    assert!(empty.frame(0).unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn missing_path_preserves_non_utf8_bytes_on_one_line() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let files = Plates::new("bytes");
    let path = files.0.join(OsStr::from_bytes(b"plate\xff\n.png"));
    let error = ImageSequence::read([path]).unwrap_err();
    let message = error.to_string();
    assert!(message.contains(r"plate\xFF\n.png"), "{message}");
    assert!(!message.contains('\n'));
}

#[test]
fn original_bytes_and_premultiplied_pixels_match_single_images() {
    let files = Plates::new("pixels");
    let png = files.0.join("0001.PNG");
    let jpg = files.0.join("0003.JPEG");
    let rgba = ImageBuffer::from_fn(3, 1, |x, _| match x {
        0 => Rgba([65535_u16, 128 * 257, 0, 128 * 257]),
        1 => Rgba([65535, 65535, 65535, 0]),
        _ => Rgba([128, 129, 65535, 65535]),
    });
    DynamicImage::ImageRgba16(rgba).save(&png).unwrap();
    RgbImage::from_pixel(5, 7, Rgb([51, 100, 150]))
        .save(&jpg)
        .unwrap();
    let seq = ImageSequence::read([&png, &jpg]).unwrap();
    for (index, path) in [png, jpg].iter().enumerate() {
        let bytes = fs::read(path).unwrap();
        let expected = ImageData::new_from_bytes("single", &bytes).unwrap();
        let image = seq.frame(index).unwrap().unwrap();
        assert_eq!(image.metadata, expected.metadata);
        assert_eq!(image.image.data, expected.image.data);
        assert_eq!(image.get_container_bytes().unwrap().as_ref(), bytes);
    }
    let pixels = seq.frame(0).unwrap().unwrap().href();
    assert_eq!(
        pixels.data.as_ref(),
        &[128, 64, 0, 128, 0, 0, 0, 0, 0, 1, 255, 255]
    );
}

#[test]
fn workers_share_the_same_active_index() {
    let files = Plates::new("workers");
    let sequence = ImageSequence::read([files.png("a.png", 51), files.png("b.png", 255)]).unwrap();
    let start = Barrier::new(8);
    thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|i| {
                let (start, sequence) = (&start, &sequence);
                scope.spawn(move || {
                    start.wait();
                    sequence.frame(i % 2).unwrap().unwrap().href()
                })
            })
            .collect();
        let images: Vec<_> = workers.into_iter().map(|w| w.join().unwrap()).collect();
        assert!(!Arc::ptr_eq(&images[0], &images[1]));
        for (i, image) in images.iter().enumerate() {
            assert!(Arc::ptr_eq(image, &images[i % 2]));
        }
    });
}
