use std::sync::Arc;

use fframes_three_d::*;

fn skinned(mut geometry: Geometry, joints: Vec<NodeId>, weights: [f32; 4]) -> Node {
    let count = geometry.positions.len();
    geometry.skin = Some(SkinWeights {
        joints: vec![[0, 1, 0, 0]; count],
        weights: vec![weights; count],
    });
    let mut node = Node::mesh(
        geometry,
        Material::standard(0x00ff_8050)
            .roughness(0.8)
            .double_sided(),
    );
    node.mesh_mut().unwrap().skin = Some(Skin {
        inverse_bind_matrices: Arc::new(vec![Mat4::IDENTITY; joints.len()]),
        joints,
    });
    node
}

#[test]
fn flattening_a_skinned_sphere_lights_it_like_the_same_rigid_sphere() {
    let mut scene = Scene::new();
    let parent = scene.add(Node::group().scaled3(1.0, 0.25, 1.0));
    let joint = scene.add_to(parent, Node::group().rotate_x(-std::f32::consts::FRAC_PI_4));
    scene.add(Node::light(Light::directional(Rgb::WHITE, 2.5, Vec3::Y)));
    let mut rigid = scene.clone();
    let geometry = Geometry::sphere(0.8, 32, 16);
    let node = skinned(geometry.clone(), vec![joint], [1.0, 0.0, 0.0, 0.0]);
    let material = node.as_mesh().unwrap().material.clone();
    scene.add(node);
    rigid.add_to(joint, Node::mesh(geometry, material));

    let camera = Camera::orthographic(2.0).at(0.0, 3.0, 4.0);
    let renderer = Renderer::new(64, 64).cpu();
    let actual = renderer.render_pixels(&scene, &camera);
    let expected = renderer.render_pixels(&rigid, &camera);
    assert!(expected.get(32, 32)[0] > 200);
    let error = actual
        .rgba
        .iter()
        .zip(expected.rgba)
        .map(|(a, b)| a.abs_diff(b))
        .max()
        .unwrap();
    assert!(error <= 1, "largest channel difference: {error}");
}

#[test]
fn a_morphed_normal_uses_the_blended_joint_transform() {
    let mut scene = Scene::new();
    let a = scene.add(Node::group().scaled3(-1.0, 0.25, 1.0));
    let b = scene.add(Node::group().scaled3(-1.0, 1.0, 1.0));
    let mut geometry = Geometry::plane(1.0, 1.0);
    geometry.morph_targets.push(MorphTarget {
        normals: vec![Vec3::Y - Vec3::Z; geometry.positions.len()],
        ..Default::default()
    });
    let mut node = skinned(geometry, vec![a, b], [0.5, 0.5, 0.0, 0.0]);
    node.mesh_mut().unwrap().morph_weights.push(0.5);
    scene.add(node);

    // The reflected x axis leaves the normal in the yz plane. The two joints
    // average to a y scale of 0.625 before it is inverted for the normal.
    let expected = vec3(0.0, 1.0 / 0.625, 1.0).normalize();
    let ray = Ray::new(vec3(0.1, 0.0, 1.0), -Vec3::Z);
    let hit = RayScene::new(&scene).hit(ray).unwrap();
    assert!(hit.normal.abs_diff_eq(expected, 1e-6));
}

#[test]
fn nearly_opposite_joint_rotations_preserve_the_twist_axis() {
    let mut scene = Scene::new();
    let axis = vec3(3.0, 4.0, 2.0).normalize();
    let gap = 5e-5;
    let twist = Quat::from_axis_angle(axis, std::f32::consts::PI - gap);
    let a = scene.add(Node::group());
    let b = scene.add_to(a, Node::group().with_rotation(twist));

    // The blend shrinks the plane by sin(gap / 2), leaving its normal unchanged.
    let side = 2.0 / gap;
    let plane = Geometry::plane(side, side)
        .transform(Mat4::from_quat(Quat::from_rotation_arc(Vec3::Z, axis)));
    scene.add(skinned(plane, vec![a, b], [0.5, 0.5, 0.0, 0.0]));
    let hit = RayScene::new(&scene).hit(Ray::new(axis, -axis)).unwrap();
    assert!(hit.geometric_normal.dot(axis) > 0.999);
    assert!(hit.normal.dot(hit.geometric_normal) > 0.999);
}
