//! Compare strict GPU execution against the CPU. Skip an absent graphics API,
//! but never mask validation errors or a fallback during the comparison.
#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use fframes_three_d::*;

fn available(tracer: &PathTracer) -> bool {
    match tracer.device() {
        Ok(info) => {
            eprintln!("{info:?}");
            true
        }
        Err(TraceError::Unavailable(reason)) => {
            eprintln!("device unavailable: {reason}");
            false
        }
        Err(error) => panic!("{error}"),
    }
}

fn compare(tracer: &PathTracer, scene: &Scene, camera: &Camera, tolerance: f32) {
    let posed = RayScene::new(scene);
    let cpu = tracer
        .clone()
        .backend(TraceBackend::Cpu)
        .render_prepared(&posed, camera);
    let frame = tracer.try_render_prepared(&posed, camera).unwrap();
    assert_eq!((cpu.width(), cpu.height()), (frame.width(), frame.height()));
    let mut sum = 0.;
    let mut worst = 0_f32;
    for (a, b) in cpu.pixels().iter().zip(frame.pixels()) {
        let error = (*a - *b).abs();
        assert!(error.is_finite(), "nonfinite pixel {a:?} / {b:?}");
        worst = worst.max(error.max_element());
        sum += error.element_sum();
    }
    let mean = sum / (cpu.pixels().len() as f32 * 4.);
    eprintln!("mean absolute linear error {mean}, max {worst}");
    assert!(mean <= tolerance);
}

#[test]
fn compute_traces_curved_reflections() {
    check_reflections(TraceBackend::Compute);
}

#[cfg(feature = "ray-query")]
#[test]
fn native_traces_curved_reflections() {
    check_reflections(TraceBackend::RayQuery);
}

fn check_reflections(backend: TraceBackend) {
    let tracer = Renderer::new(65, 39)
        .ray_traced()
        .samples(13)
        .bounces(3)
        .seed(117)
        .backend(backend);
    if !available(&tracer) {
        return;
    }
    let mut scene = Scene::new()
        .environment(Environment::studio())
        .background(Background::Environment { blur: 0.2 });
    scene.add(Node::mesh(
        Geometry::sphere(0.6, 24, 16),
        Material::metal(0x00bf_9045, 0.19),
    ));
    scene.add(
        Node::mesh(
            Geometry::plane(3., 1.),
            Material::unlit(Rgb::linear(0.2, 1.5, 0.6)).double_sided(),
        )
        .at(0., 0., 3.),
    );
    scene.add(
        Node::mesh(
            Geometry::floor(8., 8.),
            Material::standard(0x00bb_3737).clearcoat(0.8),
        )
        .at(0., -0.6, 0.),
    );
    scene.add(Node::light(Light::sun(Rgb::WHITE, 2., vec3(1., 3., 2.))));
    let camera = Camera::perspective(43.)
        .at(0., 0.4, 2.)
        .focus(1.6, 28.)
        .roll(0.1);
    compare(&tracer, &scene, &camera, 0.0015);
}

#[test]
fn textures_and_punctual_lights_match_the_cpu() {
    check_textures(TraceBackend::Compute);
}

#[cfg(feature = "ray-query")]
#[test]
fn native_textures_and_lights_match_the_cpu() {
    check_textures(TraceBackend::RayQuery);
}

