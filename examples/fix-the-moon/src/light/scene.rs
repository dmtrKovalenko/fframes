//! One moment of the world, and how it becomes a picture.

use std::f32::consts::{PI, TAU};

use rayon::prelude::*;

use super::{
    camera::{Camera, REFERENCE},
    image::{Image, Px, add, mix, scale},
    ink::{self, Ink, Last},
    mirror::Mirror,
    post::{self, Finish},
    sky::{STARS, Sky},
    stone::{Hit, Placed, Stones},
    stroke::{self, Cover, Lens, Stroke},
    volume::{CRUMBS, SMOKE},
    water::{Ring, Surface},
};
use crate::{
    bird::{self, Around, Brush, Part, Pose},
    clock::BAR,
    math::{V3, lerp, ramp, v3},
    moon::{HOLLOW, MOON, RADIUS, Skin, wound},
    terminal::Line,
};

/// A small light.
#[derive(Clone, Copy, Debug)]
pub struct Lamp {
    pub at: V3,
    /// The light that reaches a wall one meter away.
    pub light: [f32; 3],
    /// Meters. Keeps things that touch the lamp from burning out.
    pub size: f32,
    /// How much the air around it glows.
    pub halo: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Haze {
    /// The share of light lost per meter close to the water, and how high it reaches.
    pub thick: f32,
    pub height: f32,
    /// Low mist over the water: how dense, how high.
    pub mist: f32,
    pub mist_height: f32,
}

/// The gold in the cracks of the moon.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gold {
    /// How far it has run from the wound in meters along the surface.
    pub reach: f32,
    pub light: f32,
    /// The light of the whole moon.
    pub moon: f32,
    /// How much wider the seams are, for a lens that can not see them otherwise.
    pub wider: f32,
}

type Make<'a> = Box<dyn Fn(usize, &mut Vec<Stroke>) + Sync + Send + 'a>;

/// Many strokes, made on the thread that draws them.
pub struct Batch<'a> {
    pub count: usize,
    pub make: Make<'a>,
}

impl<'a> Batch<'a> {
    pub fn new(count: usize, make: impl Fn(usize, &mut Vec<Stroke>) + Sync + Send + 'a) -> Self {
        Self {
            count,
            make: Box::new(make),
        }
    }
}

pub struct World<'a> {
    pub t: f32,
    pub camera: Camera,
    pub focus: f32,
    pub aperture: f32,
    pub sky: Sky,
    pub haze: Haze,
    pub swell: f32,
    pub chop: f32,
    pub rings: Vec<Ring>,
    pub lamps: Vec<Lamp>,
    pub stones: Vec<Placed>,
    /// Birds close enough to show their feathers. Their light needs a lamp.
    pub birds: Vec<Pose>,
    pub gold: Gold,
    /// Where the finished moon stands. It lights the world with its gold and its glow.
    pub moon_at: V3,
    pub batches: Vec<Batch<'a>>,
    /// Text that stands in the world.
    pub lines: Vec<Line<'a>>,
    pub finish: Finish,
    /// How strong the shafts of light from the moon are.
    pub shafts: f32,
}

/// The color of the haze looking along the unit vector `d`.
fn air(sky: &Sky, d: V3) -> [f32; 3] {
    let toward = (-d.z).max(0.0);
    let spot = toward * (-(d.x * d.x * 1.8 + d.y * d.y * 5.0) * 2.4).exp();
    std::array::from_fn(|i| sky.horizon[i] * 1.05 + sky.glow[i] * spot * 0.62 + sky.moon[i] * 0.05)
}

impl Haze {
    /// The light that gets through `far` meters of haze from `eye` along `d`.
    fn through(&self, eye: V3, d: V3, far: f32) -> f32 {
        let h = self.height;
        let start = (-eye.y.max(0.0) / h).exp();
        let depth = if d.y.abs() < 1e-3 {
            self.thick * start * far
        } else {
            self.thick * h * start * (1.0 - (-(d.y * far / h).clamp(-30.0, 30.0)).exp()) / d.y
        };
        (-depth).exp()
    }
}

/// Waves too small to see still smear the light, mostly up and down.
const SMEAR: [(f32, f32); 7] = [
    (0.0, 0.26),
    (-0.6, 0.20),
    (0.6, 0.20),
    (-1.25, 0.115),
    (1.25, 0.115),
    (-2.1, 0.055),
    (2.1, 0.055),
];

fn hazy(color: [f32; 3], air: [f32; 3], through: f32) -> [f32; 3] {
    std::array::from_fn(|i| air[i] + (color[i] - air[i]) * through)
}

/// The slope of baked noise at `p`.
fn bumps(p: V3) -> V3 {
    const E: f32 = 0.018;
    let a = SMOKE.at(p + v3(E, -E, -E));
    let b = SMOKE.at(p + v3(-E, -E, E));
    let c = SMOKE.at(p + v3(-E, E, -E));
    let d = SMOKE.at(p + v3(E, E, E));
    v3(a - b - c + d, -a - b + c + d, -a + b - c + d) * (1.0 / (4.0 * E))
}

