use std::f32::consts::PI;

use fframes_three_d::*;

fn pixel() -> PathTracer {
    Renderer::new(1, 1)
        .cpu()
        .antialias(false)
        .ray_traced()
        .samples(1)
}

fn view() -> Camera {
    Camera::perspective(42.).at(0., 0., 2.)
}

#[test]
fn curved_metal_sees_an_object_behind_the_camera() {
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::sphere(0.75, 24, 16),
        Material::metal(Rgb::WHITE, 0.),
    ));
    let panel = scene.add(
        Node::mesh(
            Geometry::plane(1., 1.),
            Material::unlit(Rgb(vec3(4., 0.5, 0.))),
        )
        .rotate_y(PI)
        .at(0., 0., 3.),
    );
    let tracer = pixel().bounces(1);
    let sample = tracer.render_linear(&scene, &view()).pixels()[0];
    assert!(
        sample.abs_diff_eq(vec4(4., 0.5, 0., 1.), 1e-5),
        "{sample:?}"
    );
    assert_eq!(
        pixel().bounces(0).render_linear(&scene, &view()).pixels()[0],
        Vec4::W
    );
    scene[panel].position.x = 2.;
    assert_eq!(tracer.render_linear(&scene, &view()).pixels()[0], Vec4::W);
}

#[test]
fn point_light_visibility_ends_at_the_light() {
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::plane(3., 3.),
        Material::standard(Rgb::WHITE),
    ));
    scene.add(Node::light(Light::point(Rgb::WHITE, 8., 0.)).at(1., 0., 1.));
    let block = scene.add(
        Node::mesh(
            Geometry::plane(0.25, 0.25),
            Material::standard(0).double_sided(),
        )
        .at(0.5, 0., 0.5),
    );
    let tracer = pixel().bounces(0);
    assert_eq!(tracer.render_linear(&scene, &view()).pixels()[0], Vec4::W);
    scene[block].position = vec3(1.1, 0., 1.1);
    let lit = tracer.render_linear(&scene, &view()).pixels()[0];
    assert!(lit.x > 0.5 && lit.x == lit.y);
    scene[block].position = vec3(0.5, 0., 0.5);
    scene[block].mesh_mut().unwrap().cast_shadow = false;
    assert_eq!(tracer.render_linear(&scene, &view()).pixels()[0], lit);
}

#[test]
fn diffuse_surfaces_pick_up_indirect_color() {
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::plane(1., 1.),
        Material::standard(Rgb::WHITE),
    ));
    scene.add(
        Node::mesh(Geometry::plane(100., 100.), Material::unlit(Rgb(Vec3::Y)))
            .rotate_y(PI)
            .at(0., 0., 3.),
    );
    let rgb = pixel()
        .samples(256)
        .bounces(1)
        .render_linear(&scene, &view())
        .pixels()[0];
    assert_eq!(rgb.x + rgb.z, 0.);
    assert!(rgb.y > 0.90 && rgb.y < 1.04, "{rgb:?}");
}

#[test]
fn coverage_and_additive_light_survive_an_empty_background() {
    let mut scene = Scene::new();
    let ink = Texture::from_rgba8(1, 1, &[255, 0, 0, 128], true);
    scene.add(Node::mesh(
        Geometry::plane(1., 1.),
        Material::unlit(Rgb::WHITE).map(ink).opacity(0.5),
    ));
    scene.add(
        Node::mesh(Geometry::plane(1., 1.), Material::glow(Rgb(Vec3::Y), 2.)).at(0., 0., 0.25),
    );
    scene.add(
        Node::mesh(
            Geometry::plane(1., 1.),
            Material::unlit(Rgb(Vec3::Z)).opacity(0.5),
        )
        .at(0., 0., -0.25),
    );
    let pixel = pixel().render_linear(&scene, &view()).pixels()[0];
    let red = 64. / 255.;
    let blue = 0.5 * (1. - red);
    assert!(
        pixel.abs_diff_eq(vec4(red, 2., blue, red + blue), 1e-5),
        "{pixel:?}"
    );
}

#[test]
fn splitting_a_pass_preserves_sample_positions_and_lens_blur() {
    let mut scene = Scene::new().environment(Environment::studio());
    scene.add(Node::mesh(
        Geometry::sphere(0.45, 16, 8),
        Material::metal(Rgb::WHITE, 0.4),
    ));
    let camera = view().focus(3.5, 120.);
    let tracer = Renderer::new(19, 11).cpu().ray_traced().samples(4).seed(42);
    let a = tracer.render_linear(&scene, &camera);
    let posed = RayScene::new(&scene);
    let b = tracer
        .clone()
        .sample_offset(4)
        .render_prepared(&posed, &camera);
    let both = tracer.clone().samples(8).render_prepared(&posed, &camera);
    assert_ne!(a.pixels(), b.pixels());
    assert_ne!(a.pixels(), tracer.render_linear(&scene, &view()).pixels());
    assert_eq!(a.pixels(), tracer.render_prepared(&posed, &camera).pixels());
    for ((x, y), combined) in a.pixels().iter().zip(b.pixels()).zip(both.pixels()) {
        assert!(combined.abs_diff_eq((*x + *y) * 0.5, 3e-5));
    }
}

#[test]
fn shutter_averages_light_before_display_mapping() {
    let mut offsets = Vec::new();
    let frame = pixel().render_motion_blur_linear(2, |offset| {
        offsets.push(offset);
        let color = if offset < 0. { Vec3::X * 8. } else { Vec3::Y };
        (
            Scene::new().background(Background::Color(Rgb(color))),
            view(),
        )
    });
    assert_eq!(offsets, [-0.25, 0.25]);
    assert_eq!(frame.pixels(), &[vec4(4., 0.5, 0., 1.)]);
}

#[test]
fn a_wide_floor_does_not_shadow_itself() {
    // The rounding error of a hit depends on the triangle, not on the hit alone.
    for size in [2., 100., 1000.] {
        let mut scene = Scene::new();
        let floor = scene.add(
            Node::mesh(
                Geometry::floor(size, size),
                Material::standard(Rgb::WHITE).double_sided(),
            )
            .rotate_y(0.3)
            .rotate_x(0.05),
        );
        scene.add(Node::light(Light::sun(Rgb::WHITE, 3., vec3(0.4, 2., 0.7))));
        let camera = Camera::perspective(40.)
            .at(0.3, 0.3, 0.3)
            .look_at(vec3(0.1, 0., 0.));
        let tracer = Renderer::new(96, 96)
            .cpu()
            .antialias(false)
            .ray_traced()
            .samples(1)
            .bounces(0);
        let shadowed = tracer.render_linear(&scene, &camera);
        scene[floor].mesh_mut().unwrap().cast_shadow = false;
        let lit = tracer.render_linear(&scene, &camera);
        assert!(lit.pixels().iter().any(|p| p.x > 0.1));
        assert_eq!(shadowed.pixels(), lit.pixels(), "floor of {size} m");
    }
}