fn check_textures(backend: TraceBackend) {
    use std::sync::Arc;

    let tracer = Renderer::new(55, 37)
        .ray_traced()
        .samples(4)
        .sample_offset(21)
        .backend(backend);
    if !available(&tracer) {
        return;
    }
    let mut scene = Scene::new().fog(Fog::Exp2 {
        color: Rgb::hex(0x0020_4837),
        density: 0.16,
    });
    let mut color = Texture::from_fn(47, 33, |u, v| Rgb::linear(u, v, 0.2)).repeat(-4., 3.);
    color.offset = vec2(-0.3, 0.9);
    let emission = color.clone().repeat(1., 0.25);
    let data = Arc::new(Texture::from_fn_data(19, 17, false, |u, v| {
        [128, (96. + 64. * v) as u8, (180. * u + 73.) as u8, 255]
    }));
    let material = Material::standard(Rgb::WHITE)
        .map(color)
        .emissive(Rgb::WHITE, 0.2)
        .emissive_map(emission)
        .metalness(0.5)
        .metal_rough_map(data.clone())
        .ao_map(data.clone())
        .normal_map(data)
        .normal_scale(0.25);
    scene.add(Node::mesh(Geometry::plane(4., 2.5), material).rotate_x(0.27));
    scene.add(
        Node::mesh(
            Geometry::sphere(0.32, 22, 12),
            Material::unlit(Rgb::WHITE).opacity(0.3),
        )
        .at(-0.4, 0., 0.5),
    );
    scene.add(
        Node::mesh(Geometry::plane(0.3, 1.4), Material::glow(0x0077_531b, 1.2)).at(0., 0., 1.),
    );
    scene.add(
        Node::light(Light::spot(0x00c3_7f51, 4., 0.68, 0.4).pointing(vec3(0., 0., -1.)))
            .at(0., 0., 2.),
    );
    scene.add(Node::light(Light::point(0x006e_83fe, 3., 3.)).at(-1., 0.5, 1.));
    scene.add(Node::light(Light::ambient(Rgb::WHITE, 0.5)));
    let camera =
        Camera::orthographic(2.3)
            .at(0., 0., 3.)
            .compose(Vec3::ZERO, vec2(0.3, 0.6), 55. / 37.);
    compare(&tracer, &scene, &camera, 0.0005);
}

#[test]
fn linear_panorama_and_parallel_camera_renders() {
    check_panorama(TraceBackend::Compute);
}

#[cfg(feature = "ray-query")]
#[test]
fn native_empty_world_and_parallel_cameras() {
    check_panorama(TraceBackend::RayQuery);
}

fn check_panorama(backend: TraceBackend) {
    let tracer = Renderer::new(71, 43)
        .ray_traced()
        .samples(3)
        .backend(backend);
    if !available(&tracer) {
        return;
    }
    let map = EnvironmentMap::from_linear(
        32,
        16,
        (0..512)
            .map(|i| vec3((i % 32) as f32 * 0.1, (i / 32) as f32 * 0.2, 1.))
            .collect(),
    );
    let scene = Scene::new()
        .environment(Environment::map(map.into(), 1.6).rotated(-0.67))
        .background(Background::Environment { blur: 0.26 });
    let cameras = [
        Camera::perspective(77.),
        Camera::perspective(53.).at(2., 0., 0.),
    ];
    let posed = RayScene::new(&scene);
    std::thread::scope(|scope| {
        for camera in &cameras {
            scope.spawn(|| {
                let gpu = tracer.try_render_prepared(&posed, camera).unwrap();
                let cpu = tracer
                    .clone()
                    .backend(TraceBackend::Cpu)
                    .render_prepared(&posed, camera);
                for (a, b) in gpu.pixels().iter().zip(cpu.pixels()) {
                    assert!(a.abs_diff_eq(*b, 0.002), "{a:?} vs {b:?}");
                }
            });
        }
    });
}

#[test]
fn a_partial_last_tile_has_the_correct_rows() {
    let tracer = Renderer::new(1027, 517).ray_traced().samples(1);
    if !available(&tracer) {
        return;
    }
    let camera = Camera::orthographic(2.);
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::plane(4.1, 2.1),
        Material::unlit(Rgb::WHITE).map(Texture::from_fn(4, 256, |_, v| Rgb::linear(v, 0., 0.))),
    ));
    let frame = tracer
        .try_render_prepared(&RayScene::new(&scene), &camera)
        .unwrap();
    let last = frame.pixels().last().unwrap();
    assert!(frame.pixels()[0].x < 0.05 && last.x > 0.95 && last.w == 1.);
    for (y, row) in frame.pixels().as_chunks::<1027>().0.iter().enumerate() {
        let expected = 0.5 + (y as f32 / 517. - 0.5) * 2. / 2.1;
        assert!((row[513].x - expected).abs() < 0.015, "row {y}");
    }
}