/// How a bird moves in the picture, and how much of it is lost in the lens. All in pixels.
struct Seen<'a> {
    pose: &'a Pose,
    /// Where it is, and how far away.
    at: V3,
    away: f32,
    blur: f32,
    /// The way that it flies while the shutter is open, and the one of its wings.
    way: [f32; 2],
    sweep: f32,
    /// It comes closer or flies away, and not only past.
    comes: bool,
}

impl<'a> Seen<'a> {
    fn new(lens: &Lens, pose: &'a Pose) -> Self {
        let camera = if lens.mirror {
            lens.camera.mirrored()
        } else {
            lens.camera
        };
        let at = camera.project(pose.at);
        let away = at.z.max(0.05);
        let way = camera.moved(pose.at, pose.way);
        let size = pose.scale * camera.focal / away;
        // How much it grows on the way.
        let grows = pose.way.dot(camera.forward).abs() / away;
        let comes = grows > 0.02 && size > 0.1 * camera.size[1] as f32;
        let sweep = bird::sweep(pose, &camera);
        Self {
            pose,
            at,
            away,
            blur: lens.blur(away),
            way,
            sweep: if comes {
                sweep.max(way[0].hypot(way[1]) + grows * size)
            } else {
                sweep
            },
            comes,
        }
    }

    /// Whether it flies past, `unit` is the size of a pixel of the reference.
    fn passes(&self, unit: f32) -> bool {
        !self.comes && self.way.iter().any(|way| way.abs() > 2.5 * unit)
    }

    /// One picture of it is enough.
    fn still(&self, unit: f32) -> bool {
        self.blur <= 1.2 * unit
            && self.sweep <= 2.0 * unit
            && !self.passes(unit)
            && self.pose.solid >= 1.0
    }

    /// How often it has to be painted, so that no eye sees it more than once.
    fn parts(&self, sight: &Sight) -> usize {
        let sweep = self.sweep / sight.coarse as f32;
        // The softness of the lens hides large steps.
        let sweep = sweep / (1.0 + 0.35 * sight.blur);
        let steps = (sweep * 1.4).sqrt().max(sweep / 12.0);
        (steps.ceil() as usize).clamp(1, 32)
    }
}

/// The part of the picture that a bird with a layer of its own fills.
struct Sight {
    camera: Camera,
    /// Its upper left corner in the whole picture.
    corner: [i32; 2],
    /// How many pixels of the picture one of its own is wide. A soft bird needs only a few.
    coarse: usize,
    way: [f32; 2],
    blur: f32,
    /// The stones hide it feather by feather, not as a whole.
    exact: bool,
}

impl Sight {
    fn new(camera: &Camera, seen: &Seen, passes: bool) -> Option<Self> {
        let at = seen.at;
        let long = seen.way[0].hypot(seen.way[1]);
        let way = seen
            .way
            .map(|w| w * (camera.size[1] as f32 / long.max(1.0)).min(1.0));
        // The faster, the softer.
        let speed = if passes { 0.035 } else { 0.0 };
        let blur = seen.blur.hypot(speed * long.min(camera.size[1] as f32));
        let reach = bird::REACH * seen.pose.scale;
        let coarse = [8, 4, 2].into_iter().find(|c| blur > 2.5 * *c as f32);
        let coarse = coarse.unwrap_or(1);
        let one = coarse as f32;
        let reach = reach * camera.focal / (at.z - reach).max(0.1) + 4.0 * blur + 3.0 * one;
        // All of its way, as far as the picture can see any of it.
        let sides = [0, 1].map(|i| {
            let (at, size) = ([at.x, at.y][i], camera.size[i] as f32);
            let seen = way[i].abs() + 2.0 * one;
            let reach = reach + 0.5 * way[i].abs();
            let from = (at - reach).max(-seen).floor();
            let to = (at + reach).min(size + seen).ceil();
            (from, to)
        });
        if sides.iter().any(|(from, to)| to - from < 2.0) {
            return None;
        }
        let corner = sides.map(|(from, _)| from);
        // A smear leads back from the end of the way.
        let end = if passes { 0.5 } else { 0.0 };
        Some(Self {
            camera: Camera {
                focal: camera.focal / one,
                center: [0, 1].map(|i| (camera.center[i] - corner[i] + end * way[i]) / one),
                size: sides.map(|(from, to)| ((to - from) as usize).div_ceil(coarse)),
                ..*camera
            },
            corner: corner.map(|c| c as i32),
            coarse,
            way: way.map(|w| w / one),
            blur: blur / one,
            exact: coarse == 1 && !passes,
        })
    }

    /// The same part of the distances in a picture of the width `width`.
    fn cut(&self, depth: &[f32], width: usize) -> Vec<f32> {
        let [w, h] = self.camera.size;
        let size = [width as i32, (depth.len() / width) as i32];
        let mut out = vec![f32::INFINITY; w * h];
        out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            for (x, z) in row.iter_mut().enumerate() {
                let (x, y) = (x as i32 + self.corner[0], y as i32 + self.corner[1]);
                if (0..size[0]).contains(&x) && (0..size[1]).contains(&y) {
                    *z = depth[y as usize * width + x as usize];
                }
            }
        });
        out
    }
}

