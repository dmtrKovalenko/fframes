use rayon::prelude::*;

/// Linear light, red, green, blue and coverage or depth. 1 is the white of the finished
/// picture before the exposure, lamps are far brighter.
pub type Px = [f32; 4];

/// Rows handed to one thread at a time.
pub const BAND: usize = 16;

#[inline]
pub fn add(a: Px, b: Px) -> Px {
    std::array::from_fn(|i| a[i] + b[i])
}

#[inline]
pub fn scale(a: Px, s: f32) -> Px {
    std::array::from_fn(|i| a[i] * s)
}

#[inline]
pub fn mix(a: Px, b: Px, t: f32) -> Px {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Clone, Debug, Default)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub px: Vec<Px>,
}

impl Image {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            px: vec![[0.0; 4]; width * height],
        }
    }

    /// Black again, in another size if needed, without a new allocation when it fits.
    pub fn reset(&mut self, width: usize, height: usize) {
        self.width = width;
        self.height = height;
        self.px.resize(width * height, [0.0; 4]);
        self.px
            .par_chunks_mut(width * BAND)
            .for_each(|rows| rows.fill([0.0; 4]));
    }

    /// Fills every pixel in parallel. `f` gets the pixel center.
    pub fn paint(&mut self, f: impl Fn(f32, f32) -> Px + Sync) {
        let width = self.width;
        self.px
            .par_chunks_mut(width * BAND)
            .enumerate()
            .for_each(|(band, rows)| {
                for (i, px) in rows.iter_mut().enumerate() {
                    let (x, y) = (i % width, band * BAND + i / width);
                    *px = f(x as f32 + 0.5, y as f32 + 0.5);
                }
            });
    }

    /// Changes every pixel in parallel. `f` gets the pixel center and the old value.
    pub fn change(&mut self, f: impl Fn(f32, f32, Px) -> Px + Sync) {
        let width = self.width;
        self.px
            .par_chunks_mut(width * BAND)
            .enumerate()
            .for_each(|(band, rows)| {
                for (i, px) in rows.iter_mut().enumerate() {
                    let (x, y) = (i % width, band * BAND + i / width);
                    *px = f(x as f32 + 0.5, y as f32 + 0.5, *px);
                }
            });
    }

    /// Adds a share of another picture of the same size.
    pub fn blend(&mut self, other: &Self, share: f32) {
        let rows = self.width * BAND;
        self.px
            .par_chunks_mut(rows)
            .zip(other.px.par_chunks(rows))
            .for_each(|(to, from)| {
                for (to, from) in to.iter_mut().zip(from) {
                    *to = add(*to, scale(*from, share));
                }
            });
    }

    /// Puts a layer over a part of the picture, its upper left corner at `corner`. A pixel of
    /// the layer is `coarse` pixels wide, and its last channel says how much it covers.
    /// `last` gets the number of a pixel, how much of it is covered and its last channel, and
    /// tells the new one. Without an answer the layer does not reach this pixel.
    pub fn cover(
        &mut self,
        layer: &Self,
        corner: [i32; 2],
        coarse: usize,
        last: impl Fn(usize, f32, f32) -> Option<f32> + Sync,
    ) {
        let part = |from: i32, long: usize, size: usize| {
            let inside = |v: i32| v.clamp(0, size as i32) as usize;
            inside(from)..inside(from + (long * coarse) as i32)
        };
        let columns = part(corner[0], layer.width, self.width);
        let rows = part(corner[1], layer.height, self.height);
        let (width, small) = (self.width, 1.0 / coarse as f32);
        let at = |i: usize, from: i32| (i as f32 + 0.5 - from as f32) * small;
        self.px[rows.start * width..rows.end * width]
            .par_chunks_mut(width)
            .zip(rows)
            .for_each(|(row, y)| {
                for x in columns.clone() {
                    let l = layer.sample(at(x, corner[0]), at(y, corner[1]));
                    if l[3] > 0.0
                        && let Some(last) = last(y * width + x, l[3], row[x][3])
                    {
                        row[x] = add(l, scale(row[x], 1.0 - l[3]));
                        row[x][3] = last;
                    }
                }
            });
    }

    /// Bilinear, pixel centers at .5, held at the border.
    #[inline]
    pub fn sample(&self, x: f32, y: f32) -> Px {
        let x = (x - 0.5).clamp(0.0, (self.width - 1) as f32);
        let y = (y - 0.5).clamp(0.0, (self.height - 1) as f32);
        let (x0, y0) = (x as usize, y as usize);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let x1 = (x0 + 1).min(self.width - 1);
        let y1 = (y0 + 1).min(self.height - 1);
        let (top, bottom) = (y0 * self.width, y1 * self.width);
        let a = mix(self.px[top + x0], self.px[top + x1], fx);
        let b = mix(self.px[bottom + x0], self.px[bottom + x1], fx);
        mix(a, b, fy)
    }

    /// Half the size. A 4x4 tent keeps small lights from flickering while they move.
    pub fn half(&self) -> Self {
        let (width, height) = (self.width.div_ceil(2), self.height.div_ceil(2));
        let mut out = Self::new(width, height);
        out.paint(|x, y| {
            let (cx, cy) = (x * 2.0, y * 2.0);
            let mut sum = [0.0; 4];
            for (dx, dy) in [(-0.75, -0.75), (0.75, -0.75), (-0.75, 0.75), (0.75, 0.75)] {
                sum = add(sum, self.sample(cx + dx, cy + dy));
            }
            scale(sum, 0.25)
        });
        out
    }

    /// Blurred with a bell of the given deviation in pixels, 1 to 4.
    pub fn blur(&self, sigma: f32) -> Self {
        let radius = (sigma * 2.6).ceil() as i32;
        let mut kernel: Vec<f32> = (0..=radius)
            .map(|i| (-((i * i) as f32) / (2.0 * sigma * sigma)).exp())
            .collect();
        let total = kernel[0] + 2.0 * kernel[1..].iter().sum::<f32>();
        for k in &mut kernel {
            *k /= total;
        }
        let pass = |from: &Self, stride: i32, across: bool| {
            let mut out = Self::new(from.width, from.height);
            let (w, h) = (from.width as i32, from.height as i32);
            out.px
                .par_chunks_mut(from.width)
                .enumerate()
                .for_each(|(y, row)| {
                    for (x, px) in row.iter_mut().enumerate() {
                        let (x, y) = (x as i32, y as i32);
                        let mut sum = scale(from.px[(y * w + x) as usize], kernel[0]);
                        for (k, weight) in kernel.iter().enumerate().skip(1) {
                            let k = k as i32 * stride;
                            let (a, b) = if across {
                                (y * w + (x - k).max(0), y * w + (x + k).min(w - 1))
                            } else {
                                ((y - k).max(0) * w + x, (y + k).min(h - 1) * w + x)
                            };
                            sum = add(
                                sum,
                                scale(add(from.px[a as usize], from.px[b as usize]), *weight),
                            );
                        }
                        *px = sum;
                    }
                });
            out
        };
        pass(&pass(self, 1, true), 1, false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layer_can_hang_over_every_side() {
        let mut layer = Image::new(4, 4);
        layer.px.fill([0.5, 0.0, 0.0, 0.5]);
        for (corner, count) in [
            ([-2, -3], 2),
            ([8, 6], 4),
            ([3, 3], 16),
            ([-4, 0], 0),
            ([0, 8], 0),
            ([12, -9], 0),
        ] {
            let mut image = Image::new(10, 8);
            image.px.fill([1.0; 4]);
            image.cover(&layer, corner, 1, |_, k, _| Some(k));
            let covered = image.px.iter().filter(|p| p[1] == 0.5).count();
            assert_eq!(covered, count, "{corner:?}");
            image.cover(&layer, corner, 1, |_, _, _| None);
            assert_eq!(image.px.iter().filter(|p| p[1] == 0.5).count(), count);
        }
    }

    #[test]
    fn a_coarse_layer_covers_more() {
        let mut layer = Image::new(3, 2);
        layer.px.fill([0.5, 0.0, 0.0, 0.5]);
        let mut image = Image::new(20, 20);
        image.cover(&layer, [2, 5], 4, |_, k, _| Some(k));
        let covered = |x: usize, y: usize| image.px[y * 20 + x][0] == 0.5;
        assert!(covered(2, 5) && covered(13, 12));
        assert!(!covered(1, 5) && !covered(14, 12) && !covered(13, 13));
    }
}