#[test]
fn backends_filter_candidates_and_share_a_pose() {
    let tracer = Renderer::new(9, 7)
        .antialias(false)
        .ray_traced()
        .samples(1)
        .bounces(0);
    if !available(&tracer) {
        return;
    }
    let camera = Camera::orthographic(1.).at(0., 0., 2.).clip(0.5, 4.);
    let mut scene = Scene::new();
    let plane = Geometry::plane(3., 3.);
    // A clipped face and a culled face must not hide the mirrored plane.
    scene.add(Node::mesh(plane.clone(), Material::unlit(0)).at(0., 0., 1.8));
    scene.add(Node::mesh(plane.clone(), Material::unlit(0).side(Side::Back)).at(0., 0., 1.));
    scene.add(Node::mesh(plane, Material::unlit(Rgb::WHITE)).scaled3(-1., 1., 1.));
    let posed = RayScene::new(&scene);
    for backend in [
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
        TraceBackend::Compute,
        TraceBackend::Cpu,
    ] {
        let pass = tracer.clone().backend(backend);
        if !available(&pass) {
            continue;
        }
        let image = pass.try_render_prepared(&posed, &camera).unwrap();
        for (i, pixel) in image.pixels().iter().enumerate() {
            assert!(
                pixel.abs_diff_eq(Vec4::ONE, 1e-5),
                "{backend:?} pixel {i} was {pixel:?}"
            );
        }
    }
}

#[cfg(not(feature = "ray-query"))]
#[test]
fn native_queries_require_explicit_opt_in() {
    let tracer = Renderer::new(1, 1)
        .ray_traced()
        .backend(TraceBackend::RayQuery);
    assert!(matches!(tracer.device(), Err(TraceError::Unavailable(_))));
    let scene = Scene::new().background(Background::Color(Rgb::WHITE));
    let camera = Camera::default();
    let posed = RayScene::new(&scene);
    assert!(tracer.try_render_prepared(&posed, &camera).is_err());
    assert_eq!(
        tracer.render_prepared(&posed, &camera).pixels(),
        &[Vec4::ONE]
    );
}

#[test]
fn nested_glass_and_tinted_shadows_match_the_cpu() {
    let mut scene = Scene::new()
        .environment(Environment::studio())
        .background(Background::Color(Rgb::linear(0.25, 0.22, 0.19)));
    scene.add(
        Node::mesh(
            Geometry::sphere(0.61, 28, 24),
            Material::standard(Rgb::WHITE).roughness(0.03),
        )
        .optics(
            Optics::glass(1.51)
                .dispersion(0.03)
                .attenuation([0.7, 0.5, 0.87], 1.),
        ),
    );
    scene.add(
        Node::mesh(
            Geometry::sphere(0.46, 21, 14),
            Material::standard(Rgb::WHITE).roughness(0.),
        )
        .optics(Optics::glass(1.33).attenuation([0.6, 1., 0.8], 0.7)),
    );
    scene.add(
        Node::mesh(
            Geometry::plane(6., 6.),
            Material::standard(Rgb::linear(0.3, 0.7, 0.9)),
        )
        .at(0., 0., -1.),
    );
    scene.add(Node::light(Light::sun(Rgb::WHITE, 1.3, vec3(1., 0., 2.))));
    let camera = Camera::perspective(40.).at(0., 0., 2.);
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(37, 29)
            .ray_traced()
            .backend(backend)
            .samples(18)
            .bounces(6);
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 0.003);
        }
    }
}

#[test]
fn spectral_sheet_backlight_matches_the_cpu() {
    let stock = SheetLayer::diffuse(Spectrum::uniform(0.07), Spectrum::uniform(1.2));
    let dye = SheetLayer::dye(Spectrum::from_fn(|nm| 90. / (nm - 350.)));
    let back = Texture::from_fn(8, 8, |u, v| Rgb::linear(u, v, 0.6)).repeat(3., 2.);
    let mut scene = Scene::new().environment(Environment::studio());
    scene.add(
        Node::mesh(Geometry::plane(2., 1.), Material::standard(Rgb::WHITE))
            .optics(Optics::sheet(dye.then(stock)).back_map(back))
            .rotate_y(0.5),
    );
    scene.add(Node::light(Light::sun(
        Rgb::WHITE,
        3.,
        vec3(0.15, 0.05, -1.),
    )));
    scene.add(Node::mesh(Geometry::plane(3., 3.), Material::unlit(0x0090_5214)).at(0., 0., -1.));
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(47, 25)
            .ray_traced()
            .backend(backend)
            .samples(12);
        if available(&tracer) {
            compare(
                &tracer,
                &scene,
                &Camera::perspective(38.).at(-0.2, 0.2, 2.5),
                0.00001,
            );
            compare(
                &tracer,
                &scene,
                &Camera::perspective(70.).at(0., 0., -0.9),
                0.00001,
            );
        }
    }
}

