use fframes_three_d::*;

#[test]
fn two_insets_track_the_same_nested_mesh() {
    let mut scene = Scene::new();
    let parent = scene.add(Node::group().at(0.1, 0.2, 0.0).rotate_z(0.4).scaled(1.2));
    let local = vec3(0.25, -0.125, 0.0);
    let mesh = scene.add_to(
        parent,
        Node::mesh(
            Geometry::plane(0.4, 0.25).translate(local.x, local.y, local.z),
            Material::unlit(Rgb::WHITE),
        )
        .at(0.35, -0.1, 0.0),
    );
    let anchor = scene.local_to_world(mesh, local);
    // Both 120x80 images are displayed at half size in different parts of the SVG.
    let renderer = Renderer::new(120, 80).cpu();
    for (mut camera, origin) in [
        (Camera::perspective(32.0).roll(0.4), vec2(12.0, 20.0)),
        (Camera::orthographic(3.0).roll(-0.33), vec2(102.0, 50.0)),
    ] {
        camera.shift = vec2(0.1, -0.15);
        let image = renderer.render_pixels(&scene, &camera);
        let mut center = Vec2::ZERO;
        let mut weight = 0.0;
        for y in 0..image.height {
            for x in 0..image.width {
                let alpha = f32::from(image.get(x, y)[3]);
                center += vec2(x as f32 + 0.5, y as f32 + 0.5) * alpha;
                weight += alpha;
            }
        }
        assert!(weight > 0.0);
        let expected = origin + center / weight * 0.5;
        let point = camera
            .project_in_view(anchor, origin, vec2(60.0, 40.0))
            .unwrap();
        assert!(
            point.truncate().distance(expected) < 0.1,
            "{point} vs {expected}"
        );
        assert_eq!(point.z, 5.0);
    }
}

#[test]
fn only_the_inset_projection_clips_to_the_view() {
    let size = vec2(160.0, 90.0);
    let origin = vec2(40.0, 15.0);
    for camera in [Camera::perspective(45.0), Camera::orthographic(2.0)] {
        let camera = camera.clip(1.0, 8.0);
        for point in [
            -Vec3::X * 10.0,
            Vec3::X * 10.0,
            -Vec3::Y * 10.0,
            Vec3::Y * 10.0,
            Vec3::Z * 4.5,
            -Vec3::Z * 5.0,
        ] {
            assert!(camera.project(point, size.x, size.y).is_some());
            assert_eq!(camera.project_in_view(point, origin, size), None);
        }
        assert_eq!(camera.project_in_view(Vec3::Z * 6.0, origin, size), None);
    }
}

#[test]
fn perspective_inset_respects_submicrometer_near_planes() {
    let camera = Camera::perspective(60.0)
        .at(0.0, 0.0, 0.0)
        .look_at(Vec3::NEG_Z)
        .clip(1e-8, 1e-4);
    let size = vec2(64.0, 64.0);
    let origin = vec2(12.0, 16.0);
    for depth in [5e-7, 1e-6] {
        let anchor = Vec3::NEG_Z * depth;
        assert_eq!(camera.project(anchor, size.x, size.y), None);
        assert_eq!(
            camera.project_in_view(anchor, origin, size),
            Some(vec3(44.0, 48.0, depth))
        );
    }
    assert_eq!(
        camera.project_in_view(Vec3::NEG_Z * 5e-9, origin, size),
        None
    );
}

#[test]
fn orthographic_clip_planes_include_their_boundaries() {
    // A negative near plane deliberately includes anchors behind the camera.
    let mut camera = Camera::orthographic(2.0).clip(-2.0, 6.0);
    let project = |point| camera.project_in_view(point, vec2(40.0, 15.0), vec2(160.0, 80.0));
    assert_eq!(project(vec3(-2.0, 1.0, 7.0)), Some(vec3(40.0, 15.0, -2.0)));
    assert_eq!(project(vec3(2.0, -1.0, -1.0)), Some(vec3(200.0, 95.0, 6.0)));
    assert_eq!(project(Vec3::Z * 7.125), None);
    assert_eq!(project(Vec3::Z * -1.125), None);

    camera.shift = vec2(0.5, 0.25);
    let shifted = |point| camera.project_in_view(point, vec2(40.0, 15.0), vec2(160.0, 80.0));
    assert_eq!(shifted(vec3(-3.0, 0.75, 7.0)), Some(vec3(40.0, 15.0, -2.0)));
    assert_eq!(
        shifted(vec3(1.0, -1.25, -1.0)),
        Some(vec3(200.0, 95.0, 6.0))
    );
    assert_eq!(shifted(vec3(1.125, 0.0, 0.0)), None);
}

#[test]
fn invalid_anchors_and_viewports_are_skipped() {
    let camera = Camera::default();
    let project = |point, origin, size| camera.project_in_view(point, origin, size);
    for size in [Vec2::ZERO, vec2(5.0, -1.0), Vec2::INFINITY, Vec2::NAN] {
        assert_eq!(project(Vec3::ZERO, Vec2::ZERO, size), None);
    }
    assert_eq!(project(Vec3::ZERO, Vec2::INFINITY, Vec2::ONE), None);
    assert_eq!(project(Vec3::NAN, Vec2::ZERO, Vec2::ONE), None);
}

#[test]
fn shifted_perspective_recovers_a_ray_near_the_corner() {
    let mut camera = Camera::perspective(59.0)
        .at(3.0, 4.0, 5.0)
        .look_at(Vec3::ZERO)
        .roll(0.37)
        .clip(1.0, 8.0);
    camera.shift = vec2(0.1, -0.15);
    let (origin, size) = (vec2(45.5, 39.0), vec2(320.0, 180.0));
    let uv = vec2(0.94, 0.04);
    let ray = camera.rays(size.x / size.y).ray(uv, Vec2::ZERO);
    let at_depth = |depth| ray.at(depth / ray.direction.dot(camera.forward()));
    let anchor = at_depth(7.5);
    // Clip along the view direction, even where distance along the ray exceeds far.
    assert!(anchor.distance(camera.position) > camera.far);
    let projected = camera.project_in_view(anchor, origin, size).unwrap();
    assert!(projected.abs_diff_eq((origin + size * uv).extend(7.5), 1e-4));
    for depth in [0.9, 8.1] {
        assert_eq!(camera.project_in_view(at_depth(depth), origin, size), None);
    }
}

#[test]
fn distant_anchors_do_not_round_back_onto_the_far_plane() {
    let camera = Camera::perspective(45.0)
        .at(0.0, 0.0, 0.0)
        .look_at(Vec3::NEG_Z)
        .clip(0.001, 100_000.0);
    let inset = |depth| camera.project_in_view(Vec3::NEG_Z * depth, Vec2::ZERO, Vec2::splat(80.0));
    assert_eq!(inset(100_000.0), Some(vec3(40.0, 40.0, 100_000.0)));
    assert_eq!(inset(200_000.0), None);
}
