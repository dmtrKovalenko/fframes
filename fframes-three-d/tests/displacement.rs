use fframes_three_d::*;

#[test]
fn analytic_grid_rebuilds_normals_and_bounds_with_stable_indices() {
    let sheet = Geometry::parametric(16, 8, |u, v| vec3(u, v, 0.));
    assert_eq!(sheet.triangle_count(), 256);
    assert!(sheet.normals.iter().all(|n| n.abs_diff_eq(Vec3::Z, 1e-6)));
    let bent = sheet
        .clone()
        .deform(|p, _, uv| p + Vec3::Z * (uv.x * 0.5 - uv.y));
    assert_eq!(bent.indices, sheet.indices);
    assert_eq!(bent.uvs, sheet.uvs);
    assert!(bent.bounds().min.abs_diff_eq(vec3(0., 0., -1.), 1e-6));
    assert!(bent.bounds().max.abs_diff_eq(vec3(1., 1., 0.5), 1e-6));
    let expected = vec3(-0.5, 1., 1.).normalize();
    assert!(bent.normals.iter().all(|n| n.abs_diff_eq(expected, 1e-5)));
}

#[test]
fn physical_displacement_changes_intersections() {
    let heights = Texture::from_fn_data(2, 2, false, |_, _| [255, 0, 0, 255]);
    let water = Geometry::height_field(2., 2., 12, 16, |x, z| 0.125 * x + 0.25 * z);
    let normal = vec3(-0.125, 1., -0.25).normalize();
    let moved = water.displacement_map(&heights, 0.3, -0.1);
    let mut scene = Scene::new();
    scene.add(Node::mesh(moved, Material::standard(Rgb::WHITE)));
    let pose = RayScene::new(&scene);
    let hit = pose.hit(Ray::new(normal, -normal)).unwrap();
    assert!(hit.position.abs_diff_eq(normal * 0.2, 1e-5));
    assert!(hit.normal.abs_diff_eq(normal, 1e-5));
}

#[test]
fn unresolved_normal_detail_broadens_the_highlight() {
    let highlight = |map| {
        let mut scene = Scene::new();
        scene.add(Node::mesh(
            Geometry::plane(2., 2.),
            Material::metal(Rgb::WHITE, 0.1).normal_map(map),
        ));
        scene.add(Node::light(Light::sun(Rgb::WHITE, 1., Vec3::Z)));
        Renderer::new(1, 1)
            .cpu()
            .antialias(false)
            .ray_traced()
            .samples(1)
            .bounces(0)
            .render_linear(&scene, &Camera::orthographic(2.))
            .pixels()[0]
            .x
    };
    let flat = highlight(Texture::from_fn_data(16, 16, false, |_, _| {
        [128, 128, 255, 255]
    }));
    let ridged = highlight(Texture::from_fn_data(16, 16, false, |u, _| {
        let side = if ((u * 16.) as u32).is_multiple_of(2) {
            51
        } else {
            204
        };
        [side, 128, 230, 255]
    }));
    assert!(ridged > 0. && flat > ridged * 10., "{flat} vs {ridged}");
}
