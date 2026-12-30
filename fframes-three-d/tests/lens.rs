use fframes_three_d::*;

fn close(a: Vec3, b: Vec3) {
    assert!(a.distance(b) < 3e-5, "{a} != {b}");
}

#[test]
fn projection_and_rays_agree_with_roll_shift_and_clipping() {
    let aspect = 16.0 / 9.0;
    let anchor = vec3(0.1, -0.15, 0.2);
    let uv = vec2(0.7, 0.25);
    for camera in [Camera::perspective(63.), Camera::orthographic(3.1)] {
        let mut camera = camera.at(-1., 2., 3.).roll(0.83).clip(0.12, 10.);
        camera.shift = vec2(0.3, 0.4);
        let composed = camera.compose(anchor, uv, aspect);
        assert_eq!(composed.position, camera.position);
        assert_eq!(composed.forward(), camera.forward());
        let rays = composed.rays(aspect);
        let ray = rays.ray(uv, Vec2::ZERO);
        close(ray.at(ray.direction.dot(anchor - ray.origin)), anchor);
        for pixel in [Vec2::ZERO, vec2(0.36, 0.81), Vec2::ONE] {
            let r = rays.ray(pixel, Vec2::ZERO);
            for (t, depth) in [(r.min, camera.near), (r.max, camera.far)] {
                let p = composed.project(r.at(t), aspect, 1.).unwrap();
                close(p, vec3(pixel.x * aspect, pixel.y, depth));
            }
        }
        let behind = camera.position - camera.forward();
        assert_eq!(camera.compose(behind, uv, aspect), camera);
    }
}

#[test]
fn opposite_edges_of_the_lens_meet_on_the_focus_plane() {
    let lens = Lens {
        focal_length_mm: 50.,
        sensor_height_mm: 24.,
        f_stop: 2.,
    };
    let camera = lens.camera(0.1).unwrap().at(0., 0., 0.1);
    // At 1:1 magnification the field height at the focus is the sensor height.
    assert!((camera.pixel_size(Vec3::ZERO, 0.024, 1080.) - 1080.).abs() < 1e-3);
    let rays = camera.rays(1.7);
    let uv = vec2(0.22, 0.43);
    let a = rays.ray(uv, Vec2::X);
    let b = rays.ray(uv, -Vec2::X);
    assert!((a.origin.distance(b.origin) - 0.025).abs() < 1e-6);
    close(a.at(-0.1 / a.direction.z), b.at(-0.1 / b.direction.z));
    let far = camera
        .project(a.at(-200.0 / a.direction.z), 1836., 1080.)
        .unwrap();
    let radius = (far.x - uv.x * 1836.).abs();
    assert!((radius - camera.focus.unwrap().blur * (1.0 - 0.1 / 200.)).abs() < 1e-3);
}

#[test]
fn invalid_optics_and_parallel_rays() {
    let lens = Lens {
        focal_length_mm: 80.,
        sensor_height_mm: 24.,
        f_stop: 5.6,
    };
    for d in [-1., 0., 0.08, f32::NAN, f32::INFINITY] {
        assert!(lens.camera(d).is_none());
    }
    assert!(Lens { f_stop: 0., ..lens }.camera(1.).is_none());
    // The subject stays inside the clip planes, near and far.
    for d in [0.081, 1., 2000.] {
        let camera = lens.camera(d).unwrap();
        assert!(camera.near < d && d < camera.far);
    }
    assert!(
        Lens {
            sensor_height_mm: 0.,
            ..lens
        }
        .camera(1.)
        .is_none()
    );
    let mut side = Camera::perspective(50.).at(-1., 0., 0.);
    side.up = Vec3::X;
    let chief = side.rays(1.).ray(Vec2::splat(0.5), Vec2::ZERO);
    close(chief.direction, Vec3::X);
    close(side.project(Vec3::ZERO, 2., 2.).unwrap(), Vec3::ONE);
    let cam = Camera::orthographic(2.).focus(0.3, 120.);
    let rays = cam.rays(1.);
    assert_eq!(
        rays.ray(Vec2::ZERO, Vec2::X),
        rays.ray(Vec2::ZERO, -Vec2::Y)
    );
    assert_eq!(rays.ray(Vec2::ONE, Vec2::X).direction, cam.forward());
    assert_eq!(Ray::new(Vec3::X, Vec3::ZERO).direction, Vec3::ZERO);
}