impl World<'_> {
    /// The light of a stone at one point, before the haze.
    fn stone(&self, hit: &Hit, near: &[Vec<Lamp>]) -> [f32; 3] {
        let placed = &self.stones[hit.placed];
        let r = hit.rest.length();
        let out = hit.rest * (1.0 / r);
        let pixel = hit.depth / self.camera.focal;
        let view = (self.camera.eye - hit.world).normalize();
        // Seen from the side, a pixel covers more of the stone. There it has two samples in a
        // row.
        let faces = placed.turned.out(hit.rest_normal).dot(view).abs();
        let across = pixel.max(0.5 * pixel / faces.max(0.03));
        // The old surface of the moon, or fresh broken rock.
        let crust = ramp(0.25, 0.6, hit.rest_normal.dot(out)) * ramp(RADIUS - 2.4, RADIUS - 1.0, r);
        let place = MOON.skin.at(out);
        let far = ramp(0.05, 0.5, across);
        let mut rough = V3::ZERO;
        for (size, strength) in [(9.0, 0.16), (2.3, 0.15), (0.55, 0.12)] {
            let seen = 1.0 - ramp(size * 0.10, size * 0.5, across);
            if seen > 0.0 {
                rough += bumps(hit.rest * (1.0 / size * 0.25)) * (strength * seen * 0.55);
            }
        }
        let ground = Skin::normal(out, &place);
        let bend = ground - out;
        let normal = (hit.rest_normal + bend * crust - rough * lerp(1.0, 0.28, crust)).normalize();
        let layers = SMOKE.at(v3(r * 0.021, 0.0, 0.0) + hit.rest * 0.004);
        let grit = SMOKE.at(hit.rest * 0.09) * (1.0 - far * 0.6);
        let rock = 0.13 + 0.055 * layers + 0.045 * grit;
        let albedo = lerp(rock, place.albedo * (1.0 + 0.12 * grit), crust).max(0.02);
        let normal = placed.turned.out(normal);
        // Hollows of the ground see less of the sky.
        let open = lerp(0.72 + 0.4 * grit, ramp(-3.4, 0.6, place.height), crust).clamp(0.15, 1.0);
        let mut light = [0.0f32; 3];
        let above = 0.5 + 0.5 * normal.y;
        let behind = (0.35 - normal.z * 0.65).max(0.0);
        let edge = (1.0 - view.dot(normal).max(0.0)).powi(3);
        for (c, l) in light.iter_mut().enumerate() {
            *l += self.sky.ambient[c] * (0.12 + 0.88 * above) * open;
            *l += self.sky.horizon[c] * 1.3 * open;
            *l += self.sky.glow[c] * (behind * 0.5 + edge * 0.5) * open;
        }
        let key = normal.dot(v3(-0.62, 0.52, 0.58)).max(0.0) * open;
        for (c, l) in light.iter_mut().enumerate() {
            *l += self.sky.key[c] * key;
        }
        let mut shine = [0.0f32; 3];
        for lamp in &near[hit.placed] {
            let to = lamp.at - hit.world;
            let d2 = to.dot(to);
            let l = to * (1.0 / d2.sqrt().max(1e-4));
            let facing = normal.dot(l);
            // Dust scatters light around the edge a little.
            let lit = ((facing + 0.18) / 1.18).max(0.0) / (d2 + lamp.size * lamp.size);
            if lit <= 0.0 {
                continue;
            }
            let half = (l + view).normalize();
            let gloss = normal.dot(half).max(0.0).powi(22) * 0.35 * (1.0 - crust * 0.8);
            for c in 0..3 {
                light[c] += lamp.light[c] * lit;
                shine[c] += lamp.light[c] * lit * gloss;
            }
        }
        // Wet and dark where the water has just been.
        let wet = ramp(2.6, 0.1, hit.world.y) * 0.55;
        let tint = [1.0, 0.985, 0.95];
        let mut color: [f32; 3] =
            std::array::from_fn(|c| light[c] * albedo * tint[c] * (1.0 - wet) + shine[c]);
        // What is left of its light sleeps in the veins of the inside.
        if placed.ember > 0.0 && crust < 1.0 {
            let deep = ramp(RADIUS - 1.0, HOLLOW + 1.0, r);
            // Lines where the noise crosses zero, equally thick everywhere and never thinner
            // than a pixel.
            let line = |p: V3, size: f32, width: f32| {
                let q = p * (1.0 / size);
                let away = SMOKE.at(q).abs() / bumps(q).length().max(0.6) * size;
                let w = width.hypot(pixel * 0.7);
                (-(away / w).powi(2)).exp() * width / w
            };
            let vein = line(hit.rest, 70.0, 0.13) * 1.35
                + line(hit.rest + v3(19.0, 7.0, 40.0), 31.0, 0.070) * 0.55;
            // Around a vein the stone itself glows a little.
            let soak = (-(SMOKE.at(hit.rest * (1.0 / 70.0)) * 6.0).powi(2)).exp();
            let glass =
                (CRUMBS.at(hit.rest * 0.055).powi(4) * CRUMBS.at(hit.rest * 0.19)).min(0.16);
            // It still beats, once in every bar, from the inside out through all the stones.
            let patch = SMOKE.at(hit.rest * 0.008);
            let wave = self.t / BAR - (r - HOLLOW) * 0.024 + patch * 0.5;
            let beat = (0.5 + 0.5 * (wave * TAU).cos()).powi(6);
            let breath = 0.62 + 0.20 * (self.t * 0.9 + patch * 7.0).sin() + 1.15 * beat;
            let sleep = (vein * (0.18 + 0.82 * deep)
                + soak * soak * 0.20 * deep
                + glass * deep.powi(3) * 1.1)
                * (1.0 - crust)
                * placed.ember
                * breath;
            for (c, tone) in [0.20, 0.52, 1.0].into_iter().enumerate() {
                color[c] += sleep * tone + (vein * vein * 0.16) * placed.ember * (1.0 - crust);
            }
        }
        let gold = &self.gold;
        if gold.light > 0.0 || gold.moon > 0.0 {
            let along = out.dot(wound()).clamp(-1.0, 1.0).acos() * RADIUS;
            // It starts at the wound, and then runs faster here and slower there.
            let ragged = (SMOKE.at(out * 0.7) - SMOKE.at(wound() * 0.7)) * 16.0;
            // Short at first, and then a river.
            let long = (0.25 + gold.reach * 0.7).min(9.0);
            let here = ramp(gold.reach, gold.reach - long, along + ragged);
            let front =
                (-((along + ragged - gold.reach + long * 0.45) / (long * 0.55)).powi(2)).exp();
            let crack = MOON.skin.crack(out);
            let lit = gold.moon.min(1.0);
            // Never thinner than a pixel, only dimmer.
            let thick = lerp(0.16, 0.55, lit) + gold.wider;
            let width = thick.hypot(pixel * 0.75);
            let line = (-(crack / width).powi(2)).exp() * (thick / width).powf(0.55);
            // From close by the glow stays at the edge, from far away it is part of the line.
            let soft = lerp(0.42, 2.1, ramp(0.012, 0.13, pixel));
            let around = (-crack / soft).exp() * 0.10 * (1.0 - 0.6 * lit);
            // The crack itself is full of it.
            let steep = 1.0 - ramp(0.25, 0.6, hit.rest_normal.dot(out));
            let full = steep
                * ramp(1.1, 0.35, crack).max(lit * ramp(5.0, 3.0, crack))
                * ramp(RADIUS - 5.0, RADIUS - 0.4, r);
            let seam =
                ((line + around) * crust + full * 1.6) * here * (1.0 + front * 2.5) * gold.light;
            if gold.moon > 0.0 {
                // Lit from inside: bright highlands, darker seas, the relief still there.
                let relief = 0.50 + 0.50 * normal.dot(v3(-0.45, 0.62, 0.64).normalize());
                let limb = 0.42 + 0.58 * view.dot(placed.turned.out(out)).max(0.0).powf(0.5);
                // Metal lets no light through.
                let metal = (-(crack / width).powi(2)).exp() * 0.96;
                let sea = place.albedo * (place.albedo / 0.30).clamp(0.2, 1.4);
                let face = sea * relief * limb * gold.moon * crust * (1.0 - metal);
                for (c, tone) in [1.0, 0.93, 0.80].into_iter().enumerate() {
                    color[c] += face * tone;
                }
            }
            for (c, tone) in [1.0, 0.56 - 0.10 * lit, 0.17 - 0.09 * lit]
                .into_iter()
                .enumerate()
            {
                color[c] += seam * tone;
            }
        }
        color
    }

    /// The lamps that light each stone. Far ones melt into a single one.
    fn near(&self) -> Vec<Vec<Lamp>> {
        const MOST: usize = 9;
        self.stones
            .iter()
            .map(|placed| {
                if self.lamps.len() <= MOST {
                    return self.lamps.clone();
                }
                let reach = MOON.stones[placed.stone].reach;
                let strength = |l: &Lamp| {
                    let far = ((l.at - placed.at).length() - reach).max(1.0);
                    (l.light[0] + l.light[1] + l.light[2]) / (far * far + l.size * l.size)
                };
                let mut lamps: Vec<(f32, &Lamp)> =
                    self.lamps.iter().map(|l| (strength(l), l)).collect();
                lamps.sort_by(|a, b| b.0.total_cmp(&a.0));
                let rest = &lamps[MOST - 1..];
                let total: f32 = rest.iter().map(|l| l.0).sum::<f32>().max(1e-12);
                let mut all = Lamp {
                    at: V3::ZERO,
                    light: [0.0; 3],
                    size: 20.0,
                    halo: 0.0,
                };
                for (share, lamp) in rest {
                    all.at += lamp.at * (share / total);
                    for (sum, c) in all.light.iter_mut().zip(lamp.light) {
                        *sum += c;
                    }
                }
                let mut near: Vec<Lamp> = lamps[..MOST - 1].iter().map(|l| *l.1).collect();
                near.push(all);
                near
            })
            .collect()
    }

    fn lens(&self, camera: Camera, mirror: bool) -> Lens {
        Lens {
            camera,
            focus: self.focus,
            aperture: self.aperture,
            haze: self.haze.thick * 0.55,
            mirror,
        }
    }

    fn stars(&self, image: &mut Image, depth: &[f32], camera: Camera, mirror: bool) {
        if self.sky.stars <= 0.0 {
            return;
        }
        let far = 6000.0;
        let lens = Lens {
            haze: 0.0,
            ..self.lens(camera, mirror)
        };
        let unit = far / camera.focal;
        let cover = Cover::sharp(depth);
        stroke::draw(image, Some(&cover), &lens, STARS.len(), |i, out| {
            let star = &STARS[i];
            let seen = if mirror { star.at.mirror() } else { star.at };
            if camera.aim(seen).is_none_or(|[x, y]| {
                x < -9.0
                    || y < -9.0
                    || x > camera.size[0] as f32 + 9.0
                    || y > camera.size[1] as f32 + 9.0
            }) {
                return;
            }
            let left = self.sky.look(star.at)[3] * ramp(0.0, 0.20, star.at.y);
            let twinkle =
                1.0 + 0.45 * (self.t * (5.0 + (star.seed % 7) as f32) + star.seed as f32).sin();
            let light = star.light * self.sky.stars * left * left * twinkle;
            if light < 0.002 {
                return;
            }
            // A brighter star also looks larger.
            let radius = unit * (1.0 + 0.55 * star.light.sqrt());
            out.push(Stroke::point(
                self.camera.eye + star.at * far,
                radius,
                star.color.map(|c| c * light * 2.2),
            ));
        });
    }

    /// Stones over a picture that already holds the sky or the water.
    fn put(&self, image: &mut Image, stones: &Image, depth: &[f32], camera: &Camera, mirror: bool) {
        let width = image.width;
        image.change(|x, y, below| {
            let i = y as usize * width + x as usize;
            let [r, g, b, cover] = stones.px[i];
            if cover <= 0.0 {
                return below;
            }
            let ray = camera.ray(x, y);
            let long = ray.length();
            let mut d = ray * (1.0 / long);
            if mirror {
                d = d.mirror();
            }
            let through = self.haze.through(self.camera.eye, d, depth[i] * long);
            let air = air(&self.sky, d);
            let color: [f32; 3] =
                std::array::from_fn(|c| [r, g, b][c] * through + air[c] * (1.0 - through) * cover);
            [
                color[0] + below[0] * (1.0 - cover),
                color[1] + below[1] * (1.0 - cover),
                color[2] + below[2] * (1.0 - cover),
                0.0,
            ]
        });
    }

    /// The world upside down, as a perfect mirror would show it, in half the size.
    fn reflection(&self, near: &[Vec<Lamp>]) -> Mirror {
        let [w, h] = self.camera.size;
        let camera = self.camera.resized([w / 2, h / 2]);
        let mut image = Image::new(w / 2, h / 2);
        image.paint(|x, y| {
            let d = camera.ray(x, y).normalize().mirror();
            let d = if d.y < 0.002 {
                v3(d.x, 0.002, d.z).normalize()
            } else {
                d
            };
            let [r, g, b, _] = self.sky.look(d);
            let through = self.haze.through(self.camera.eye, d, 1e5);
            let [r, g, b] = hazy([r, g, b], air(&self.sky, d), through);
            [r, g, b, 0.0]
        });
        let stones = Stones::new(camera, true, &self.stones);
        let (light, depth) = stones.shade(|hit| self.stone(hit, near));
        self.stars(&mut image, &depth, camera, true);
        self.put(&mut image, &light, &depth, &camera, true);
        let lens = self.lens(camera, true);
        if self.aperture > 0.3 {
            // The water is close, but what it shows is not.
            let width = image.width;
            image = post::defocus(&image, |x, y| {
                lens.blur(depth[y as usize * width + x as usize].min(1e5))
            });
        }
        // The last channel is how far away the reflected thing is.
        for (px, z) in image.px.iter_mut().zip(&depth) {
            px[3] = z.min(1e5);
        }
        for line in &self.lines {
            line.draw(&mut image, &camera, &self.lamps, true);
        }
        let cover = Cover::sharp(&depth);
        for batch in &self.batches {
            stroke::draw(&mut image, Some(&cover), &lens, batch.count, &batch.make);
        }
        self.feathers(&mut image, &depth, &lens);
        Mirror::new(image)
    }

    fn feathers(&self, image: &mut Image, depth: &[f32], lens: &Lens) {
        /// This many birds have their own layers at the same time.
        const LAYERS: usize = 64;
        if self.birds.is_empty() {
            return;
        }
        let around = Around::new(&self.sky, &self.lamps);
        let brush = Brush {
            around: &around,
            eye: if lens.mirror {
                self.camera.eye.mirror()
            } else {
                self.camera.eye
            },
            focal: lens.camera.focal,
        };
        let inks = |birds: &[Seen]| -> Vec<Ink> {
            birds
                .par_iter()
                .flat_map_iter(|bird| {
                    let mut inks = Vec::new();
                    brush.body(bird.pose, &mut inks);
                    brush.wings(bird.pose, Part::STILL, &mut inks);
                    inks
                })
                .collect()
        };
        let last = if lens.mirror {
            Last::Distance
        } else {
            Last::Nothing
        };
        let mut birds: Vec<Seen> = self.birds.iter().map(|p| Seen::new(lens, p)).collect();
        birds.sort_by(|a, b| b.away.total_cmp(&a.away));
        let unit = lens.camera.size[1] as f32 / REFERENCE;
        for some in birds.chunk_by(|a, b| a.still(unit) == b.still(unit)) {
            if some[0].still(unit) {
                ink::draw(image, Some(depth), lens, &inks(some), last);
                continue;
            }
            for some in some.chunks(LAYERS) {
                let layers: Vec<_> = some
                    .par_iter()
                    .map(|bird| layer(bird, &brush, depth, lens))
                    .collect();
                for (bird, layer) in some.iter().zip(&layers) {
                    let Some((sight, layer)) = layer else {
                        continue;
                    };
                    image.cover(layer, sight.corner, sight.coarse, |i, covered, old| {
                        let seen = sight.exact || depth[i] >= bird.away;
                        let new = last == Last::Distance && covered > 0.02;
                        seen.then_some(if new { bird.away } else { old })
                    });
                }
            }
        }
    }

    /// Water at the pixel `(x, y)` whose ray `ray` points down.
    fn water(&self, ray: V3, surface: &Surface, mirror: &Mirror, camera: &Camera) -> Px {
        let eye = self.camera.eye;
        let long = ray.length();
        let u = ray * (1.0 / long);
        let far = -eye.y / u.y;
        let at = eye + u * far;
        let across = far / self.camera.focal;
        let spot = surface.at(at.x, at.z, across / (-u.y).sqrt().max(0.05));
        let flat = v3(u.x, 0.0, u.z).normalize();
        let hidden = spot.hidden.sqrt();
        let count = if hidden * 2.0 * self.camera.focal < 0.7 {
            1
        } else {
            SMEAR.len()
        };
        let (mut sum, mut total, mut shine) = ([0.0f32; 4], 0.0, 0.0);
        let here = camera.aim(u).unwrap_or([0.0; 2]);
        let depth = far * u.dot(self.camera.forward);
        // Close to the water a thing and its reflection hang together, however much the
        // waves bend the light from far away.
        let mut bent = None;
        for (step, weight) in &SMEAR[..count] {
            let sx = spot.slope[0] + flat.x * step * hidden;
            let sz = spot.slope[1] + flat.z * step * hidden;
            let n = v3(-sx, 1.0, -sz).normalize();
            let cos = (-u.dot(n)).max(0.0);
            let mut r = u + n * (2.0 * cos);
            r.y = r.y.max(0.003);
            let Some([mx, my]) = camera.aim(r.mirror()) else {
                continue;
            };
            let fresnel = 0.10 + 0.90 * (1.0 - cos).powi(4);
            let (dx, dy) = (mx - here[0], my - here[1]);
            let bent = *bent.get_or_insert_with(|| mirror.meets(here, [dx, dy], depth));
            let light = mirror
                .image
                .sample(here[0] + dx * bent, here[1] + dy * bent);
            sum = add(sum, scale(light, weight * fresnel));
            shine += weight * fresnel;
            total += weight;
        }
        let k = 1.0 / total.max(1e-3);
        let shine = shine * k;
        let mut color: [f32; 3] = std::array::from_fn(|c| {
            sum[c] * k
                + (1.0 - shine) * (self.sky.ambient[c] * 0.035 + self.sky.horizon[c] * 0.05)
                + spot.light[c]
        });
        // Lamps close to the surface light the water from inside.
        for lamp in &self.lamps {
            let to = lamp.at - at;
            let d2 = to.dot(to) + lamp.size * lamp.size;
            let lit = (1.0 - shine) * 0.05 * (to.y.abs() + 0.15) / (d2 * d2.sqrt());
            for (c, water) in [0.45, 0.85, 1.0].into_iter().enumerate() {
                color[c] += lamp.light[c] * lit * water;
            }
        }
        let through = self.haze.through(eye, u, far);
        let [r, g, b] = hazy(color, air(&self.sky, u), through);
        [r, g, b, 0.0]
    }

    /// Mist over the water and the glow of the air around the lamps: light, and how much
    /// of what is behind comes through. In a quarter of the size.
    fn glow(&self, depth: &[f32]) -> Image {
        let [w, h] = self.camera.size;
        let camera = self.camera.resized([w / 4, h / 4]);
        let eye = self.camera.eye;
        let haze = &self.haze;
        let mut image = Image::new(w / 4, h / 4);
        let wind = v3(self.t * 0.011, 0.0, self.t * 0.004);
        image.paint(|x, y| {
            let ray = camera.ray(x, y);
            let long = ray.length();
            let u = ray * (1.0 / long);
            let i = ((y * 4.0) as usize).min(h - 1) * w + ((x * 4.0) as usize).min(w - 1);
            let mut far = (depth[i] * long).min(4000.0);
            if u.y < 0.0 {
                far = far.min(-eye.y / u.y);
            }
            let air = air(&self.sky, u);
            let mut light = [0.0f32; 3];
            let mut left = 1.0f32;
            if haze.mist > 0.0 {
                // The part of the ray inside the layer.
                let top = haze.mist_height;
                let (mut from, mut to) = (0.0, far);
                if u.y.abs() > 1e-4 {
                    let cross = (top - eye.y) / u.y;
                    if eye.y > top {
                        from = if u.y < 0.0 { cross } else { far };
                    } else if u.y > 0.0 {
                        to = to.min(cross);
                    }
                } else if eye.y > top {
                    from = far;
                }
                to = to.min(from + 700.0);
                if to > from {
                    const STEPS: usize = 9;
                    let jitter = crate::math::hash(i as u32 ^ (self.t * 997.0) as u32);
                    for k in 0..STEPS {
                        // Shorter steps close to the eye.
                        let share = |k: f32| (k / STEPS as f32).powf(1.8);
                        let a = lerp(from, to, share(k as f32));
                        let b = lerp(from, to, share(k as f32 + 1.0));
                        let p = eye + u * lerp(a, b, jitter);
                        let height = (p.y / top).clamp(0.0, 1.0);
                        let q = p * (1.0 / 90.0);
                        let puff = SMOKE.at(v3(q.x, q.y * 2.0, q.z) + wind)
                            + 0.5 * SMOKE.at(v3(q.x, q.y * 2.0, q.z) * 3.1 - wind * 1.7);
                        let dense =
                            haze.mist * (1.0 - height).powi(2) * ramp(-0.35, 0.75, puff) * 2.0;
                        let through = (-dense * (b - a)).exp();
                        let caught = left * (1.0 - through);
                        for (c, l) in light.iter_mut().enumerate() {
                            *l += caught * (air[c] * 1.5 + self.sky.ambient[c] * 0.25);
                        }
                        for lamp in &self.lamps {
                            let to = lamp.at - p;
                            let lit = caught * 0.055 * lamp.halo
                                / (to.dot(to) + 1.2 + lamp.size * lamp.size);
                            for c in 0..3 {
                                light[c] += lamp.light[c] * lit;
                            }
                        }
                        left *= through;
                    }
                }
            }
            for lamp in &self.lamps {
                if lamp.halo <= 0.0 {
                    continue;
                }
                let to = lamp.at - eye;
                let along = to.dot(u);
                let off = (to.dot(to) - along * along + lamp.size * lamp.size)
                    .max(1e-4)
                    .sqrt();
                let sum = (((far - along) / off).atan() + (along / off).atan()) / off;
                let near = eye + u * along.clamp(0.0, far);
                let puff = 1.0
                    + 0.55 * SMOKE.at(near * (1.0 / 41.0) + wind * 2.0)
                    + 0.35 * SMOKE.at(near * (1.0 / 13.0) - wind * 3.0);
                let lit = sum * lamp.halo * puff * 0.0055 * left.max(0.4);
                for (l, c) in light.iter_mut().zip(lamp.light) {
                    *l += c * lit;
                }
            }
            [light[0], light[1], light[2], left]
        });
        image.blur(1.0)
    }

    /// The picture as opaque RGBA bytes.
    pub fn render(&self) -> Vec<u8> {
        let camera = self.camera;
        let [w, h] = camera.size;
        let half = camera.resized([w / 2, h / 2]);
        let surface = Surface::new(self.t, self.swell, self.chop, &self.rings);
        let near = self.near();
        let mirror = self.reflection(&near);
        let stones = Stones::new(camera, false, &self.stones);
        let (light, depth) = stones.shade(|hit| self.stone(hit, &near));
        drop(stones);
        let mut image = Image::new(w, h);
        image.paint(|x, y| {
            if light.px[y as usize * w + x as usize][3] >= 1.0 {
                return [0.0; 4];
            }
            let ray = camera.ray(x, y);
            if ray.y < -1e-4 {
                return self.water(ray, &surface, &mirror, &half);
            }
            let d = ray.normalize();
            let [r, g, b, _] = self.sky.look(d);
            let through = self.haze.through(camera.eye, d, 1e5);
            let [r, g, b] = hazy([r, g, b], air(&self.sky, d), through);
            [r, g, b, 0.0]
        });
        self.stars(&mut image, &depth, camera, false);
        self.put(&mut image, &light, &depth, &camera, false);
        let glow = self.glow(&depth);
        image.change(|x, y, p| {
            let g = glow.sample(x * 0.25, y * 0.25);
            [
                p[0] * g[3] + g[0],
                p[1] * g[3] + g[1],
                p[2] * g[3] + g[2],
                0.0,
            ]
        });
        let lens = self.lens(camera, false);
        let mut cover = Cover::sharp(&depth);
        if self.aperture > 0.3 {
            let blur = |x: f32, y: f32| {
                let ray = camera.ray(x, y);
                let water = if ray.y < 0.0 {
                    -camera.eye.y / ray.y
                } else {
                    1e5
                };
                lens.blur(depth[y as usize * w + x as usize].min(water))
            };
            image = post::defocus(&image, blur);
            cover = Cover::soft(&depth, w, blur);
        }
        for line in &self.lines {
            line.draw(&mut image, &camera, &self.lamps, false);
        }
        for batch in &self.batches {
            stroke::draw(&mut image, Some(&cover), &lens, batch.count, &batch.make);
        }
        self.feathers(&mut image, &depth, &lens);
        if self.shafts > 0.0
            && let Some(from) = camera.aim(self.moon_at - camera.eye)
        {
            let quarter = image.half().half();
            let mut bright = quarter;
            bright.change(|_, _, p| {
                let luma = 0.3 * p[0] + 0.6 * p[1] + 0.1 * p[2];
                scale(p, ramp(0.25, 1.6, luma))
            });
            let rays = post::shafts(&bright, [from[0] * 0.25, from[1] * 0.25], 0.82);
            let strength = self.shafts;
            image.change(|x, y, p| add(p, scale(rays.sample(x * 0.25, y * 0.25), strength)));
        }
        let glow = post::bloom(&image);
        post::develop(&image, &glow, &self.finish)
    }
}

