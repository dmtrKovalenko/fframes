use std::f32::consts::FRAC_PI_4;

use fframes_three_d::*;

#[test]
fn blade_samples_fill_the_iris_uniformly() {
    let iris = Aperture::polygon(4).rotate(FRAC_PI_4).aspect(0.5);
    let mut mean = Vec2::ZERO;
    let mut second = Vec2::ZERO;
    for y in 0..256 {
        for x in 0..64 {
            let p = iris.sample(vec2((x as f32 + 0.5) / 64., (y as f32 + 0.5) / 256.));
            assert!(p.x.abs() <= 0.354 && p.y.abs() <= 0.708);
            mean += p;
            second += p * p;
        }
    }
    mean /= 16384.;
    second /= 16384.;
    assert!(mean.length() < 1e-5);
    assert!(second.abs_diff_eq(vec2(1. / 24., 1. / 6.), 0.0002));
}

#[test]
fn exposure_offsets_follow_shutter_angle_phase_and_response() {
    let shutter = Shutter::new(180.);
    assert_eq!(shutter.offsets(2).collect::<Vec<_>>(), vec![-0.125, 0.125]);
    assert_eq!(shutter.phase(0.25).offsets(0).next(), Some(0.25));
    assert_eq!(Shutter::new(0.).offsets(5).len(), 1);
    let variance = |shutter: Shutter| shutter.offsets(4096).map(|x| x * x).sum::<f32>() / 4096.;
    assert!((variance(shutter) - 1. / 48.).abs() < 1e-5);
    assert!((variance(shutter.ramp(0.5)) - 1. / 96.).abs() < 1e-5);
}

#[test]
fn both_renderers_accumulate_linear_light_at_the_same_times() {
    let shutter = Shutter::new(210.).phase(0.125).ramp(0.3);
    let moment = |t: f32| {
        (
            Scene::new().background(Background::Color(Rgb::linear(8. * (1. + t), 0., 0.))),
            Camera::default(),
        )
    };
    let renderer = Renderer::new(5, 3).cpu();
    let raster = renderer.render_exposure(shutter, 7, moment);
    let traced = renderer
        .ray_traced()
        .samples(3)
        .render_exposure(shutter, 7, moment);
    for (a, b) in raster.pixels().iter().zip(traced.pixels()) {
        assert!(a.abs_diff_eq(*b, 1e-5));
        assert!(b.abs_diff_eq(vec4(9., 0., 0., 1.), 1e-5));
    }
}

#[test]
fn mechanical_vignetting_preserves_alpha_and_ignores_pinhole_views() {
    let scene = Scene::new().background(Background::Color(Rgb::WHITE));
    let tracer = Renderer::new(9, 9)
        .cpu()
        .antialias(false)
        .ray_traced()
        .samples(256)
        .aperture(Aperture::default().vignetting(1.));
    let camera = Camera::perspective(35.);
    let pinhole = tracer.render_linear(&scene, &camera);
    assert!(pinhole.pixels().iter().all(|p| *p == Vec4::ONE));
    let wide = tracer.render_linear(&scene, &camera.focus(5., 16.));
    assert_eq!(wide.pixels()[40], Vec4::ONE);
    assert!(wide.pixels()[0].x < 0.6 && wide.pixels()[0].x > 0.3);
    assert!(wide.pixels().iter().all(|p| (p.w - 1.).abs() < 1e-6));
}
