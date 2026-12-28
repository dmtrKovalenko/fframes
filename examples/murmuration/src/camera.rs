//! One camera, one shot. It never turns: like the view camera of a landscape photographer
//! it only moves and shifts its film, so the horizon stays a straight line.

use kurbo::Point;

use crate::{
    flock::{FREE, Flock, ROOST, STAGE, first_bird},
    math::{V3, glide, lerp, ramp, track, v3},
    score::{BAR, LANDINGS, TAKEOFF},
};

/// Focal length in pixels.
pub const FOCAL: f32 = 1600.0;

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub at: V3,
    /// The pixel of the point at an infinite distance straight ahead.
    pub center: f32,
    pub horizon: f32,
}

/// A camera that shows the point `subject` at the pixel (`x`, `y`) from `distance` meters.
fn framed(subject: V3, distance: f32, (x, y): (f32, f32), (center, horizon): (f32, f32)) -> V3 {
    v3(
        subject.x - (x - center) * distance / FOCAL,
        subject.y - (horizon - y) * distance / FOCAL,
        subject.z - distance,
    )
}

impl Camera {
    pub fn new(flock: &Flock, t: f32) -> Self {
        let film = (
            track(
                &[
                    (3.0, 960.0),
                    (14.0, 1120.0),
                    (28.0, 1500.0),
                    (52.0, 1430.0),
                    (66.0, 1380.0),
                    (LANDINGS, 960.0),
                ],
                t,
            ),
            track(
                &[
                    (3.6, 880.0),
                    (10.0, 1640.0),
                    (18.5, 1700.0),
                    (28.0, 890.0),
                    (64.0, 890.0),
                    (LANDINGS, 880.0),
                ],
                t,
            ),
        );

        // The three places of the camera: at the wires, next to the first bird, on the dyke.
        let wires = framed(
            v3(0.3, 8.12, 0.0),
            3.1 - 0.05 * (t - LANDINGS).max(0.0) / BAR,
            (960.0, 508.0),
            film,
        );
        let at = if t < FREE {
            // First it watches the bird leave, then it hurries after it.
            let distance = track(
                &[
                    (5.0, 9.0),
                    (6.8, 9.5),
                    (10.6, 2.6),
                    (13.0, 1.85),
                    (FREE, NEXT_TO),
                ],
                t,
            );
            let place = (
                track(&[(5.0, 1500.0), (9.0, 1050.0), (13.0, PLACE.0)], t),
                track(&[(5.0, 300.0), (9.0, PLACE.1)], t),
            );
            let bird = framed(first_bird(t), distance, place, film);
            wires.lerp(bird, glide(TAKEOFF - 0.1, 8.2, t))
        } else {
            // Then back, by doubling the distance again and again, until the flock fits.
            let back = glide(FREE, 29.5, t);
            let middle = flock.center(t.max(24.0));
            let distance = track(
                &[
                    (28.0, 118.0),
                    (38.0, 104.0),
                    (49.0, 118.0),
                    (55.0, 100.0),
                    (63.0, 112.0),
                    (72.0, 100.0),
                ],
                t,
            );
            let y = track(&[(28.0, 440.0), (64.0, 440.0), (71.0, 470.0)], t);
            let subject = (STAGE + (middle - STAGE) * 0.7)
                .lerp(ROOST + v3(0.0, 24.0, 22.0), glide(63.0, 71.0, t));
            let first = if t < 30.0 { flock.calm(0, t) } else { subject };
            let share = ramp(0.35, 0.95, back);
            let mut wide = framed(
                first.lerp(subject, share),
                NEXT_TO * (distance / NEXT_TO).powf(back),
                (lerp(PLACE.0, 960.0, share), lerp(PLACE.1, y, share)),
                film,
            );
            // Its feet stay on the ground.
            wide.y = wide.y.max(5.2);
            wide.lerp(wires, glide(70.2, LANDINGS - 0.25, t))
        };
        Self {
            at,
            center: film.0,
            horizon: film.1,
        }
    }

    /// Pixels per meter at `depth` (Z).
    pub fn scale(&self, depth: f32) -> f32 {
        FOCAL / (depth - self.at.z).max(0.01)
    }

    /// The pixel of a point, and pixels per meter there. `None` behind the camera.
    pub fn project(&self, p: V3) -> Option<(Point, f32)> {
        if p.z - self.at.z < 0.12 {
            return None;
        }
        let s = self.scale(p.z);
        Some((
            Point::new(
                f64::from(self.center + (p.x - self.at.x) * s),
                f64::from(self.horizon - (p.y - self.at.y) * s),
            ),
            s,
        ))
    }
}

/// Meters between the camera and the first bird, and the pixel of the bird.
const NEXT_TO: f32 = 1.75;
const PLACE: (f32, f32) = (1130.0, 500.0);
