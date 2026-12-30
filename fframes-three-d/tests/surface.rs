use std::f32::consts::{FRAC_PI_2, TAU};

use fframes_three_d::*;

#[test]
fn height_gradients_keep_their_physical_scale() {
    let expected = vec3(-0.5, 0.25, 1.).normalize();
    for n in [32, 64, 256] {
        let map = Texture::from_height(n, n, vec2(2., 4.), |u, v| {
            ((TAU * u).sin() + (TAU * v).sin()) / TAU
        });
        let unit = map.sample(Vec2::ZERO).truncate() * 2. - 1.;
        assert!(unit.abs_diff_eq(expected, 0.008), "{unit:?}");
        assert_eq!(map.sample(Vec2::ZERO), map.sample(Vec2::ONE));
        assert!(map.sample_lod(Vec2::ZERO, 12.).is_finite());
    }
    let flat = Texture::from_height(0, 0, Vec2::ZERO, |_, _| 0.4);
    assert!((flat.sample(Vec2::ONE).truncate() * 2. - 1.).abs_diff_eq(Vec3::Z, 0.005));
}

#[test]
fn height_images_keep_the_source_transform() {
    let image = Texture::from_fn_data(4, 4, false, |u, _| {
        [if u > 0.5 { 255 } else { 0 }, 0, 0, 255]
    });
    let map = image
        .repeat(2., 1.)
        .offset(0.125, 0.)
        .to_normal_map(Vec2::ONE, 0.5);
    let unit = map.sample(vec2(0.125, 0.)).truncate() * 2. - 1.;
    assert!(
        unit.abs_diff_eq(vec3(-1., 0., 1.).normalize(), 0.005),
        "{unit:?}"
    );
    assert_eq!(map.sample(Vec2::ZERO), map.sample(vec2(0.5, 0.)));
}

fn highlight(mesh: Node, light: Vec3) -> Vec3 {
    let mut scene = Scene::new();
    scene.add(mesh);
    scene.add(Node::light(Light::sun(Rgb::WHITE, 1., light)));
    let camera = Camera::orthographic(1.).at(0., 0., 1.);
    Renderer::new(1, 1)
        .cpu()
        .antialias(false)
        .ray_traced()
        .samples(1)
        .bounces(0)
        .render_linear(&scene, &camera)
        .pixels()[0]
        .truncate()
}

#[test]
fn brushed_highlight_follows_both_uvs_and_rotation() {
    let panel = |angle, spin| {
        Node::mesh(Geometry::plane(2., 2.), Material::metal(Rgb::WHITE, 0.38))
            .optics(Optics::default().anisotropy(0.9, angle))
            .rotate_z(spin)
    };
    let light = vec3(0.6, 0., 1.);
    let across = highlight(panel(0., 0.), light).x;
    let along = highlight(panel(FRAC_PI_2, 0.), light).x;
    let spun = highlight(panel(0., FRAC_PI_2), light).x;
    assert!(across > 10. * along, "{across} vs {along}");
    assert!((spun - along).abs() < 1e-5);
}

#[test]
fn fibers_catch_grazing_light() {
    let fabric = |color| {
        Node::mesh(Geometry::plane(2., 2.), Material::standard(Rgb::BLACK))
            .optics(Optics::default().sheen(color, 0.9))
    };
    let red = Rgb(Vec3::X);
    let light = vec3(1., 0., 0.3);
    let delta = highlight(fabric(red), light) - highlight(fabric(Rgb::BLACK), light);
    assert!(delta.x > 0.01 && delta.y.abs() < 1e-6 && delta.z.abs() < 1e-6);
    assert_eq!(
        highlight(fabric(red), Vec3::Z),
        highlight(fabric(Rgb::BLACK), Vec3::Z)
    );
}
