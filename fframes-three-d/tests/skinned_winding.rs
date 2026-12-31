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

#[test]
fn a_small_skeleton_keeps_its_winding_when_the_bind_scale_cancels_it() {
    let mut scene = Scene::new();
    let joint = scene.add(Node::group().scaled3(-1e-16, 1e-16, 1e-16));
    let mut node = panel(vec![joint], 1.0);
    let skin = node.mesh_mut().unwrap().skin.as_mut().unwrap();
    skin.inverse_bind_matrices = Arc::new(vec![Mat4::from_scale(Vec3::splat(1e16))]);
    scene.add(node);
    assert!(front(&scene));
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

#[test]
fn missing_weights_use_the_rigid_transform_and_copies() {
    let mut scene = Scene::new();
    let joint = scene.add(Node::group());
    let mut node = panel(vec![joint], 1.0).scaled3(-1.0, 1.0, 1.0);
    let mesh = node.mesh_mut().unwrap();
    mesh.geometry = Arc::new(Geometry::plane(1.5, 1.5));
    mesh.instances = Some(Arc::new(Instances::new([Mat4::IDENTITY])));
    scene.add(node);
    assert!(front(&scene));
}

#[test]
fn unavailable_joint_roots_keep_the_default_winding() {
    let mut scene = Scene::new();
    let a = scene.add(Node::group());
    let b = scene.add(Node::group());
    for joints in [vec![], vec![a, b], vec![NodeId(u32::MAX)]] {
        let mut invalid = scene.clone();
        invalid.add(panel(joints, 1.0));
        assert!(front(&invalid));
        let mut copy = Scene::new();
        copy.add(Node::group().scaled3(-1.0, 1.0, 1.0));
        copy.append(None, &invalid);
        assert!(front(&copy));
    }
}

fn model() -> Model {
    // Three CCW positions followed by interleaved joint 0 and full weight.
    // Both primitives have an explicit skeleton above their single joint.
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
        "meshes": [
            {"primitives": [
                {"attributes": {"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}},
                {"attributes": {"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}
            ]},
            {"primitives": [{"attributes":{"POSITION":0,"JOINTS_0":1,"WEIGHTS_0":2}}]}
        ],
        "nodes": [
            {"name":"root","scale":[-1,1,1],"children":[1]},
            {"name":"joint","scale":[-1,1,1]},
            {"name":"panel","mesh":0,"skin":0,"children":[3]},
            {"name":"rigid","mesh":1}
        ],
        "skins":[{"joints":[1],"skeleton":0}]
    }"#;
    Model::from_gltf(gltf).unwrap()
}

#[test]
fn explicit_skeleton_belongs_only_to_its_primitives_and_follows_scene_copies() {
    let mut scene = Scene::new();
    let parent = scene.add(Node::group());
    let instance = model().add_to(&mut scene, Some(parent));
    let group = instance.find(&scene, "panel").unwrap();
    let rigid = instance.find(&scene, "rigid").unwrap();
    assert!(scene[rigid].as_mesh().unwrap().skin.is_none());
    scene[rigid].visible = false;

    // The explicit skeleton is negative, but the joint's world matrix is positive.
    // Reflecting the whole model changes both signs together.
    for scale in [1.0, -1.0] {
        scene[parent].scale.x = scale;
        assert!(!front(&scene));
    }

    let node = scene[scene[group].children()[0]].clone();
    scene[group].visible = false;
    let copy = scene.add(node);
    assert!(!front(&scene));
    // Editing or replacing the inverse binds leaves the same joint hierarchy.
    let skin = scene[copy].mesh_mut().unwrap().skin.as_mut().unwrap();
    Arc::make_mut(&mut skin.inverse_bind_matrices).push(Mat4::from_translation(Vec3::Y * 0.1));
    assert!(!front(&scene));
    scene[copy].mesh_mut().unwrap().skin = Some(Skin {
        joints: vec![instance.find(&scene, "joint").unwrap()],
        inverse_bind_matrices: Arc::new(Vec::new()),
    });
    assert!(!front(&scene));

    // A replacement joint list instead uses its own common ancestor.
    let other = scene.add(Node::group().scaled3(-1.0, 1.0, 1.0));
    scene[copy]
        .mesh_mut()
        .unwrap()
        .skin
        .as_mut()
        .unwrap()
        .joints[0] = other;
    assert!(front(&scene));
}

#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
#[test]
fn gpu_uses_the_same_skeleton_winding() {
    let renderer = Renderer::new(32, 32).gpu();
    if !renderer.uses_gpu() {
        return;
    }
    for (first, alpha) in [(0.75, 255), (0.25, 0)] {
        let scene = blended(first);
        let pixels = renderer.render_pixels(&scene, &camera());
        assert_eq!(pixels.get(16, 16)[3], alpha);
    }
}
