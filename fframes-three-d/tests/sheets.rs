use std::f32::consts::PI;

use fframes_three_d::*;

#[test]
fn finite_layers_preserve_energy_in_the_lossless_limit() {
    let empty = Spectrum::default();
    let white = Spectrum::uniform(1.);
    assert!(white.daylight().0.abs_diff_eq(Vec3::ONE, 1e-6));
    assert_eq!(SheetLayer::diffuse(empty, empty), SheetLayer::dye(empty));
    for density in [1e-10, 0.01, 1., 8., 1e5, 1e25] {
        let layer = SheetLayer::diffuse(empty, Spectrum::uniform(density));
        let r = layer.front.0[0];
        let t = layer.through.0[0];
        assert!((r + t - 1.).abs() < 1e-6);
        assert!((t - 1. / (1. + density)).abs() < 1e-6);
        let absorbing = SheetLayer::diffuse(Spectrum::uniform(density), empty);
        assert_eq!(absorbing.front, empty);
        assert!((absorbing.through.0[0] - (-density).exp()).abs() < 1e-6);
    }
}

#[test]
fn two_half_layers_equal_a_whole_and_the_order_of_dye_is_visible() {
    let k = Spectrum::from_fn(|nm| 12. / (nm - 400.));
    let s = Spectrum::uniform(1.8);
    let half = SheetLayer::diffuse(k, s);
    let both = half.then(half);
    let full = SheetLayer::diffuse(Spectrum(k.0.map(|a| 2. * a)), Spectrum::uniform(3.6));
    for i in 0..8 {
        assert!((both.through.0[i] - full.through.0[i]).abs() < 1e-6);
        assert!((both.front.0[i] - full.front.0[i]).abs() < 1e-6);
        assert!(both.through.0[i] + both.front.0[i] <= 1.);
    }
    let dye = SheetLayer::dye(Spectrum::from_fn(|nm| if nm < 525. { 1. } else { 0. }));
    let outer = dye.then(full);
    let inner = full.then(dye);
    assert_eq!(outer.front, inner.back);
    assert_eq!(outer.through, inner.through);
    assert!(outer.front.daylight().b() < outer.back.daylight().b());
    let sheet: Sheet = outer.into();
    assert!((sheet.front.0 + sheet.through.0).max_element() <= 1.);
}

fn tracer() -> PathTracer {
    Renderer::new(1, 1)
        .cpu()
        .antialias(false)
        .ray_traced()
        .samples(1)
        .bounces(0)
}

#[test]
fn reverse_print_changes_with_viewpoint_and_stays_on_the_same_uv() {
    let mut scene = Scene::new();
    let front = Texture::from_fn(2, 2, |u, _| if u < 0.5 { Rgb(Vec3::X) } else { Rgb::BLACK });
    let back = Texture::from_fn(
        2,
        2,
        |u, _| if u < 0.5 { Rgb(Vec3::Y) } else { Rgb(Vec3::Z) },
    );
    let id = scene.add(
        Node::mesh(
            Geometry::plane(2., 2.),
            Material::unlit(Rgb::WHITE).map(front),
        )
        .optics(Optics::default().back_map(back)),
    );
    let view = |scene: &Scene, x: f32, z: f32| {
        let camera = Camera::orthographic(1.)
            .at(x, 0., z)
            .look_at(vec3(x, 0., 0.));
        tracer().render_linear(scene, &camera).pixels()[0].truncate()
    };
    assert_eq!(view(&scene, -0.5, 2.), Vec3::X);
    assert_eq!(view(&scene, -0.5, -2.), Vec3::Y);
    assert_eq!(view(&scene, 0.5, -2.), Vec3::Z);
    scene[id].rotation = euler(0., PI, 0.);
    assert!(view(&scene, 0.5, 2.).abs_diff_eq(Vec3::Y, 1e-6));
}

#[test]
fn backlighting_transmits_light_without_making_the_surface_transparent() {
    let through = vec3(0.5, 0.25, 0.125);
    let mut scene = Scene::new();
    let stock = Sheet::new(Rgb::WHITE, Rgb::BLACK, through);
    scene.add(
        Node::mesh(Geometry::plane(1., 1.), Material::standard(Rgb::WHITE))
            .optics(Optics::sheet(stock)),
    );
    scene.add(Node::light(Light::sun(Rgb::WHITE, PI, -Vec3::Z)));
    let frame = tracer().render_linear(&scene, &Camera::default());
    let pixel = frame.pixels()[0];
    assert!(
        pixel.abs_diff_eq((through * 0.96).extend(1.), 2e-6),
        "{pixel:?}"
    );
    let posed = RayScene::new(&scene);
    let forward = posed.transmittance(Ray::new(Vec3::Z, -Vec3::Z));
    let reverse = posed.transmittance(Ray::new(-Vec3::Z, Vec3::Z));
    assert!(forward.0.abs_diff_eq(through * 0.96, 2e-6));
    assert_eq!(forward, reverse);
}
