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

fn normal(scene: &Scene) -> Vec3 {
    let ray = Ray::new(vec3(0.1, 0.0, 1.0), -Vec3::Z);
    RayScene::new(scene).hit(ray).unwrap().normal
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
    assert!(normal(&scene).abs_diff_eq(expected, 1e-6));
}

#[test]
fn a_flattened_plane_keeps_its_normal_as_the_joint_loses_depth() {
    let mut scene = Scene::new();
    let joint = scene.add(Node::group());
    scene.add(skinned(
        Geometry::plane(1.0, 1.0),
        vec![joint],
        [1.0, 0.0, 0.0, 0.0],
    ));
    for depth in [1.0, 1e-12, 0.0] {
        scene[joint].scale.z = depth;
        assert_eq!(normal(&scene), Vec3::Z);
    }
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

#[test]
fn a_nearly_flat_bind_transform_keeps_the_determinant_sign() {
    // The first two columns span a full-size plane. The determinant is -2 * s,
    // which rounds to zero in f32 when evaluated as (-2 * s + 1) - 1.
    for (s, sign) in [(1e-8, -1.0), (0.0, 1.0), (-1e-8, 1.0)] {
        let mut scene = Scene::new();
        let joint = scene.add(Node::group());
        let mut mesh = skinned(Geometry::plane(1.0, 1.0), vec![joint], [1.0, 0.0, 0.0, 0.0]);
        let linear = Mat3::from_cols(Vec3::ONE, vec3(0.0, 1.0, 1.0), vec3(1.0, s, -s));
        let skin = mesh.mesh_mut().unwrap().skin.as_mut().unwrap();
        skin.inverse_bind_matrices = Arc::new(vec![Mat4::from_mat3(linear)]);
        scene.add(mesh);
        let eye = vec3(0.0, 1.0, -1.0).normalize();
        let hit = RayScene::new(&scene).hit(Ray::new(eye, -eye)).unwrap();
        assert!(hit.normal.dot(hit.geometric_normal) * sign > 0.999);
    }
}

#[test]
fn a_blend_with_identical_columns_keeps_the_surviving_surface_normal() {
    let mut scene = Scene::new();
    let a = scene.add(Node::group());
    let b = scene.add(Node::group());
    let mut mesh = skinned(Geometry::plane(1.0, 1.0), vec![a, b], [0.5, 0.5, 0.0, 0.0]);
    let x = vec3(0.9, 0.1, 0.7);
    let y = vec3(0.1, 0.6, 0.3);
    // Each bind transform is invertible. Their average has columns (x, y, x).
    let binds = [-0.25, 0.25].map(|d| Mat4::from_mat3(Mat3::from_cols(x, y, x + d * Vec3::X)));
    let skin = mesh.mesh_mut().unwrap().skin.as_mut().unwrap();
    skin.inverse_bind_matrices = Arc::new(binds.into());
    scene.add(mesh);
    let eye = x.cross(y).normalize();
    let hit = RayScene::new(&scene).hit(Ray::new(eye, -eye)).unwrap();
    assert!(hit.normal.dot(hit.geometric_normal) > 0.999);
}
