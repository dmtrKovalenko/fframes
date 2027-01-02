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
        let size = vec2(60.0, 40.0);
        let point = camera.project_in_view(anchor, origin, size).unwrap();
        assert!(
            point.truncate().distance(expected) < 0.1,
            "{point} vs {expected}"
        );
        assert_eq!(point.z, 5.0);
        let clipped = camera.clip(0.05, 4.0);
        assert_eq!(clipped.project_in_view(anchor, origin, size), None);
    }
}
