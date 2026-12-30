use fframes_three_d::*;

#[test]
fn linear_frames_require_exact_storage() {
    assert!(LinearFrame::from_rgba(0, 0, Vec::new()).is_none());
    assert!(LinearFrame::from_rgba(2, 1, vec![Vec4::ZERO]).is_none());
    assert!(LinearFrame::from_rgba(u32::MAX, u32::MAX, vec![Vec4::ZERO]).is_none());
    let mut frame = LinearFrame::from_rgba(1, 2, vec![Vec4::ONE; 2]).unwrap();
    let transposed = LinearFrame::from_rgba(2, 1, vec![Vec4::ZERO; 2]).unwrap();
    assert!(!frame.overlay(&transposed));
    assert_eq!(frame.pixels(), &[Vec4::ONE; 2]);
}

#[test]
fn over_preserves_coverage_and_additive_light() {
    let mut base = LinearFrame::from_rgba(2, 1, vec![vec4(0., 1., 0., 0.5); 2]).unwrap();
    let ink =
        LinearFrame::from_rgba(2, 1, vec![vec4(2., 0., 0., 0.25), vec4(0., 0., 5., 0.)]).unwrap();
    assert!(base.overlay(&ink));
    assert_eq!(
        base.pixels(),
        &[vec4(2., 0.75, 0., 0.625), vec4(0., 1., 5., 0.5)]
    );
}

fn check_linear(renderer: &Renderer) {
    let mut scene = Scene::new().background(Background::Transparent);
    scene.add(Node::mesh(
        Geometry::plane(0.75, 0.75),
        Material::unlit(Rgb(vec3(6., 1., 0.25))).opacity(0.5),
    ));
    let camera = Camera::perspective(45.).at(0., 0., 2.).focus(2., 4.);
    let linear = renderer.render_linear(&scene, &camera);
    assert_eq!((linear.width(), linear.height()), (77, 53));
    assert_eq!(linear.pixels()[0], Vec4::ZERO);
    let center = linear.pixels()[26 * 77 + 38];
    assert!(
        center.abs_diff_eq(vec4(3., 0.5, 0.125, 0.5), 0.002),
        "{center:?}"
    );
    let display = linear.develop(renderer);
    let direct = renderer.render_pixels(&scene, &camera);
    let error: u64 = direct
        .rgba
        .iter()
        .zip(&display.rgba)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    if renderer.uses_gpu() {
        assert!(error < direct.rgba.len() as u64, "total error {error}");
    } else {
        assert_eq!(error, 0);
    }
}

#[test]
fn exposure_and_bloom_run_once_after_compositing() {
    let renderer = Renderer::new(77, 53).exposure(0.25).bloom(Bloom::default());
    check_linear(&renderer.clone().cpu());
    if renderer.uses_gpu() {
        check_linear(&renderer);
    }
}
