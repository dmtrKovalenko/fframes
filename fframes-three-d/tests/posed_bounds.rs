use std::sync::Arc;

use fframes_three_d::*;

fn plane() -> Geometry {
    let mut geometry = Geometry::plane(1.0, 1.0);
    geometry.morph_targets.push(MorphTarget {
        positions: vec![2.0 * Vec3::X; 4],
        ..Default::default()
    });
    geometry
}

#[test]
fn rigid_copies_return_when_morph_weights_reach_zero() {
    let mut scene = Scene::new();
    let copies = Instances::new([-4.0, 4.0].map(|x| Mat4::from_translation(x * Vec3::X)));
    let id = scene.add(Node::instanced(
        plane(),
        Material::unlit(Rgb::WHITE),
        copies,
    ));
    let rest = scene.bounds(id);
    assert_eq!(rest.size(), vec3(9.0, 1.0, 0.0));
    assert_eq!(scene.posed_bounds(id), rest);

    scene[id].mesh_mut().unwrap().morph_weights = vec![0.25];
    let posed = scene.posed_bounds(id);
    assert_eq!(posed.center(), 0.5 * Vec3::X);
    assert_eq!(posed.size(), vec3(1.0, 1.0, 0.0));
    assert_eq!(scene.bounds(id), rest);

    scene[id].mesh_mut().unwrap().morph_weights[0] = 0.0;
    assert_eq!(scene.posed_bounds(id), rest);
}

#[test]
fn framing_a_skinned_mesh_follows_its_joint_outside_the_subtree() {
    let mut scene = Scene::new();
    let parent = scene.add(Node::group().at(-1.0, 1.0, 0.0));
    let joint = scene.add_to(
        parent,
        Node::group().at(2.0, 1.0, 0.0).scaled3(2.0, 1.0, 1.0),
    );
    let subject = scene.add_to(parent, Node::group().at(-5.0, 0.0, 0.0));
    let mut geometry = plane();
    geometry.skin = Some(SkinWeights {
        joints: vec![[0; 4]; 4],
        weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
    });
    let id = scene.add_to(subject, Node::mesh(geometry, Material::unlit(Rgb::WHITE)));
    let mesh = scene[id].mesh_mut().unwrap();
    mesh.morph_weights = vec![0.5];
    mesh.skin = Some(Skin {
        joints: vec![joint],
        inverse_bind_matrices: Arc::new(vec![Mat4::from_translation(-0.5 * Vec3::X)]),
    });

    let bounds = scene.posed_bounds(subject);
    assert_eq!(bounds.center(), vec3(2.0, 2.0, 0.0));
    assert_eq!(bounds.size(), vec3(2.0, 1.0, 0.0));
    let center = bounds.center();
    let camera = Camera::orthographic(2.0 * bounds.size().x)
        .position(center + 5.0 * Vec3::Z)
        .look_at(center);
    let pixels = Renderer::new(64, 64).cpu().render_pixels(&scene, &camera);
    assert_eq!(pixels.get(16, 24)[3], 255);
    assert_eq!(pixels.get(47, 39)[3], 255);
    assert_eq!(pixels.get(15, 24)[3], 0);
    assert_eq!(pixels.get(47, 40)[3], 0);

    // With no morph active, the bounds still follow the joint on every call.
    scene[id].mesh_mut().unwrap().morph_weights.clear();
    assert_eq!(scene.posed_bounds(subject).center(), vec3(0.0, 2.0, 0.0));
    scene[joint].position.x += 1.0;
    assert_eq!(scene.posed_bounds(subject).center(), vec3(1.0, 2.0, 0.0));
}

#[test]
fn only_visible_meshes_in_the_subtree_contribute() {
    let mut scene = Scene::new();
    let root = scene.add(Node::group());
    let group = scene.add_to(root, Node::group().at(1.0, 0.0, 0.0));
    let add = |x| Node::mesh(plane(), Material::unlit(Rgb::WHITE)).at(x, 0.0, 0.0);
    scene.add_to(root, add(-10.0));
    scene.add_to(group, add(0.0));
    let id = scene.add_to(group, add(1.0));
    scene[id].mesh_mut().unwrap().morph_weights = vec![1.0];
    scene.add_to(group, add(10.0).hidden());
    let bounds = scene.posed_bounds(group);
    assert_eq!(bounds.min, vec3(0.5, -0.5, 0.0));
    assert_eq!(bounds.max, vec3(4.5, 0.5, 0.0));
    scene[root].visible = false;
    assert!(scene.posed_bounds(group).is_empty());
    assert!(scene.posed_bounds(id).is_empty());
}