/// A bird as the open shutter and the lens see it, `None` if it is not in the picture.
fn layer(bird: &Seen, brush: &Brush, depth: &[f32], lens: &Lens) -> Option<(Sight, Image)> {
    let unit = lens.camera.size[1] as f32 / REFERENCE;
    let passes = bird.passes(unit);
    let sight = Sight::new(&lens.camera, bird, passes)?;
    let [width, height] = sight.camera.size;
    let own = Lens {
        camera: sight.camera,
        // Its blur counts from the height of the picture.
        aperture: lens.aperture * lens.camera.size[1] as f32 / (height * sight.coarse) as f32,
        ..*lens
    };
    let brush = Brush {
        focal: sight.camera.focal,
        ..*brush
    };
    let mut body = Vec::new();
    brush.body(bird.pose, &mut body);
    let mut wings = Vec::new();
    brush.wings(bird.pose, Part::STILL, &mut wings);
    let hidden = sight.exact.then(|| sight.cut(depth, lens.camera.size[0]));
    let parts = bird.parts(&sight);
    let paint = |image: &mut Image, part: Part| {
        let mut inks = body.clone();
        brush.wings_like(&wings, bird.pose, part, &mut inks);
        if bird.comes {
            let way = bird.pose.way;
            for ink in &mut inks {
                *ink = ink.moved(way * (part.middle - 0.5), way * part.long, brush.eye);
            }
        }
        ink::draw(image, hidden.as_deref(), &own, &inks, Last::Cover);
    };
    let mut sum = Image::new(width, height);
    if parts == 1 {
        paint(&mut sum, Part::of(0, 1));
    } else {
        let mut one = Image::new(width, height);
        for i in 0..parts {
            let part = Part::of(i, parts);
            if i > 0 {
                one.reset(width, height);
            }
            paint(&mut one, part);
            sum.blend(&one, part.light());
        }
    }
    if sight.blur * sight.coarse as f32 > 1.2 * unit {
        sum = post::defocus(&sum, |_, _| sight.blur);
    }
    if bird.pose.solid < 1.0 {
        for px in &mut sum.px {
            *px = scale(*px, bird.pose.solid);
        }
    }
    if passes {
        sum = post::smear(sum, sight.way);
    }
    Some((sight, sum))
}

