use fframes_three_d::*;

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
