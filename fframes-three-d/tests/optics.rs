use fframes_three_d::*;

fn slab(depth: f32, optics: Optics) -> Node {
    Node::mesh(
        Geometry::cuboid(3., 3., depth),
        Material::standard(Rgb::WHITE).roughness(0.),
    )
    .optics(optics)
}

fn normal_ray() -> Ray {
    Ray::new(vec3(0.22, -0.2, 3.), -Vec3::Z)
}

#[test]
fn solid_glass_loses_energy_at_both_boundaries_and_in_the_volume() {
    let color = vec3(0.9, 0.6, 0.25);
    let glass = Optics::glass(1.5).attenuation(color, 0.5);
    let mut scene = Scene::new();
    let id = scene.add(slab(0.5, glass));
    let transmission = RayScene::new(&scene).transmittance(normal_ray()).0;
    // Schlick's normal-incidence limit is exact here. Each face reflects 4%.
    assert!(
        transmission.abs_diff_eq(color * 0.96 * 0.96, 2e-6),
        "{transmission:?}"
    );
    scene[id].scale.z = 2.;
    let thicker = RayScene::new(&scene).transmittance(normal_ray()).0;
    assert!(thicker.abs_diff_eq(color * color * 0.96 * 0.96, 2e-6));
    let mut clone = scene.clone();
    clone[id]
        .optics_mut()
        .unwrap()
        .volume_mut()
        .unwrap()
        .absorption = Vec3::ZERO;
    assert!(
        RayScene::new(&clone)
            .transmittance(normal_ray())
            .0
            .abs_diff_eq(Vec3::splat(0.96 * 0.96), 2e-6)
    );
    assert_eq!(RayScene::new(&scene).transmittance(normal_ray()).0, thicker);
}

#[test]
fn a_nested_volume_replaces_the_medium_for_only_its_own_segment() {
    let mut scene = Scene::new();
    let red = vec3(0.5, 1., 1.);
    let green = vec3(1., 0.5, 1.);
    scene.add(slab(2., Optics::glass(1.5).attenuation(red, 1.)));
    scene.add(slab(1., Optics::glass(1.5).attenuation(green, 1.)));
    let posed = RayScene::new(&scene);
    let result = posed.transmittance(normal_ray()).0;
    // Equal indices give no additional reflection at the internal boundary.
    assert!(
        result.abs_diff_eq(red * green * 0.96 * 0.96, 2e-6),
        "{result:?}"
    );
    let mut to_lamp = normal_ray();
    to_lamp.max = 3.;
    let partial = posed.transmittance(to_lamp).0;
    assert!(
        partial.abs_diff_eq((red * green).map(f32::sqrt) * 0.96, 2e-6),
        "{partial:?}"
    );
}

#[test]
fn internal_reflection_and_brewster_angle() {
    let mut scene = Scene::new();
    scene.add(slab(0.5, Optics::glass(1.5)));
    let posed = RayScene::new(&scene);
    // The camera starts inside the slab. 60 degrees exceeds the critical angle.
    let inside = Ray::new(Vec3::ZERO, vec3(3_f32.sqrt(), 0., 1.));
    assert_eq!(posed.transmittance(inside), Rgb::BLACK);
    // At Brewster's angle the parallel polarization has zero reflectance.
    let mut ray = Ray::new(vec3(-0.15, 0., 0.35), vec3(1.5, 0., -1.));
    ray.max = 0.21;
    let rs = ((1.5_f32.powi(2) - 1.) / (1.5_f32.powi(2) + 1.)).powi(2);
    let direct = posed.transmittance(ray).0;
    assert!(
        direct.abs_diff_eq(Vec3::splat(1. - rs * 0.5), 1e-5),
        "{direct:?}"
    );
}