/// Blends two colors.
pub fn tint(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let m = mix([a[0], a[1], a[2], 0.0], [b[0], b[1], b[2], 0.0], t);
    [m[0], m[1], m[2]]
}

/// The light of a lamp that shows `color` at the brightness `power`.
pub fn lamp(at: V3, color: [f32; 3], power: f32, size: f32) -> Lamp {
    Lamp {
        at,
        light: color.map(|c| c * power),
        size,
        halo: 1.0,
    }
}

/// The share of a sphere that a disc of the radius `r` at the distance `d` covers.
pub fn solid(r: f32, d: f32) -> f32 {
    PI * r * r / (d * d).max(r * r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reflection_hangs_below_its_bird() {
        let level = v3(0.0, 1.0, 0.0);
        let lens = |mirror| Lens {
            camera: Camera::look_at(v3(0.0, 1.0, 6.0), level, 900.0, 0.0, [960, 540]),
            focus: 6.0,
            aperture: 0.0,
            haze: 0.0,
            mirror,
        };
        let pose = Pose {
            at: v3(0.0, 2.0, 0.0),
            way: v3(0.0, 0.1, 0.0),
            ..Default::default()
        };
        let [bird, other] = [false, true].map(|mirror| Seen::new(&lens(mirror), &pose));
        assert!(bird.at.y < 270.0 && other.at.y > 270.0);
        // While the bird rises, its reflection sinks.
        assert!(bird.way[1] < 0.0 && other.way[1] > 0.0);
    }

    #[test]
    fn a_bird_that_comes_closer_gets_more_parts() {
        let lens = Lens {
            camera: Camera::look_at(v3(0.0, 1.0, 3.0), V3::UP, 1000.0, 0.0, [1920, 1080]),
            focus: 3.0,
            aperture: 0.0,
            haze: 0.0,
            mirror: false,
        };
        let parts = |way: V3| {
            let pose = Pose {
                at: V3::UP,
                way,
                ..Default::default()
            };
            let seen = Seen::new(&lens, &pose);
            let passes = seen.passes(1.0);
            (
                passes,
                seen.parts(&Sight::new(&lens.camera, &seen, passes).unwrap()),
            )
        };
        assert_eq!(parts(V3::ZERO), (false, 1));
        // One picture is smeared.
        assert_eq!(parts(v3(0.3, 0.0, 0.0)), (true, 1));
        let (passes, many) = parts(v3(0.0, 0.0, 0.6));
        assert!(!passes && many > 4, "{many}");
    }
}
