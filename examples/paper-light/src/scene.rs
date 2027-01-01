//! All lengths are in meters. The textures and two quadrature phases of
//! the ripples are built once. A frame changes only transforms and weights.
#![allow(clippy::unreadable_literal)]

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use fframes::three_d::*;

pub struct Set {
    scene: Scene,
    boat: NodeId,
    pub water: NodeId,
}

impl Set {
    pub fn new() -> Self {
        let mut scene = Scene::new()
            .environment(sky())
            .background(Background::Environment { blur: 0.24 });
        scene.add(Node::light(Light::hemisphere(0xb7e8ff, 0x6caee0, 0.62)));
        scene.add(
            Node::rect_light(0.28, 0.175, 0xffdca5, 9.2)
                .at(-0.266, 0.165, 0.145)
                .rotate_y(2.)
                .rotate_x(0.4),
        );
        let boat = boat(&mut scene);
        let water = scene.add(pond());
        scene
            .add(Node::mesh(Geometry::floor(4., 4.), Material::unlit(0x103844)).at(0., -0.055, 0.));
        Self { scene, boat, water }
    }

    pub fn pose(&self, t: f32) -> (Scene, Camera) {
        let mut scene = self.scene.clone();
        let phase = t * TAU / 6.;
        let (sn, cs) = phase.sin_cos();
        scene[self.boat].position = vec3(0.003 * sn, 0.0006 * cs, 0.);
        scene[self.boat].rotation = euler(0.018 * sn, -0.31 + 0.075 * sn, 0.009 * cs);
        if let Some(mesh) = scene[self.water].mesh_mut() {
            let (a, b) = (phase * 2.).sin_cos();
            mesh.morph_weights = vec![a, b];
        }
        let eye = vec3(0.149 + 0.031 * sn, 0.119 + 0.007 * cs, 0.35 - 0.014 * cs);
        let aim = vec3(0., 0.025, 0.);
        let lens = Lens {
            focal_length_mm: 43.,
            sensor_height_mm: 20.25,
            f_stop: 2.7,
        };
        let camera = lens
            .camera(eye.distance(aim) - 0.009)
            .unwrap_or_default()
            .position(eye)
            .look_at(aim)
            .compose(aim, vec2(0.523, 0.40), 16. / 9.);
        (scene, camera)
    }
}

// A hazy horizon with a warm disk and its long reflection in the ripples.
fn sky() -> Environment {
    let sun = vec3(-0.7, 0.133, -1.).normalize();
    let mut pixels = Vec::with_capacity(1024 * 512);
    for y in 0..512 {
        let elevation = (0.5 - (y as f32 + 0.5) / 512.) * PI;
        let (sy, cy) = elevation.sin_cos();
        for x in 0..1024 {
            let (s, c) = ((x as f32 + 0.5) * (TAU / 1024.) - PI).sin_cos();
            let ray = vec3(c * cy, sy, s * cy);
            let r = ray.distance(sun);
            let ridge = 0.095 + 0.02 * (c * 46.).sin() + 0.009 * (c * 110.).cos();
            let mist = (-(sy - ridge).max(0.) * 8.).exp();
            let sky = vec3(0.078, 0.245, 0.285).lerp(vec3(0.009, 0.057, 0.072), mist);
            let glow = 0.24 * (-4.5 * r).exp()
                + 2.2 * (-16. * r).exp()
                + 6.5 / (1. + (r / 0.059).powi(14));
            pixels.push(sky + vec3(1., 0.55, 0.23) * glow);
        }
    }
    Environment::map(Arc::new(EnvironmentMap::from_linear(1024, 512, pixels)), 1.)
}

fn pond() -> Node {
    // Spend the most triangles near the boat.
    let mut grid = Geometry::parametric(240, 200, |u, v| {
        let x = 2. * u - 1.;
        let z = 1. - 2. * v;
        vec3(x * (0.275 + 0.65 * x * x), 0., z * (0.20 + 1.6 * z * z))
    });
    for phase in [PI * 0.5, 0.] {
        let pose = grid.clone().deform(|p, _, _| {
            let r = vec2(p.x + 0.13, p.z - 0.02).length();
            let rings = (r * 208. - phase).cos() * (-10. * r).exp();
            let cross = (p.x * 62. + p.z * 116. - phase).sin();
            let swell = (p.x * 51. - p.z * 35. + phase).cos();
            let breeze = (p.x * 153. + p.z * 312. + (p.x * 88.).cos() + phase).sin();
            p + Vec3::Y * (0.0012 * rings + 0.00025 * cross + 0.00067 * swell + 0.000052 * breeze)
        });
        let delta = |a: &[Vec3], b: &[Vec3]| a.iter().zip(b).map(|(p, q)| *p - *q).collect();
        grid.morph_targets.push(MorphTarget {
            positions: delta(&pose.positions, &grid.positions),
            normals: delta(&pose.normals, &grid.normals),
            name: None,
        });
    }
    Node::mesh(grid, Material::standard(Rgb::WHITE).roughness(0.022))
        .optics(Optics::glass(1.333).attenuation([0.19, 0.64, 0.73], 0.18))
}

