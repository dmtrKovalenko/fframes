use std::sync::Arc;

use fframes_three_d::*;

fn panel(joints: Vec<NodeId>, first: f32) -> Node {
    let mut geometry = Geometry::plane(1.5, 1.5);
    geometry.skin = Some(SkinWeights {
        joints: vec![[0, 1, 0, 0]; 4],
        weights: vec![[first, 1.0 - first, 0.0, 0.0]; 4],
    });
    let mut node = Node::mesh(geometry, Material::unlit(Rgb::WHITE));
    node.mesh_mut().unwrap().skin = Some(Skin {
        inverse_bind_matrices: Arc::new(vec![Mat4::IDENTITY; joints.len()]),
        joints,
    });
    node
}

fn front(scene: &Scene) -> bool {
    let ray = Ray::new(vec3(0.1, 0.0, 2.0), -Vec3::Z);
    let hit = RayScene::new(scene).hit(ray);
    if let Some(hit) = hit {
        assert!(hit.front_face);
        assert_eq!(hit.geometric_normal, Vec3::Z);
    }
    hit.is_some()
}

fn camera() -> Camera {
    Camera::orthographic(2.0)
}

#[test]
fn reflected_single_joint_is_visible_to_the_camera_and_rays() {
    let mut scene = Scene::new();
    let joint = scene.add(Node::group());
    let mesh = scene.add(panel(vec![joint], 1.0));
    let renderer = Renderer::new(32, 32).cpu();
    for scale in [-1.0, 1.0] {
        scene[joint].scale.x = scale;
        scene[mesh].scale.x = -scale;
        assert!(front(&scene));
        assert_eq!(
            renderer.render_pixels(&scene, &camera()).get(16, 16)[3],
            255
        );
    }
}

fn blended(first: f32) -> Scene {
    let mut scene = Scene::new();
    let ancestor = scene.add(Node::group().scaled3(-1.0, 1.0, 1.0));
    let a = scene.add_to(ancestor, Node::group());
    let b = scene.add_to(ancestor, Node::group().scaled3(-1.0, 1.0, 1.0));
    scene.add(panel(vec![a, b], first));
    scene
}

#[test]
fn the_common_ancestor_sets_winding_even_when_joint_signs_disagree() {
    // The negative root always selects clockwise. The blended vertex transform
    // can change sign independently of it.
    assert!(front(&blended(0.75)));
    assert!(!front(&blended(0.25)));
    assert!(!front(&blended(0.0)));
}

fn model() -> Model {
    // Three CCW positions followed by interleaved joint 0 and full weight.
    let gltf = br#"{
        "asset": {"version": "2.0"},
        "buffers": [{"byteLength": 60, "uri": "data:application/octet-stream;base64,AABAvwAAQL8AAAAAAABAPwAAQL8AAAAAAAAAAAAAQD8AAAAAAAAAAP8AAAAAAAAA/wAAAAAAAAD/AAAA"}],
        "bufferViews": [
            {"buffer": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 24, "byteStride": 8}
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
             "min": [-0.75,-0.75,0], "max": [0.75,0.75,0]},
            {"bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4"},
            {"bufferView": 1, "byteOffset": 4, "componentType": 5121, "normalized": true,
             "count": 3, "type": "VEC4"}
        ],
        "meshes": [{"primitives": [{"attributes": {"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}],
        "nodes": [
            {"name":"root","scale":[-1,1,1],"children":[1]},
            {"name":"joint","scale":[-1,1,1]},
            {"name":"panel","mesh":0,"skin":0}
        ],
        "skins":[{"joints":[1],"skeleton":0}]
    }"#;
    Model::from_gltf(gltf).unwrap()
}

#[test]
fn the_skeleton_of_a_gltf_skin_sets_the_winding() {
    let mut scene = Scene::new();
    let parent = scene.add(Node::group());
    model().add_to(&mut scene, Some(parent));
    // The skeleton mirrors and its joint mirrors back. A mirrored parent changes both.
    for scale in [1.0, -1.0] {
        scene[parent].scale.x = scale;
        assert!(!front(&scene));
    }
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
#[test]
fn gpu_uses_the_same_skeleton_winding() {
    let renderer = Renderer::new(32, 32).gpu();
    if !renderer.uses_gpu() {
        eprintln!("no GPU, skipped");
        return;
    }
    for (first, alpha) in [(0.75, 255), (0.25, 0)] {
        let scene = blended(first);
        let pixels = renderer.render_pixels(&scene, &camera());
        assert_eq!(pixels.get(16, 16)[3], alpha);
    }
}