#[test]
fn a_ray_bends_at_entry_and_returns_parallel_after_exit() {
    let camera = Camera::perspective(30.)
        .at(-1., 0., 1.5)
        .look_at(vec3(0., 0., 0.5));
    let mut scene = Scene::new();
    scene.add(slab(1., Optics::glass(1.5)));
    // A 45 degree incident ray travels 1/sqrt(3.5) horizontally in the glass.
    // The narrow target is one meter past the back face.
    let expected = 1. + 1. / 3.5_f32.sqrt();
    scene.add(
        Node::mesh(Geometry::plane(0.005, 1.), Material::unlit(Rgb::WHITE)).at(expected, 0., -1.5),
    );
    let tracer = Renderer::new(1, 1)
        .cpu()
        .antialias(false)
        .ray_traced()
        .samples(512)
        .bounces(2);
    let color = tracer.render_linear(&scene, &camera).pixels()[0];
    assert!(
        color.x > 0.85 && color.x < 0.96 && color.w == 1.,
        "{color:?}"
    );
}

#[test]
fn direct_shadow_segments_respect_opacity_and_additive_layers() {
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::plane(1., 1.),
        Material::glow(Rgb::WHITE, 3.),
    ));
    scene.add(
        Node::mesh(Geometry::plane(1., 1.), Material::standard(0).opacity(0.25)).at(0., 0., 1.),
    );
    scene.add(Node::mesh(Geometry::plane(1., 1.), Material::unlit(0).opacity(0.5)).at(0., 0., 0.5));
    let posed = RayScene::new(&scene);
    assert!(posed.occluded(normal_ray()));
    assert_eq!(posed.transmittance(normal_ray()), Rgb(Vec3::splat(0.375)));
}

#[test]
fn primary_fresnel_events_are_stratified_across_resume_points() {
    // n = 5/3 has F0 = 1/16. At normal incidence exactly one of sixteen
    // rays should return to the white card on the camera side.
    let mut scene = Scene::new();
    scene.add(
        Node::mesh(
            Geometry::plane(4., 4.),
            Material::standard(Rgb::WHITE).roughness(0.),
        )
        .optics(Optics::glass(5. / 3.)),
    );
    scene.add(
        Node::mesh(Geometry::plane(4., 4.), Material::unlit(Rgb::WHITE))
            .rotate_y(std::f32::consts::PI)
            .at(0., 0., 2.),
    );
    let posed = RayScene::new(&scene);
    let camera = Camera::orthographic(1.).at(0., 0., 1.);
    let frame = |offset, count| {
        Renderer::new(32, 16)
            .cpu()
            .ray_traced()
            .seed(17)
            .bounces(1)
            .sample_offset(offset)
            .samples(count)
            .render_prepared(&posed, &camera)
    };
    let a = frame(32, 7);
    let b = frame(39, 9);
    let full = frame(32, 16);
    for ((x, y), pixel) in a.pixels().iter().zip(b.pixels()).zip(full.pixels()) {
        assert!(
            pixel.abs_diff_eq(vec4(0.0625, 0.0625, 0.0625, 1.), 1e-5),
            "{pixel:?}"
        );
        assert!(pixel.abs_diff_eq((*x * 7. + *y * 9.) / 16., 1e-6));
    }
}

#[test]
fn an_opaque_surface_blocks_light_at_any_place_on_the_ray() {
    let glass = || slab(0.2, Optics::glass(1.5)).at(0., 0., 1.);
    let wall =
        |z| Node::mesh(Geometry::plane(3., 3.), Material::standard(Rgb::WHITE)).at(0., 0., z);
    for (z, blocked) in [(2., true), (0., true), (-3., false)] {
        let mut scene = Scene::new();
        scene.add(glass());
        let id = scene.add(wall(z));
        let mut ray = normal_ray();
        ray.max = 5.;
        let light = |scene: &Scene| RayScene::new(scene).transmittance(ray);
        assert_eq!(light(&scene) == Rgb::BLACK, blocked, "wall at {z}");
        // The wall still blocks with optics that transmit nothing.
        scene[id].optics = Some(Optics::default().into());
        assert_eq!(light(&scene) == Rgb::BLACK, blocked, "optics at {z}");
        // Surfaces that let light through and meshes without a shadow do not.
        for edit in [
            |node: &mut Node| node.material_mut().unwrap().opacity = 0.5,
            |node: &mut Node| node.material_mut().unwrap().shading = Shading::ShadowCatcher,
            |node: &mut Node| node.mesh_mut().unwrap().cast_shadow = false,
        ] {
            let mut scene = scene.clone();
            edit(&mut scene[id]);
            assert_ne!(light(&scene), Rgb::BLACK);
        }
    }
}
