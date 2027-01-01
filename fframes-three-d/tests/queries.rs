use fframes_three_d::*;

#[test]
fn picks_the_nearest_face_in_the_clip_interval() {
    let mut scene = Scene::new();
    let mut ray = Ray::new(vec3(0.5, 0.5, 3.), -Vec3::Z);
    assert!(RayScene::new(&scene).hit(ray).is_none());
    let parent = scene.add(Node::group().at(0., 0., 1.));
    let near = scene.add_to(
        parent,
        Node::mesh(Geometry::plane(2., 2.), Material::standard(0))
            .scaled3(-1., 1., 1.)
            .shadows(false, true),
    );
    let far = scene.add(Node::mesh(
        Geometry::plane(2., 2.),
        Material::standard(0).double_sided(),
    ));
    let posed = RayScene::new(&scene);
    let hit = posed.hit(ray).unwrap();
    assert_eq!(hit.node, near);
    assert_eq!(hit.position, vec3(0.5, 0.5, 1.));
    assert_eq!(hit.uv, vec2(0.25, 0.25));
    assert_eq!(hit.geometric_normal, Vec3::Z);
    assert_eq!(hit.normal, Vec3::Z);
    assert!(hit.front_face);
    ray.max = 2.;
    assert!(posed.hit(ray).is_some());
    assert!(!posed.occluded(ray));
    ray.min = 2.1;
    assert!(posed.hit(ray).is_none());
    ray.max = 4.;
    assert!(posed.occluded(ray));
    assert_eq!(posed.hit(ray).unwrap().node, far);
    ray = Ray::new(-Vec3::Z, Vec3::Z);
    let back = posed.hit(ray).unwrap();
    assert!(!back.front_face);
    assert_eq!(back.geometric_normal, Vec3::Z);
    ray.min = 1.5;
    assert!(posed.hit(ray).is_none());
    scene[parent].visible = false;
    assert_eq!(
        RayScene::new(&scene)
            .hit(Ray::new(Vec3::Z * 3., -Vec3::Z))
            .unwrap()
            .node,
        far
    );
}

#[test]
fn parallel_rays_degenerate_triangles_and_shared_edges() {
    let mut scene = Scene::new();
    scene.add(Node::mesh(Geometry::plane(0., 1.), Material::standard(0)).at(0., 0., 0.5));
    scene.add(Node::mesh(Geometry::plane(2., 2.), Material::standard(0)));
    let posed = RayScene::new(&scene);
    for i in -32..=32 {
        let t = i as f32 / 32.;
        let hit = posed.hit(Ray::new(vec3(t, t, 1.), -Vec3::Z)).unwrap();
        assert_eq!(hit.distance, 1.);
        assert_eq!(hit.barycentric.element_sum(), 1.);
    }
    for direction in [Vec3::ZERO, Vec3::Y, Vec3::NAN, Vec3::INFINITY] {
        assert!(posed.hit(Ray::new(Vec3::Z, direction)).is_none());
    }
    assert!(!posed.occluded(Ray::new(vec3(1.1, 0., 3.), -Vec3::Z)));
}

#[test]
fn poses_instances_and_morphs() {
    let mut scene = Scene::new();
    let gold = Rgb::hex(0x00ff_cc55);
    let instances = Instances::new([Mat4::IDENTITY, Mat4::from_translation(Vec3::X)])
        .colors([Rgb::WHITE, gold]);
    let copies = scene.add(Node::instanced(
        Geometry::plane(0.8, 0.8),
        Material::standard(0),
        instances,
    ));
    let mut g = Geometry::plane(1., 1.);
    g.morph_targets.push(MorphTarget {
        name: None,
        positions: vec![Vec3::Z; 4],
        normals: Vec::new(),
    });
    let shape = scene.add(Node::mesh(g, Material::standard(0)).at(-1., 0., 0.));
    scene[shape].mesh_mut().unwrap().morph_weights.push(0.25);
    let posed = RayScene::new(&scene);
    let hit = posed.hit(Ray::new(vec3(1., 0., 1.), -Vec3::Z)).unwrap();
    assert_eq!(hit.node, copies);
    assert_eq!(hit.color, gold.0.extend(1.));
    let hit = posed.hit(Ray::new(vec3(-1., 0., 1.), -Vec3::Z)).unwrap();
    assert_eq!(hit.node, shape);
    assert_eq!(hit.distance, 0.75);
}

/// Independent exhaustive Möller–Trumbore query, in double precision.
fn reference(geometry: &Geometry, ray: Ray) -> Option<f32> {
    let d = ray.direction.as_dvec3();
    geometry
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter_map(|triangle| {
            let [a, b, c] = triangle.map(|i| geometry.positions[i as usize].as_dvec3());
            let h = d.cross(c - a);
            let det = (b - a).dot(h);
            let s = ray.origin.as_dvec3() - a;
            let q = s.cross(b - a);
            let (u, v) = (s.dot(h) / det, d.dot(q) / det);
            let t = (c - a).dot(q) / det;
            (u >= 0. && v >= 0. && u + v <= 1. && t > 0.).then_some(t as f32)
        })
        .min_by(f32::total_cmp)
}

#[test]
fn hierarchy_matches_an_exhaustive_search() {
    let shape = Geometry::sphere(1., 24, 16);
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        shape.clone(),
        Material::standard(0).double_sided(),
    ));
    let posed = RayScene::new(&scene);
    for i in 0..512 {
        let t = i as f32;
        let origin = vec3((t * 1.12).cos(), (t * 1.78).sin(), (t * 0.4).cos()) * 2.3;
        let ray = Ray::new(origin, vec3(t.sin(), t.cos(), (t * 3.3).cos()) - origin);
        let expected = reference(&shape, ray);
        let actual = posed.hit(ray).map(|hit| hit.distance);
        assert_eq!(actual.is_some(), expected.is_some(), "ray {i}");
        assert_eq!(posed.occluded(ray), expected.is_some());
        if let (Some(a), Some(b)) = (actual, expected) {
            assert!((a - b).abs() < 2e-5, "ray {i}: {a} vs {b}");
        }
    }
}

#[test]
fn rays_of_a_parallel_loop_build_a_large_hierarchy_once() {
    use rayon::prelude::*;
    let mut scene = Scene::new();
    scene.add(Node::mesh(
        Geometry::sphere(1., 400, 200),
        Material::standard(Rgb::WHITE),
    ));
    let posed = RayScene::new(&scene);
    let hits = (0..10_000)
        .into_par_iter()
        .filter(|i| {
            let x = *i as f32 / 10_000. - 0.5;
            posed.hit(Ray::new(vec3(x, 0., 3.), -Vec3::Z)).is_some()
        })
        .count();
    assert_eq!(hits, 10_000);
}