// Fibers run at a shallow angle across the sheet. Break the edge of the ink
// with the same grain so it stays attached to the paper as the boat moves.
fn stock(u: f32, v: f32) -> Rgb {
    let k = (u * 1024.) as u32 + 1024 * (v * 512.) as u32;
    let grain = k.wrapping_mul(0x9e3779b9) ^ (k >> 4).wrapping_mul(0x29b7131d);
    let pulp = (grain >> 16) as f32 / 65535. - 0.5;
    let fiber = (TAU * (229. * v + 31. * u + 0.08 * (u * 101.).sin())).cos();
    let p = vec2(2.16 * (u - 0.57), v - 0.538);
    let radius = p.length() + pulp * 0.004;
    let ridge = (p.x + 0.015).abs() * 0.89 - 0.013 + pulp * 0.003;
    let base = if radius < 0.078 && p.y < ridge {
        Rgb::hex(0xdd371a)
    } else if radius < 0.069 && p.y > ridge + 0.013 {
        Rgb::hex(0xc2934f)
    } else {
        Rgb::hex(0xfff7de)
    };
    base * (0.94 + 0.14 * pulp + 0.035 * fiber)
}

// A field of overlapping, gold-printed arcs on the outer folds.
fn print(u: f32, v: f32) -> Rgb {
    let p = vec2(20. * u, 9.2 * v);
    let mut edge = 1.;
    for row in [0., 1.] {
        let y = p.y - row * 0.5;
        let q = vec2(
            (p.x - row * 0.5).rem_euclid(1.) - 0.5,
            y.rem_euclid(1.) - 0.5,
        );
        if q.y < 0. && q.length() < 0.5 {
            edge = (q.length() * 8.).fract();
        }
    }
    let red = Rgb::hex(0xac180d).lerp(Rgb::hex(0xef4621), v);
    if edge < 0.16 || !(0.028..=0.975).contains(&v) {
        Rgb::hex(0xe5b76c)
    } else {
        red
    }
}

fn boat(scene: &mut Scene) -> NodeId {
    let root = scene.add(Node::group());
    let relief = Arc::new(Texture::from_height(768, 384, vec2(0.2, 0.1), |u, v| {
        let warp = (TAU * (5. * u + 3. * v)).sin();
        10e-6 * ((TAU * (147. * v + warp)).sin() + 0.7 * (TAU * (251. * u + 22. * v)).cos())
    }));
    let print = Arc::new(Texture::from_fn(1024, 512, print));
    let paper = SheetLayer::diffuse(Spectrum::uniform(0.05), Spectrum::uniform(5.));
    let ivory = Material::standard(0xfff0cf)
        .roughness(0.64)
        .normal_map(relief);
    let sail = ivory
        .clone()
        .map(Arc::new(Texture::from_fn(1024, 512, stock)));
    let lacquer = ivory.clone().map(print).clearcoat(0.12);
    let stock = Arc::new(Optics::sheet(paper).sheen(0x866a48, 0.52));
    for side in [-1., 1.] {
        let tip = vec3(0., 0.069, 0.);
        let keel = vec3(0., -0.002, 0.031 * side);
        let rim = vec3(0., 0.022, 0.037 * side);
        let left = vec3(-0.059, -0.003, 0.016 * side);
        let right = vec3(0.059, -0.003, 0.016 * side);
        for sign in [-1., 1.] {
            let end = vec3(0.105 * sign, 0.04, 0.);
            let bottom = if sign < 0. { left } else { right };
            let corner = vec3(0.065 * sign, 0.001, 0.);
            // A center peak made from four faces, with a second layer at the rim.
            let faces = [
                ([tip, corner, keel], &sail),
                ([end, bottom, rim], &lacquer),
                ([corner, keel, bottom], &ivory),
            ];
            for (points, finish) in faces {
                scene.add_to(
                    root,
                    Node::mesh(fold(points), finish.clone()).optics(stock.clone()),
                );
            }
            let lip = [end, rim + Vec3::Y * 0.002, rim];
            let edge = Geometry::tube(&[end, rim], 0.00032, 6);
            scene.add_to(root, Node::mesh(edge, Material::metal(0xe4ad58, 0.29)));
            let crease = Geometry::tube(&[rim, bottom], 0.00018, 6);
            scene.add_to(root, Node::mesh(crease, ivory.clone()));
            scene.add_to(
                root,
                Node::mesh(fold(lip), ivory.clone()).optics(stock.clone()),
            );
        }
        scene.add_to(
            root,
            Node::mesh(fold([left, right, rim]), ivory.clone()).optics(stock.clone()),
        );
    }
    root
}

fn fold(points: [Vec3; 3]) -> Geometry {
    let uv = points
        .iter()
        .map(|p| vec2(p.x / 0.216 + 0.5, 0.9 - p.y / 0.1))
        .collect();
    Geometry::new(points.to_vec(), Vec::new(), uv, vec![0, 1, 2])
}
