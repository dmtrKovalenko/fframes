//! The black room with one line of text, where the film begins and ends.

use crate::{
    light::{
        camera::Camera,
        image::Image,
        scene::Lamp,
        text::{ADVANCE, CAPITAL, block, fill, outlines},
    },
    math::{V3, v3},
};

/// The size of the letters in meters. A small bird is as high as the cursor.
pub const EM: f32 = 0.42;
pub const CELL: f32 = EM * ADVANCE;

/// A line of text in the plane `z = at.z`, from its left end on the baseline.
#[derive(Clone, Copy, Debug)]
pub struct Line<'a> {
    pub text: &'a str,
    pub at: V3,
    pub em: f32,
    pub color: [f32; 3],
    /// 1 hides what is behind it, 0 is not there yet.
    pub solid: f32,
}

impl Line<'_> {
    /// Lamps close by light the letters a little. `mirror` draws the reflection in the
    /// water.
    pub fn draw(&self, image: &mut Image, camera: &Camera, lamps: &[Lamp], mirror: bool) {
        let seen = |p: V3| if mirror { p.mirror() } else { p };
        let polygons = outlines(self.text, |[x, y]| {
            let p = camera.project(seen(self.at + v3(x * self.em, y * self.em, 0.0)));
            [p.x, p.y]
        });
        let near: Vec<&Lamp> = lamps
            .iter()
            .filter(|l| (l.at - self.at).length() < 12.0)
            .collect();
        // The water has to know how close the reflected letters are.
        let far = mirror.then(|| camera.project(self.at).z);
        fill(image, &polygons, far, |x, y| {
            let p = seen(on_wall(camera, self.at.z, x, y));
            let mut c = self.color;
            for lamp in &near {
                let to = lamp.at - p;
                let lit = 1.0 / (to.dot(to) + 0.03);
                for (c, l) in c.iter_mut().zip(lamp.light) {
                    *c += l * lit * 0.22;
                }
            }
            [c[0], c[1], c[2], self.solid]
        });
    }
}

/// Where the ray through a pixel meets the wall of text.
fn on_wall(camera: &Camera, z: f32, x: f32, y: f32) -> V3 {
    let ray = camera.ray(x, y);
    camera.eye + ray * ((z - camera.eye.z) / ray.z)
}

/// The block cursor: its middle, its size, how far it is turned.
#[derive(Clone, Copy, Debug)]
pub struct Cursor {
    pub at: V3,
    pub size: [f32; 2],
    pub round: f32,
    pub angle: f32,
    pub color: [f32; 3],
}

impl Cursor {
    /// The cursor behind `column` letters of a line that starts at `start`.
    pub fn after(start: V3, column: usize) -> Self {
        Self {
            at: start + v3((column as f32 + 0.5) * CELL, EM * CAPITAL * 0.5, 0.0),
            size: [CELL * 0.94, EM * 1.06],
            round: 0.008,
            angle: 0.0,
            color: [0.0; 3],
        }
    }

    pub fn draw(&self, image: &mut Image, camera: &Camera) {
        let corners = block([0.0, 0.0], self.size, self.round, self.angle)
            .into_iter()
            .map(|[x, y]| {
                let p = camera.project(self.at + v3(x, y, 0.0));
                [p.x, p.y]
            })
            .collect();
        let c = self.color;
        fill(image, &vec![corners], None, |_, _| [c[0], c[1], c[2], 1.0]);
    }
}
