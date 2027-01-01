use fframes_three_d::*;

fn split_scene() -> Scene {
    let mut scene = Scene::new();
    scene.add(Node::mesh(Geometry::plane(1., 2.), Material::standard(Rgb::WHITE)).at(-0.5, 0., 0.));
    scene.add(Node::mesh(Geometry::plane(1., 2.), Material::standard(Rgb::WHITE)).at(0.5, 0., 0.));
    scene
}

fn view() -> Camera {
    Camera::orthographic(2.).at(0., 0., 2.)
}

fn frame(shape: u32, pixel: impl Fn(u32, u32) -> Vec4) -> LinearFrame {
    let mut data = Vec::new();
    for y in 0..shape {
        for x in 0..shape {
            data.push(pixel(x, y));
        }
    }
    LinearFrame::from_rgba(shape, shape, data).unwrap()
}

#[test]
fn spatial_filter_reduces_noise_without_crossing_a_silhouette() {
    let scene = split_scene();
    let guides = Renderer::new(32, 32)
        .guide_pass()
        .capture(&RayScene::new(&scene), &view(), None);
    let mut raw = frame(32, |x, y| {
        let signal = if x < 16 { Vec3::X } else { Vec3::Z };
        let n = if (x + y) % 2 == 0 { 0.2 } else { -0.2 };
        (signal * (1. + n)).extend(1.)
    });
    assert!(Denoiser::default().filter(&mut raw, &guides, None));
    let mut error = 0.;
    for (i, p) in raw.pixels().iter().enumerate() {
        let target = if i % 32 < 16 { Vec3::X } else { Vec3::Z };
        assert!(p.truncate().cross(target).length() < 1e-6);
        error += p.truncate().distance_squared(target);
    }
    assert!(error / 1024. < 0.002, "MSE {}", error / 1024.);
}

#[test]
fn reprojected_color_tracks_motion_and_clamps_a_lighting_change() {
    let mut previous = Scene::new();
    let id = previous
        .add(Node::mesh(Geometry::plane(3., 2.), Material::standard(Rgb::WHITE)).at(-0.25, 0., 0.));
    let mut current = previous.clone();
    current[id].position.x = 0.;
    let old = RayScene::new(&previous);
    let now = RayScene::new(&current);
    let pass = Renderer::new(16, 16).guide_pass();
    let past = pass.capture(&old, &view(), None);
    let guides = pass.capture(&now, &view(), Some((&old, &view())));
    let filter = Denoiser {
        passes: 0,
        history: 0.75,
        ..Denoiser::default()
    };
    let mut raw = frame(16, |x, y| {
        Vec3::splat(if (x + y) % 2 == 0 { 1. } else { 0. }).extend(1.)
    });
    let last = frame(16, |x, _| {
        Vec3::splat(if x == 6 { 0.25 } else { 0.9 }).extend(1.)
    });
    assert!(filter.filter(&mut raw, &guides, Some((&last, &past))));
    assert!((raw.pixels()[8 * 16 + 8].x - 0.4375).abs() < 1e-5);
    let mut dark = frame(16, |_, _| Vec4::W);
    assert!(filter.filter(&mut dark, &guides, Some((&last, &past))));
    assert!(dark.pixels().iter().all(|p| *p == Vec4::W));
}

#[test]
fn cuts_missing_guides_and_transparent_pixels_are_safe() {
    let scene = split_scene();
    let pose = RayScene::new(&scene);
    let guide = Renderer::new(16, 16)
        .guide_pass()
        .capture(&pose, &view(), None);
    let mut raw = frame(16, |x, _| {
        if x == 7 {
            Vec4::X
        } else {
            vec4(0.4, 0.1, 0.2, 0.5)
        }
    });
    let original = raw.clone();
    let wrong = frame(1, |_, _| Vec4::ONE);
    assert!(!Denoiser::default().filter(&mut raw, &guide, Some((&wrong, &guide))));
    assert_eq!(raw.pixels(), original.pixels());
    let filter = Denoiser {
        passes: 0,
        ..Denoiser::default()
    };
    let last = frame(16, |_, _| Vec4::W);
    assert!(filter.filter(&mut raw, &guide, Some((&last, &guide))));
    assert_eq!(raw.pixels(), original.pixels());
    assert!(Denoiser::default().filter(&mut raw, &guide, None));
    for (a, b) in raw.pixels().iter().zip(original.pixels()) {
        assert!(a.abs_diff_eq(*b, 1e-5));
    }
}
