//! What the still water would show, and what a ray that leaves the moving water meets in it.

use rayon::prelude::*;

use super::image::Image;

const TILE: usize = 8;
/// The longest step along a ray in pixels, and the most steps.
const STEP: f32 = 2.5;
const STEPS: f32 = 48.0;

pub struct Mirror {
    /// The last channel is the distance of the things.
    pub image: Image,
    /// The closest thing in and around every square of `TILE` pixels.
    tiles: Vec<f32>,
    wide: usize,
}

impl Mirror {
    pub fn new(image: Image) -> Self {
        let (wide, high) = (image.width.div_ceil(TILE), image.height.div_ceil(TILE));
        let tiles = (0..wide * high)
            .into_par_iter()
            .map(|i| {
                let from = |tile: usize| (tile * TILE).saturating_sub(2);
                let (x, y) = (from(i % wide), from(i / wide));
                let to = (x + TILE + 4).min(image.width);
                image.px[y * image.width..]
                    .chunks(image.width)
                    .take(TILE + 4)
                    .flat_map(|row| &row[x..to])
                    .fold(f32::MAX, |least, p| least.min(p[3]))
            })
            .collect();
        Self { image, tiles, wide }
    }

    /// The closest thing at a pixel or right next to it.
    #[inline]
    fn closest(&self, [x, y]: [f32; 2]) -> f32 {
        let image = &self.image;
        let x = ((x - 1.5).max(0.0) as usize).min(image.width - 1);
        let y = ((y - 1.5).max(0.0) as usize).min(image.height - 1);
        let to = (x + 4).min(image.width);
        image.px[y * image.width..]
            .chunks(image.width)
            .take(4)
            .flat_map(|row| &row[x..to])
            .fold(f32::MAX, |least, p| least.min(p[3]))
    }

    /// Nothing around a pixel is closer than this.
    #[inline]
    fn beyond(&self, [x, y]: [f32; 2]) -> f32 {
        let x = (x.max(0.0) as usize).min(self.image.width - 1) / TILE;
        let y = (y.max(0.0) as usize).min(self.image.height - 1) / TILE;
        self.tiles[y * self.wide + x]
    }

    /// Follows a ray that leaves the water at the distance `depth`. It starts at the pixel
    /// `here` and is `to` further when it is infinitely far away. The result is the share
    /// of this way after which it meets something.
    pub fn meets(&self, here: [f32; 2], to: [f32; 2], depth: f32) -> f32 {
        let at = |share: f32| [here[0] + to[0] * share, here[1] + to[1] * share];
        // Where the ray has come as far as `z`.
        let share = |z: f32| 1.0 - depth / z;
        let steps = (to[0].hypot(to[1]) / STEP).ceil().clamp(1.0, STEPS);
        let step = 1.0 / steps;
        for k in 0..=steps as usize {
            let now = k as f32 * step;
            if share(self.beyond(at(now))) > now + step {
                continue;
            }
            // Something that the ray reaches in this step. It has passed what is closer.
            let there = share(self.closest(at(now)));
            if there <= now + step && (there > now - step || k == 0) {
                let there = there.max(0.02);
                if share(self.closest(at(there))) < now - step {
                    break;
                }
                return there;
            }
        }
        // It ends behind something that it has passed: shows what is next to it.
        (0..=steps as usize)
            .rev()
            .map(|k| k as f32 * step)
            .find(|now| share(self.closest(at(*now))) > *now)
            .unwrap_or(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A board 10 meters away between the pixels 40 and 52, in front of the sky.
    fn board() -> Mirror {
        let mut image = Image::new(120, 40);
        image.paint(|x, _| {
            if (40.0..52.0).contains(&x) {
                [1.0, 1.0, 1.0, 10.0]
            } else {
                [0.0, 0.0, 0.0, 1e5]
            }
        });
        Mirror::new(image)
    }

    #[test]
    fn a_moved_reflection_has_no_holes() {
        let mirror = board();
        for way in [-60.0f32, -30.0, 12.0, 45.0] {
            let seen = |x: f32| {
                let share = mirror.meets([x, 20.0], [way, 0.0], 8.0);
                mirror.image.sample(x + way * share, 20.0)[0]
            };
            // The water is 8 meters away: the ray has gone a fifth of its way.
            let moved = way * 0.2;
            for x in 42..50 {
                assert!(seen(x as f32 + 0.5 - moved) > 0.9, "{way} {x}");
            }
            for x in (22..38).chain(55..80) {
                assert!(seen(x as f32 + 0.5 - moved) < 0.1, "{way} {x}");
            }
        }
    }

    #[test]
    fn the_sky_is_infinitely_far() {
        let share = board().meets([90.0, 10.0], [20.0, 5.0], 3.0);
        assert!(share > 0.99, "{share}");
    }
}
