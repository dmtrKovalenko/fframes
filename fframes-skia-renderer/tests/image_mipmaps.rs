//! An image drawn below half its size is sampled from mipmaps, above that it is not.
//! Frames that switch between the two must not change which image is drawn.

use std::{collections::HashMap, fmt::Write, sync::Arc};

use fframes::{Color, FrameRenderer, usvgr};
use fframes_skia_renderer::{SkiaBackend, SkiaCpuCtx, SkiaFrameRenderer};

const SIZE: usize = 400;
const COLORS: [[u8; 4]; 3] = [[230, 40, 40, 255], [40, 200, 60, 255], [40, 90, 230, 255]];

/// Three images side by side per row: 32px (mipmaps) in the first row, 100px in the second.
fn tree(
    images: &HashMap<String, Arc<usvgr::PreloadedImageData>>,
    small: bool,
    large: bool,
) -> usvgr::Tree {
    let mut content = String::new();
    for (shown, y, size) in [(small, 0, 32), (large, 100, 100)] {
        for i in (0..COLORS.len()).filter(|_| shown) {
            write!(
                content,
                r#"<image xlink:href="{i}" x="{}" y="{y}" width="{size}" height="{size}"/>"#,
                i * 100,
            )
            .unwrap();
        }
    }
    usvgr::Tree::from_str(
        &format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" width="{SIZE}" height="{SIZE}">{content}</svg>"#
        ),
        &usvgr::Options {
            image_data: Some(images),
            ..Default::default()
        },
        &usvgr::fontdb::Database::new(),
    )
    .expect("test SVG")
}

fn images_keep_their_place(backend: &impl SkiaBackend) {
    let images = COLORS
        .iter()
        .enumerate()
        .map(|(i, color)| {
            let id = i.to_string();
            let image =
                usvgr::PreloadedImageData::new(id.clone(), 128, 128, &color.repeat(128 * 128));
            (id, Arc::new(image))
        })
        .collect();

    let mut renderer = SkiaFrameRenderer::new(backend);
    let mut wrong = Vec::new();
    // The orders several generator threads can produce. Empty frames drop the images from
    // the render cache.
    let mut state = 1_u32;
    for frame in 0..200 {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        let (small, large) = [(true, false), (false, true), (true, true), (false, false)]
            [(state >> 16) as usize % 4];
        let rendered = renderer
            .render_tree(
                &tree(&images, small, large),
                Color::BLACK,
                SIZE as u32,
                SIZE as u32,
            )
            .expect("frame");
        for (shown, y) in [(small, 16), (large, 150)] {
            for (i, color) in COLORS.iter().enumerate().filter(|_| shown) {
                let at = (y * SIZE + i * 100 + 16) * 4;
                let pixel = &rendered.pixels[at..at + 4];
                if pixel.iter().zip(color).any(|(a, b)| a.abs_diff(*b) > 2) {
                    wrong.push((frame, y, i, pixel.to_vec()));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} wrong images, first {:?}",
        wrong.len(),
        &wrong[..wrong.len().min(4)]
    );
}

#[test]
fn images_keep_their_place_on_the_cpu() {
    images_keep_their_place(&SkiaCpuCtx::new(SIZE, SIZE));
}

#[cfg(all(target_os = "macos", feature = "metal"))]
#[test]
fn images_keep_their_place_on_metal() {
    if fframes_skia_renderer::metal::metal_rs::Device::system_default().is_none() {
        eprintln!("Metal device unavailable; skipping GPU comparison");
        return;
    }
    images_keep_their_place(
        &fframes_skia_renderer::metal::SkiaMetalCtx::new(SIZE, SIZE).expect("Metal context"),
    );
}
