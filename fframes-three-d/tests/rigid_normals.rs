#![cfg(all(feature = "gpu", not(target_arch = "wasm32")))]

use fframes_three_d::*;

fn render(renderer: &Renderer, node: Node) -> Pixels {
    let mut scene = Scene::new();
    scene.add(node);
    scene.add(Node::light(Light::directional(Rgb::WHITE, 2.5, Vec3::Y)));
    let camera = Camera::orthographic(2.0).at(0.0, 3.0, 4.0);
    renderer.render_pixels(&scene, &camera)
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
    let flat = Mat4::from_scale(vec3(1.0, 0.125, 1.0));
    let baked = Node::mesh(geometry.clone().transform(flat), material.clone());
    let expected = render(&renderer, baked);
    assert!(expected.get(64, 64)[3] > 0);

    let instance = Node::instanced(geometry.clone(), material.clone(), Instances::new([flat]));
    let scaled = Node::mesh(geometry, material).scaled3(1.0, 0.125, 1.0);
    for node in [instance, scaled] {
        let actual = render(&renderer, node);
        let error = actual
            .rgba
            .iter()
            .zip(&expected.rgba)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(error <= 2, "largest channel difference: {error}");
    }
}
