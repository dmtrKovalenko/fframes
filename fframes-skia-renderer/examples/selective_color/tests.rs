use super::{Comparison, Controls, Shader, Video, cli};
use cli::clap::Parser;
use fframes::{Previewer, RenderOptions, rendered_image};
use fframes_skia_renderer::{SkiaCpuCtx, SkiaFrameRenderer, render::compile_shader};

fn controls(args: &[&str]) -> Controls {
    cli::Cli::<Controls>::try_parse_from(
        ["selective_color"].into_iter().chain(args.iter().copied()),
    )
    .unwrap()
    .app
}

fn scene(controls: Controls, pixel: impl Fn(usize, usize) -> [u8; 4]) -> Comparison<'static> {
    let mut image = Vec::with_capacity(480 * 320 * 4);
    for y in 0..320 {
        for x in 0..480 {
            image.extend(pixel(x, y));
        }
    }
    let shader = Shader::sksl(include_str!("selection.sksl"));
    compile_shader(&shader).expect("selective color shader");
    Comparison {
        controls,
        shader,
        image: Some(rendered_image(480, 320, image)),
    }
}

fn frame(video: &Comparison<'_>) -> Vec<u8> {
    let cpu = SkiaCpuCtx::new(Comparison::WIDTH, Comparison::HEIGHT);
    let mut renderer = SkiaFrameRenderer::new(&cpu);
    let mut preview = Previewer::new(video, &RenderOptions::default()).unwrap();
    preview.render(0, &mut renderer).unwrap().pixels
}

fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 4] {
    let i = (y * Comparison::WIDTH + x) * 4;
    pixels[i..i + 4].try_into().unwrap()
}

#[test]
fn matte_wraps_hue_and_excludes_neutrals_shadows_and_highlights() {
    let colors = [
        [255, 0, 4],
        [255, 4, 0], // Both sides of red.
        [250, 50, 0],
        [250, 0, 50], // Exactly ±12 degrees.
        [250, 75, 0],
        [250, 0, 75], // Halfway into the feather.
        [250, 100, 0],
        [0, 255, 0],
        [0, 0, 255],
        [0, 255, 255],
        [140, 116, 116],
        [255, 231, 231],
        [36, 0, 0],
        [130, 130, 130],
    ];
    // Also ensure the hue width can coexist with the contact sheet width.
    let c = controls(&[
        "--matte",
        "--amount",
        "0",
        "--hue-width",
        "12",
        "strip",
        "--width",
        "480",
    ]);
    let mut video = scene(c, |x, _| {
        let [r, g, b] = colors[x % colors.len()];
        [r, g, b, 255]
    });
    let soft = frame(&video);
    for (x, target) in [255, 255, 255, 255, 128, 128, 0, 0, 0, 0, 0, 0, 0, 0]
        .into_iter()
        .enumerate()
    {
        let [r, g, b, a] = pixel(&soft, 480 + x, 0);
        assert_eq!([r, r, r, 255], [r, g, b, a]);
        assert!(
            r.abs_diff(target) <= 1,
            "swatch {x}: got {r}, expected {target}"
        );
    }
    video.controls.feather = 0.;
    for width in [12., 120.] {
        video.controls.hue_width = width;
        video.controls.hue = 0.;
        let zero = frame(&video);
        video.controls.hue = 360.;
        assert!(frame(&video) == zero);
        let count = if width < 100. { 4 } else { 9 };
        for x in 0..colors.len() {
            assert_eq!(
                pixel(&zero, 480 + x, 0)[0],
                if x < count { 255 } else { 0 },
                "swatch {x} at {width}"
            );
        }
    }
}

#[test]
fn full_saturation_includes_dark_red_and_pale_red() {
    let c = controls(&[
        "--matte",
        "--min-sat",
        "1",
        "--softness",
        "0",
        "--min-light",
        "0",
        "--max-light",
        "1",
    ]);
    let video = scene(c, |x, y| {
        let v = x.min(255) as u8;
        if y == 0 {
            [v, 0, 0, 255]
        } else {
            [255, v, v, 255]
        }
    });
    let pixels = frame(&video);
    for x in 0..256 {
        assert_eq!(pixel(&pixels, 480 + x, 0)[0], if x == 0 { 0 } else { 255 });
        assert_eq!(
            pixel(&pixels, 480 + x, 1)[0],
            if x == 255 { 0 } else { 255 }
        );
    }
}

#[test]
fn mix_changes_rgb_only_and_seeks_leave_the_original_intact() {
    let video = scene(controls(&["--shift", "120"]), |x, _| {
        let a = x.min(255) as u8;
        [a, 0, 0, a] // Premultiplied red at every alpha.
    });
    let cpu = SkiaCpuCtx::new(Comparison::WIDTH, Comparison::HEIGHT);
    let mut renderer = SkiaFrameRenderer::new(&cpu);
    let mut preview = Previewer::new(&video, &RenderOptions::default()).unwrap();
    let full = preview.render(24, &mut renderer).unwrap().pixels;
    let bypass = preview.render(0, &mut renderer).unwrap().pixels;
    let half = preview.render(12, &mut renderer).unwrap().pixels;
    assert!(full == preview.render(24, &mut renderer).unwrap().pixels);
    for a in 0..=255_u8 {
        let x = usize::from(a);
        let input = if a == 0 { [0; 4] } else { [255, 0, 0, a] };
        assert_eq!(pixel(&bypass, x + 480, 80), input);
        assert_eq!(pixel(&full, x, 80), input);
        assert_eq!(
            pixel(&full, x + 480, 80),
            if a == 0 { [0; 4] } else { [0, 255, 0, a] }
        );
        assert_eq!(pixel(&half, x + 480, 80)[3], a);
    }
    let [r, g, b, a] = pixel(&half, 735, 80);
    assert!(r.abs_diff(128) <= 1 && g.abs_diff(128) <= 1 && [b, a] == [0, 255]);
    assert!(full[320 * 960 * 4..] == bypass[320 * 960 * 4..]);
}

#[test]
fn window_selects_one_region_and_feathers_its_outside_edge() {
    let video = scene(
        controls(&["--matte", "--radius", "0.1", "--edge", "0.05"]),
        |_, _| [255, 0, 0, 255],
    );
    let mask = frame(&video);
    for x in 240..320 {
        let radius = (x as f32 + 0.5 - 240.).hypot(0.5);
        let t = ((radius - 32.) / 16.).clamp(0., 1.);
        let expected = (255. * (1. - t * t * (3. - 2. * t))).round() as u8;
        assert!(pixel(&mask, 480 + x, 160)[0].abs_diff(expected) <= 1);
    }
}
