use std::f32::consts::PI;

use fframes_three_d::*;

fn panel() -> Node {
    Node::mesh(Geometry::plane(1., 1.), Material::standard(0x00d6_7033))
}

fn plane_camera() -> Camera {
    Camera::orthographic(2.).at(0., 0., 2.)
}

#[test]
fn motion_tracks_a_surface_across_camera_and_visibility_changes() {
    let mut previous = Scene::new();
    let earlier = previous.add(panel().at(10., 0., 0.));
    let target = previous.add(panel().at(-0.25, 0., 0.));
    let mut current = previous.clone();
    current[earlier].visible = false;
    current[target].position.x = 0.;
    let mut old_camera = plane_camera();
    old_camera.shift = vec2(0., 0.125);
    let pass = Renderer::new(32, 32).guide_pass();
    let old = RayScene::new(&previous);
    let now = RayScene::new(&current);
    let frame = pass.capture(&now, &plane_camera(), Some((&old, &old_camera)));
    let guide = frame.surfaces()[16 * 32 + 16];
    assert_eq!(guide.node(), Some(target));
    assert!(guide.normal().abs_diff_eq(Vec3::Z, 0.002));
    assert_eq!(guide.albedo().to_srgb8(), [214, 112, 51]);
    assert!((guide.depth - 2.).abs() < 1e-5);
    let motion = frame.motion(16, 16).unwrap();
    assert!(motion.offset.abs_diff_eq(vec2(-4., -2.), 1e-5));
    assert!(frame.motion(0, 0).is_none());
    assert!(frame.motion(32, 0).is_none());
    assert!(
        pass.capture(&now, &plane_camera(), None)
            .motion(16, 16)
            .is_none()
    );
}

#[test]
fn deforming_and_mirrored_meshes_use_barycentric_correspondence() {
    let mut previous = Scene::new();
    let id = previous.add(panel());
    let mut current = previous.clone();
    let mesh = current[id].mesh_mut().unwrap();
    let mut geometry = (*mesh.geometry).clone();
    for p in &mut geometry.positions {
        p.x *= 2.;
    }
    mesh.geometry = geometry.into();
    current[id].scale.x = -1.;
    let camera = plane_camera();
    let frame = Renderer::new(32, 32).guide_pass().capture(
        &RayScene::new(&current),
        &camera,
        Some((&RayScene::new(&previous), &camera)),
    );
    // x = 0.28125 now and -0.140625 before, with a 16 px/m scale.
    assert!(
        frame
            .motion(20, 16)
            .unwrap()
            .offset
            .abs_diff_eq(vec2(-6.75, 0.), 1e-4)
    );
}

#[test]
fn disocclusion_and_changed_topology_invalidate_history() {
    let mut previous = Scene::new();
    let id = previous.add(panel());
    let blocker = previous.add(panel().at(0., 0., 0.5));
    let mut current = previous.clone();
    current[blocker].visible = false;
    let pass = Renderer::new(17, 17).guide_pass();
    let camera = plane_camera();
    let now = RayScene::new(&current);
    let blocked = pass.capture(&now, &camera, Some((&RayScene::new(&previous), &camera)));
    assert_eq!(blocked.surfaces()[144].node(), Some(id));
    assert!(blocked.motion(8, 8).is_none());
    previous[blocker].visible = false;
    previous[id].mesh_mut().unwrap().geometry = Geometry::sphere(1., 12, 8).into();
    let changed = pass.capture(&now, &camera, Some((&RayScene::new(&previous), &camera)));
    assert!(changed.motion(8, 8).is_none());
}

#[test]
fn reflected_motion_and_focus_follow_the_virtual_subject() {
    let mut previous = Scene::new();
    let mirror = previous.add(Node::mesh(
        Geometry::plane(2., 2.),
        Material::metal(Rgb::WHITE, 0.),
    ));
    let card = previous.add(panel().rotate_y(PI).at(-0.1, 0., 2.));
    let mut current = previous.clone();
    current[card].position.x = 0.;
    let old = RayScene::new(&previous);
    let now = RayScene::new(&current);
    let camera = Camera::perspective(45.).at(0., 0., 1.).focus(3., 10.);
    let pass = Renderer::new(41, 41).guide_pass();
    let direct = pass.capture(&now, &camera, None);
    let reflection = pass
        .reflect(mirror)
        .capture(&now, &camera, Some((&old, &camera)));
    let center = 20 * 41 + 20;
    let surface = direct.surfaces()[center];
    assert_eq!(surface.node(), Some(mirror));
    assert!(direct.defocus(surface) < 0.);
    let virtual_card = reflection.surfaces()[center];
    assert_eq!(virtual_card.node(), Some(card));
    assert_eq!(virtual_card.reflector(), Some(mirror));
    assert!(reflection.defocus(virtual_card).abs() < 1e-5);
    let motion = reflection.motion(20, 20).unwrap();
    let expected = camera.project(vec3(-0.1, 0., -2.), 41., 41.).unwrap();
    assert!(
        motion
            .offset
            .abs_diff_eq(expected.truncate() - Vec2::splat(20.5), 1e-4)
    );
    assert!((motion.depth - 3.).abs() < 1e-5);
}

#[test]
fn blended_foreground_requires_half_coverage_to_take_over() {
    let mut scene = Scene::new();
    let rear = scene.add(panel());
    let front = scene.add(
        Node::mesh(
            Geometry::plane(1., 1.),
            Material::standard(Rgb::WHITE).opacity(0.3),
        )
        .at(0., 0., 0.2),
    );
    let pass = Renderer::new(1, 1).guide_pass();
    let hit = |scene: &Scene| {
        pass.capture(&RayScene::new(scene), &plane_camera(), None)
            .surfaces()[0]
            .node()
    };
    assert_eq!(hit(&scene), Some(rear));
    scene[front].material_mut().unwrap().opacity = 0.8;
    assert_eq!(hit(&scene), Some(front));
}