#[test]
fn a_wide_floor_does_not_shadow_itself_on_the_gpu() {
    let mut scene = Scene::new();
    let floor = Material::standard(Rgb::WHITE).double_sided();
    scene.add(
        Node::mesh(Geometry::floor(1000., 1000.), floor)
            .rotate_y(0.3)
            .rotate_x(0.05),
    );
    scene.add(Node::light(Light::sun(Rgb::WHITE, 3., vec3(0.4, 2., 0.7))));
    let camera = Camera::perspective(40.)
        .at(0.3, 0.3, 0.3)
        .look_at(vec3(0.1, 0., 0.));
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(96, 96)
            .antialias(false)
            .ray_traced()
            .backend(backend)
            .samples(1)
            .bounces(0);
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 0.0002);
        }
    }
}

#[test]
fn tangent_highlights_and_fiber_sheen_match_the_cpu() {
    let detail = Texture::from_height(64, 32, vec2(0.06, 0.03), |u, v| {
        4e-5 * (std::f32::consts::TAU * (v * 5. + u)).cos()
    })
    .repeat(2., 1.)
    .offset(0.3, 0.5);
    let mut scene = Scene::new().environment(Environment::studio());
    scene.add(
        Node::mesh(
            Geometry::plane(2., 2.),
            Material::standard(0x003b_1721)
                .roughness(0.38)
                .normal_map(detail),
        )
        .optics(
            Optics::default()
                .anisotropy(0.76, 0.4)
                .sheen(0x00d5_9891, 0.65),
        )
        .rotate_z(0.2)
        .rotate_y(0.25),
    );
    scene.add(Node::light(Light::sun(Rgb::WHITE, 2., vec3(0.7, -0.1, 1.))));
    let camera = Camera::perspective(30.).at(0., 0., 2.5);
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(39, 31)
            .ray_traced()
            .backend(backend)
            .samples(8)
            .bounces(2);
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 0.0005);
        }
    }
}

#[test]
fn posed_mesh_lights_and_soft_sun_match_the_cpu() {
    let mut scene = Scene::new();
    scene.add(
        Node::mesh(Geometry::plane(3., 2.), Material::standard(Rgb::WHITE))
            .optics(Optics::default().anisotropy(0.4, 0.6)),
    );
    scene.add(
        Node::mesh(
            Geometry::sphere(0.24, 20, 14),
            Material::metal(Rgb::WHITE, 0.25),
        )
        .at(-0.6, 0.2, 0.4),
    );
    let id = scene.add(
        Node::rect_light(1.1, 0.6, 0x00ff_9f74, 9.)
            .at(0., 1., 1.)
            .rotate_y(std::f32::consts::PI),
    );
    scene[id].material_mut().unwrap().emissive_map =
        Some(Texture::from_fn(8, 8, |u, v| Rgb::linear(u, v, 1.)).into());
    scene.add(
        Node::rect_light(0.5, 1.2, 0x00b5_cbff, 6.)
            .at(-1.3, 0., 1.2)
            .rotate_y(2.5),
    );
    scene.add(Node::light(Light::sun(Rgb::WHITE, 1., vec3(0.5, 0.3, 1.))));
    let camera = Camera::perspective(40.).at(0., 0., 2.4);
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(47, 29)
            .ray_traced()
            .backend(backend)
            .samples(17)
            .sun_radius(4.)
            .bounces(3);
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 0.0005);
        }
    }
}

