use std::f32::consts::FRAC_PI_4;

use fframes_three_d::*;

fn tilting_plane() -> Geometry {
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
    geometry
}

fn scene(geometry: Geometry, scale: Vec3, weights: [f32; 2]) -> Scene {
    let mut node = Node::mesh(geometry, Material::standard(0x00ff_8050).roughness(0.8));
    node.scale = scale;
    node.mesh_mut().unwrap().morph_weights = weights.to_vec();
    let mut scene = Scene::new();
    scene.add(node);
    scene.add(Node::light(Light::directional(Rgb::WHITE, 2.5, Vec3::Z)));
    scene
}

#[test]
fn scaling_a_blended_mesh_matches_scaling_its_node() {
    let geometry = tilting_plane();
    let renderer = Renderer::new(64, 64).cpu();
    for scale in [
        Vec3::ONE,
        Vec3::splat(0.25),
        Vec3::splat(4.0),
        vec3(-1.0, 0.5, 0.25),
    ] {
        let baked = geometry.clone().scale(scale.x, scale.y, scale.z);
        let camera = Camera::orthographic(2.0 * scale.x.abs());
        let ray = Ray::new(camera.position, camera.forward());
        for weights in [[0.0, 0.0], [0.5, 0.25], [0.5, 0.5], [1.0, 0.0]] {
            let actual = scene(baked.clone(), Vec3::ONE, weights);
            let expected = scene(geometry.clone(), scale, weights);
            let hit = RayScene::new(&actual).hit(ray).unwrap();
            let reference = RayScene::new(&expected).hit(ray).unwrap();
            assert!(
                hit.normal.abs_diff_eq(reference.normal, 1e-6),
                "{scale} {weights:?}"
            );
            assert!(hit.normal.abs_diff_eq(hit.geometric_normal, 1e-6));

            let a = renderer.render_pixels(&actual, &camera);
            let b = renderer.render_pixels(&expected, &camera);
            assert!(a.get(32, 32)[3] > 0);
            let max = a
                .rgba
                .iter()
                .zip(b.rgba)
                .map(|(a, b)| a.abs_diff(b))
                .max()
                .unwrap();
            assert!(max <= 1, "{scale} {weights:?}: {max}");
        }
    }
}

#[test]
fn extreme_scales_preserve_relative_normal_offsets_and_winding() {
    let geometry = tilting_plane();
    let mirrored = Geometry::plane(1.6, 1.6).scale(-1.0, 1.0, 1.0);
    for scale in [1e-12, 1e-14, 1e-20, 1e20] {
        let scaled = geometry.clone().scale(-scale, scale, scale);
        assert_eq!(scaled.indices, mirrored.indices);
        assert_eq!(scaled.normals, mirrored.normals);
        for (a, b) in scaled.morph_targets.iter().zip(&geometry.morph_targets) {
            for (&delta, &reference) in a.normals.iter().zip(&b.normals) {
                assert!(delta.abs_diff_eq(reference, 1e-6));
            }
        }
    }
}

#[test]
fn extreme_axis_scales_preserve_the_base_normal_and_its_offsets() {
    let geometry = tilting_plane();
    for z in [1e-20, 1e30] {
        let scaled = geometry.clone().scale(1.0, 1.0, z);
        assert_eq!(scaled.normals, geometry.normals);
        for (a, b) in scaled.morph_targets.iter().zip(&geometry.morph_targets) {
            for (&delta, &reference) in a.normals.iter().zip(&b.normals) {
                assert!((delta / vec3(1.0, z, 1.0)).abs_diff_eq(reference, 1e-6));
            }
        }
    }

    let mut flipped = geometry;
    flipped.morph_targets[0].normals.fill(-2.0 * Vec3::Z);
    let scaled = flipped.scale(1.0, 1.0, 4e-39);
    assert_eq!(scaled.morph_targets[0].normals[0], -2.0 * Vec3::Z);
}

#[test]
fn singular_scale_does_not_introduce_nonfinite_offsets() {
    let collapsed = tilting_plane().scale(1.0, 1.0, 0.0);
    assert!(collapsed.normals.iter().all(|&n| n == Vec3::ZERO));
    for target in &collapsed.morph_targets {
        assert!(target.normals.iter().all(|&n| n == Vec3::ZERO));
    }
}
