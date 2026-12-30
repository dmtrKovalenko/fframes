use std::f32::consts::PI;

use fframes_three_d::*;

fn render(scene: &Scene, bounces: u32, samples: u32, radius: f32) -> Vec3 {
    let camera = Camera::orthographic(1.).at(0., 0., 0.3);
    Renderer::new(1, 1)
        .cpu()
        .antialias(false)
        .ray_traced()
        .samples(samples)
        .bounces(bounces)
        .sun_radius(radius)
        .render_linear(scene, &camera)
        .pixels()[0]
        .truncate()
}

fn card(material: Material) -> Scene {
    let mut scene = Scene::new();
    scene.add(Node::mesh(Geometry::plane(2., 2.), material));
    scene
}

#[test]
fn a_mirror_sees_the_panel_once() {
    let mut scene = card(Material::metal(Rgb::WHITE, 0.));
    let tint = Rgb::linear(1., 0.6, 0.2);
    scene.add(
        Node::rect_light(0.4, 0.4, tint, 8.)
            .at(0., 0., 1.)
            .rotate_y(PI),
    );
    assert!(render(&scene, 1, 32, 0.).abs_diff_eq(tint.0 * 8., 1e-5));
}

#[test]
fn mesh_emission_tracks_area_orientation_and_inverse_square_falloff() {
    let mut scene = card(Material::standard(Rgb::WHITE));
    let group = scene.add(Node::group().at(0., 0., 2.));
    let panel = scene.add_to(group, Node::rect_light(0.1, 0.1, Rgb::WHITE, 8.));
    assert_eq!(render(&scene, 0, 32, 0.), Vec3::ZERO);
    scene[panel].rotation = euler(0., PI, 0.);
    let near = render(&scene, 0, 512, 0.).x;
    assert!(near > 0.005);
    scene[group].position.z = 4.;
    let far = render(&scene, 0, 512, 0.).x;
    assert!((near / far - 4.).abs() < 0.03);
    scene[group].scale = Vec3::splat(2.);
    let enlarged = render(&scene, 0, 512, 0.).x;
    assert!((near / enlarged - 1.).abs() < 0.001);
    scene[group].visible = false;
    assert_eq!(render(&scene, 0, 1, 0.), Vec3::ZERO);
}

#[test]
fn multiple_importance_sampling_preserves_direct_light() {
    // Give both strategies a broad enough highlight for a direct estimate
    // with a few thousand uniform light samples.
    let mut material = Material::standard(Rgb::WHITE)
        .roughness(0.55)
        .clearcoat(0.3);
    material.clearcoat_roughness = 0.36;
    let mut scene = card(material);
    scene.add(
        Node::rect_light(2., 1., Rgb::WHITE, 1.)
            .at(0., 0., 1.)
            .rotate_y(PI),
    );
    let direct = render(&scene, 0, 8192, 0.).x;
    let both = render(&scene, 1, 8192, 0.).x;
    assert!(
        direct > 0.25 && (both / direct - 1.).abs() < 0.025,
        "{direct} vs {both}"
    );
}

#[test]
fn panel_and_sun_give_partial_visibility_behind_an_edge() {
    let mut scene = card(Material::standard(Rgb::WHITE));
    let panel = scene.add(
        Node::rect_light(1., 1., Rgb::WHITE, 3.)
            .at(0., 0., 1.)
            .rotate_y(PI),
    );
    let full = render(&scene, 0, 2048, 0.).x;
    let blocker = scene.add(
        Node::mesh(
            Geometry::plane(1., 2.),
            Material::standard(Rgb::BLACK).double_sided(),
        )
        .at(0.5, 0., 0.6),
    );
    let partial = render(&scene, 0, 2048, 0.).x;
    assert!((partial / full - 0.5).abs() < 0.035, "{partial} / {full}");
    scene[blocker].position.x = 0.;
    assert_eq!(render(&scene, 0, 32, 0.), Vec3::ZERO);
    scene[panel].visible = false;
    scene.add(Node::light(Light::sun(Rgb::WHITE, 1., Vec3::Z)));
    scene[blocker].position.x = 0.5;
    let soft = render(&scene, 0, 1024, 2.).x;
    scene[blocker].visible = false;
    let bare = render(&scene, 0, 1024, 2.).x;
    assert!((soft / bare - 0.5).abs() < 0.03);
}

#[test]
fn textured_emitters_use_the_mesh_uvs() {
    let mut scene = card(Material::standard(Rgb::WHITE));
    let ink = Texture::from_fn(2, 2, |_, _| Rgb(Vec3::Y));
    let light = Material::unlit(Rgb::BLACK)
        .emissive(Rgb::WHITE, 5.)
        .emissive_map(ink)
        .side(Side::Back);
    scene.add(Node::mesh(Geometry::plane(1., 1.), light).at(0., 0., 1.));
    let result = render(&scene, 0, 64, 0.);
    assert!(result.x.abs() < 1e-6 && result.y > 0.5 && result.z.abs() < 1e-6);
}