#[test]
fn shaped_pupil_and_clipped_corners_match_the_cpu() {
    let mut scene = Scene::new().background(Background::Color(Rgb::WHITE));
    scene.add(
        Node::mesh(Geometry::sphere(0.3, 24, 16), Material::unlit(0x0000_67aa)).at(0.5, 0., 1.),
    );
    let camera = Camera::perspective(45.).at(0., 0., 2.).focus(2., 80.);
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(43, 29)
            .ray_traced()
            .backend(backend)
            .samples(29)
            .aperture(Aperture::polygon(7).rotate(0.4).aspect(0.7).vignetting(0.8));
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 0.0002);
        }
    }
}

#[test]
fn filtered_hdr_irradiance_matches_the_cpu() {
    let data = (0..96 * 64)
        .map(|i| {
            vec3(
                (i % 96) as f32 / 8.,
                (i / 96) as f32 / 20.,
                if i % 2 == 0 { 3. } else { 0. },
            )
        })
        .collect();
    let map = LightMap::from_linear(96, 64, data).unwrap();
    let mut scene = Scene::new();
    scene.add(
        Node::mesh(Geometry::plane(2., 2.), Material::standard(0x00fc_8866))
            .optics(Optics::default().light_map(map))
            .rotate_y(0.42),
    );
    let camera = Camera::perspective(45.).at(0., 0., 2.5);
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(43, 29)
            .ray_traced()
            .backend(backend)
            .samples(5)
            .bounces(0);
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 0.0001);
        }
    }
}

#[test]
fn long_pass_keeps_its_sample_offset_across_submission_groups() {
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::plane(3., 3.),
        Material::unlit(Rgb::WHITE),
    ));
    let camera = Camera::perspective(48.).at(0., 0., 2.);
    for backend in [TraceBackend::Compute, TraceBackend::RayQuery] {
        let tracer = Renderer::new(15, 9)
            .ray_traced()
            .backend(backend)
            .sample_offset(313)
            .samples(257);
        if available(&tracer) {
            compare(&tracer, &scene, &camera, 1e-6);
        }
    }
}

#[test]
fn a_new_pose_can_reuse_pixels_without_reusing_uv_or_light_state() {
    use std::sync::Arc;

    let paper = Texture::from_fn(19, 13, |u, v| Rgb::linear(u, 0.1, v));
    let water = Texture::from_fn(19, 13, |u, v| Rgb::linear(0.05, u, v));
    let camera = Camera::orthographic(2.).at(0., 0., 2.);
    for backend in [
        TraceBackend::Compute,
        #[cfg(feature = "ray-query")]
        TraceBackend::RayQuery,
    ] {
        let tracer = Renderer::new(29, 13)
            .ray_traced()
            .backend(backend)
            .samples(3);
        if !available(&tracer) {
            continue;
        }
        let mut scene = Scene::new();
        let card = scene.add(Node::mesh(
            Geometry::plane(4., 2.),
            Material::standard(Rgb::WHITE).map(paper.clone()),
        ));
        let lamp = scene.add(
            Node::rect_light(1., 1., Rgb::WHITE, 12.)
                .rotate_y(std::f32::consts::PI)
                .at(0., 0., 2.5),
        );
        scene.add(
            Node::rect_light(1., 1., 0x00a2_bef8, 18.)
                .rotate_y(std::f32::consts::PI)
                .at(2.25, 0.25, 2.8),
        );
        let first = scene.clone();
        let prepared = RayScene::new(&first);
        let before = tracer.try_render_prepared(&prepared, &camera).unwrap();
        for (i, texture) in [&paper, &paper, &water, &paper].into_iter().enumerate() {
            let t = i as f32;
            scene[card].material_mut().unwrap().map =
                Some(Arc::new(texture.clone().offset(0.25 * t, 0.)));
            scene[lamp].scale.x = 0.5 + t;
            compare(&tracer, &scene, &camera, 2e-5);
        }
        // Replacing the device cache must leave previously prepared poses intact.
        let after = tracer.try_render_prepared(&prepared, &camera).unwrap();
        assert_eq!(before.pixels(), after.pixels());
    }
}
