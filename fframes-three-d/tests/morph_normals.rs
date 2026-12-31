use std::f32::consts::FRAC_PI_4;

use fframes_three_d::*;

/// The normal of a plane with two targets that tilt it in opposite directions.
fn normal(geometry: Geometry, node_scale: Vec3, weights: [f32; 2]) -> Vec3 {
    let mut node = Node::mesh(geometry, Material::unlit(Rgb::WHITE).double_sided());
    node.scale = node_scale;
    node.mesh_mut().unwrap().morph_weights = weights.to_vec();
    let mut scene = Scene::new();
    scene.add(node);
    let ray = Ray::new(vec3(0.03, 0.02, 5.0), Vec3::NEG_Z);
    RayScene::new(&scene).hit(ray).unwrap().normal
}

#[test]
fn a_scale_baked_into_a_morphed_mesh_matches_the_scale_of_its_node() {
    let mut geometry = Geometry::plane(1.6, 1.6);
    for angle in [-FRAC_PI_4, FRAC_PI_4] {
        let rotation = Quat::from_rotation_x(angle);
        let offsets = |values: &[Vec3]| values.iter().map(|&v| rotation * v - v).collect();
        geometry.morph_targets.push(MorphTarget {
            positions: offsets(&geometry.positions),
            normals: offsets(&geometry.normals),
            name: None,
        });
    }
    for scale in [Vec3::splat(0.25), vec3(-1.0, 0.5, 0.25)] {
        let baked = geometry.clone().scale(scale.x, scale.y, scale.z);
        for weights in [[0.5, 0.25], [0.5, 0.5]] {
            let actual = normal(baked.clone(), Vec3::ONE, weights);
            let expected = normal(geometry.clone(), scale, weights);
            assert!(
                actual.abs_diff_eq(expected, 1e-6),
                "{scale} {weights:?}: {actual} instead of {expected}"
            );
        }
    }
}
