use std::f32::consts::PI;

use fframes_three_d::*;

fn white_card() -> (Scene, NodeId) {
    let mut scene = Scene::new();
    let id = scene.add(Node::mesh(
        Geometry::plane(2., 2.),
        Material::standard(Rgb::WHITE),
    ));
    (scene, id)
}

fn source() -> Camera {
    Camera::orthographic(2.).at(0., 0., 2.)
}

#[test]
fn parallel_light_preserves_flux_and_material_color() {
    let (mut scene, id) = white_card();
    let map = CausticPass::new(32, 32)
        .samples(1)
        .bake(&RayScene::new(&scene), &source(), id, Rgb::WHITE * PI)
        .unwrap();
    for uv in [Vec2::ZERO, Vec2::splat(0.32), Vec2::ONE] {
        assert!(map.sample(uv).0.abs_diff_eq(Vec3::splat(PI), 1e-4));
    }
    scene[id].optics = Some(Optics::default().light_map(map).into());
    scene[id].material_mut().unwrap().color = Rgb::linear(0.1, 0.5, 1.);
    let image = Renderer::new(32, 32)
        .cpu()
        .ray_traced()
        .samples(1)
        .bounces(0)
        .render_linear(&scene, &source());
    assert!(
        image
            .pixels()
            .iter()
            .all(|p| p.abs_diff_eq(vec4(0.1, 0.5, 1., 1.), 1e-4))
    );
}

#[test]
fn flat_glass_obeys_fresnel_and_beer_absorption() {
    let (mut scene, id) = white_card();
    scene.add(
        Node::mesh(
            Geometry::cuboid(3., 3., 0.5),
            Material::standard(Rgb::WHITE).roughness(0.),
        )
        .optics(Optics::glass(1.5).attenuation([1., 0.5, 0.25], 0.5))
        .at(0., 0., 1.),
    );
    let map = CausticPass::new(16, 16)
        .samples(1)
        .bake(&RayScene::new(&scene), &source(), id, Rgb::WHITE)
        .unwrap();
    let expected = vec3(1., 0.5, 0.25) * 0.96 * 0.96;
    assert!(map.sample(vec2(0.3, 0.6)).0.abs_diff_eq(expected, 1e-4));
}

#[test]
fn a_curved_interface_focuses_light_and_occlusion_stops_it() {
    let (mut scene, id) = white_card();
    scene.add(
        Node::mesh(
            Geometry::sphere(0.25, 48, 32),
            Material::standard(Rgb::WHITE).roughness(0.),
        )
        .optics(Optics::glass(1.5))
        .at(0., 0., 0.375),
    );
    let pass = CausticPass::new(64, 64).samples(6).sun_radius(0.25);
    let bake = |s: &Scene| {
        pass.bake(&RayScene::new(s), &source(), id, Rgb::WHITE)
            .unwrap()
    };
    let lens = bake(&scene);
    let center = lens.sample(Vec2::splat(0.5)).0.x;
    assert!(center > 4., "peak {center}");
    let repeat = bake(&scene);
    assert_eq!(
        lens.sample(Vec2::splat(0.5)),
        repeat.sample(Vec2::splat(0.5))
    );
    scene.add(Node::mesh(Geometry::plane(1., 1.), Material::standard(Rgb::BLACK)).at(0., 0., 1.));
    assert_eq!(bake(&scene).sample(Vec2::splat(0.5)), Rgb::BLACK);
}

#[test]
fn receiver_with_world_coordinates_and_invalid_projections() {
    let mut scene = Scene::new();
    let floor = scene.add(Node::mesh(
        Geometry::floor(4., 4.),
        Material::standard(Rgb::WHITE),
    ));
    let camera = Camera::orthographic(4.).at(0., 5., 0.);
    let pass = CausticPass::new(32, 32).samples(1);
    let posed = RayScene::new(&scene);
    let light = pass.bake(&posed, &camera, floor, Rgb::WHITE).unwrap();
    for p in [Vec2::splat(-1.7), Vec2::ZERO, Vec2::splat(1.5)] {
        assert!(light.sample(p).0.abs_diff_eq(Vec3::ONE, 1e-4));
    }
    assert!(
        pass.bake(&posed, &Camera::default(), floor, Rgb::WHITE)
            .is_none()
    );
    assert!(pass.bake(&posed, &camera, NodeId(99), Rgb::WHITE).is_none());
    assert!(LightMap::from_linear(1, 2, vec![]).is_none());
}
