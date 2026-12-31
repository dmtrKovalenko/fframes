#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use fframes_three_d::*;

fn render(renderer: &Renderer, node: Node) -> Pixels {
    let mut scene = Scene::new();
    scene.add(node);
    scene.add(Node::light(Light::directional(Rgb::WHITE, 2.5, Vec3::Y)));
    let camera = Camera::orthographic(2.0).at(0.0, 3.0, 4.0);
    renderer.render_pixels(&scene, &camera)
}

fn compare(expected: &Pixels, actual: &Pixels) {
    assert!(expected.get(64, 64)[3] > 0);
    let error = actual
        .rgba
        .iter()
        .zip(&expected.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(error <= 2, "largest channel difference: {error}");
}

#[test]
fn gpu_nonuniform_scale_matches_baked_vertex_normals() {
    let renderer = Renderer::new(128, 128).gpu();
    if !renderer.uses_gpu() {
        eprintln!("no GPU, skipped");
        return;
    }
    let geometry = Geometry::sphere(0.8, 12, 6);
    let material = Material::standard(0x00ff_8050).roughness(0.7);
    for scale in [1.0, 0.125] {
        let t = Mat4::from_scale(vec3(1.0, scale, 1.0));
        let reference = render(
            &renderer,
            Node::mesh(geometry.clone().transform(t), material.clone()),
        );
        let instance = Node::instanced(geometry.clone(), material.clone(), Instances::new([t]));
        let node = Node::mesh(geometry.clone(), material.clone()).scaled3(1.0, scale, 1.0);
        compare(&reference, &render(&renderer, instance));
        compare(&reference, &render(&renderer, node));
    }
}

#[test]
fn gpu_short_and_zero_normals_are_handled_before_interpolation() {
    let renderer = Renderer::new(128, 128).gpu();
    if !renderer.uses_gpu() {
        eprintln!("no GPU, skipped");
        return;
    }
    let mut plane = Geometry::plane(1.5, 1.5);
    let material = Material::standard(0x00ff_8050);
    let mut reference = plane.clone();
    reference.normals[0] = Vec3::Y;
    plane.normals[0] = Vec3::ZERO;
    plane.normals[1] = Vec3::Z * 1e-10;
    let expected = render(&renderer, Node::mesh(reference, material.clone()));
    let actual = render(&renderer, Node::mesh(plane, material));
    compare(&expected, &actual);
}
