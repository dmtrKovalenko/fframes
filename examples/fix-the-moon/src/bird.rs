//! A small round bird that glows: a body of overlapping feathers, wings with the joints
//! and the feathers of real ones, and a light in its breast.
//!
//! The bird measures about 1 from the tip of the beak to the end of its body. X points
//! ahead, Y up, Z to its right.

use std::{f32::consts::PI, sync::LazyLock};

use crate::{
    light::{
        camera::Camera,
        ink::{Form, Ink, Line, Vane},
        scene::Lamp,
        sky::Sky,
    },
    math::{Frame3, V3, bell, hash, lerp, noise3, ramp, spread, v3},
};

/// The neck, the middle of the head at rest, and the light.
const NECK: V3 = v3(0.17, 0.07, 0.0);
const HEAD: V3 = v3(0.285, 0.185, 0.0);
const HEART: V3 = v3(0.17, -0.06, 0.0);
/// At rest the head looks down by this much compared to the body, because a sitting bird
/// holds its body up.
const BOW: f32 = 0.72;
/// A bird of this many pixels has fewer but larger feathers.
const TINY: f32 = 45.0;
/// Ten long feathers at the hand and nine at the arm.
const LONG_FEATHERS: usize = 19;

#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub at: V3,
    /// How far it flies past the camera while the shutter is open.
    pub way: V3,
    pub scale: f32,
    pub body: Frame3,
    pub head: Frame3,
    /// How far the neck stretches ahead, 0 sitting, 1 flying.
    pub neck: f32,
    /// When the shutter opens, in the middle of that time, and when it closes.
    pub wings: [Wings; 3],
    /// How wide and how high the tail is.
    pub fan: f32,
    pub tail: f32,
    /// 0 sleek, 1 a ball of fluff.
    pub fluff: f32,
    pub beak: f32,
    pub lid: f32,
    /// 0 tucked in, 1 standing.
    pub legs: f32,
    pub glow: f32,
    /// How much of the bird has unfolded out of its light.
    pub grown: f32,
    /// How much it hides what is behind it. Less than 1 while it fades in.
    pub solid: f32,
    pub plumage: Plumage,
}

/// How both wings are held.
#[derive(Clone, Copy, Debug, Default)]
pub struct Wings {
    /// 0 folded, 1 spread.
    pub open: f32,
    /// The angle of the arm above the shoulder, and that of the hand against the arm.
    pub flap: f32,
    pub bend: f32,
    /// The front edge of the wing turned down.
    pub twist: f32,
    /// The air that bends the feathers, up when positive.
    pub load: f32,
}

/// A part of the time that the shutter is open. All of it is 1.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub middle: f32,
    pub long: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Plumage {
    /// The light of the breast.
    pub breast: [f32; 3],
    pub belly: [f32; 3],
    pub back: [f32; 3],
    /// The light at the tips of the wings and the tail.
    pub tips: [f32; 3],
}

impl Default for Pose {
    fn default() -> Self {
        Self {
            at: V3::ZERO,
            way: V3::ZERO,
            scale: 0.5,
            body: Frame3::IDENTITY,
            head: Frame3::IDENTITY,
            neck: 0.0,
            wings: [Wings::default(); 3],
            fan: 0.0,
            tail: 0.0,
            fluff: 0.4,
            beak: 0.0,
            lid: 0.0,
            legs: 1.0,
            glow: 1.0,
            grown: 1.0,
            solid: 1.0,
            plumage: Plumage::first(),
        }
    }
}

impl Pose {
    /// The wings while the shutter is open, `k` from 0 to 1.
    fn wings(&self, k: f32) -> Wings {
        let [from, middle, to] = self.wings;
        // The parabola through all three.
        let k = 2.0 * k - 1.0;
        let bent = |a: f32, b: f32, c: f32| b + k * 0.5 * (c - a) + k * k * (a.midpoint(c) - b);
        Wings {
            open: bent(from.open, middle.open, to.open).clamp(0.0, 1.0),
            flap: bent(from.flap, middle.flap, to.flap),
            bend: bent(from.bend, middle.bend, to.bend),
            twist: bent(from.twist, middle.twist, to.twist),
            load: bent(from.load, middle.load, to.load),
        }
    }
}

impl Wings {
    /// On the way from these wings to others.
    pub fn toward(&self, o: &Self, k: f32) -> Self {
        Self {
            open: lerp(self.open, o.open, k),
            flap: lerp(self.flap, o.flap, k),
            bend: lerp(self.bend, o.bend, k),
            twist: lerp(self.twist, o.twist, k),
            load: lerp(self.load, o.load, k),
        }
    }
}

impl Part {
    /// Only the moment in the middle.
    pub const STILL: Self = Self {
        middle: 0.5,
        long: 0.0,
    };

    /// Part `i` of `n` equal ones.
    pub fn of(i: usize, n: usize) -> Self {
        Self {
            middle: (i as f32 + 0.5) / n as f32,
            long: 1.0 / n as f32,
        }
    }

    /// Its share of the light. The shutter opens and closes softly.
    pub fn light(&self) -> f32 {
        if self.long >= 1.0 {
            return 1.0;
        }
        2.0 * self.long * (self.middle * PI).sin().powi(2)
    }
}

impl Plumage {
    /// The first bird: a robin with a lantern for a breast.
    pub const fn first() -> Self {
        Self {
            breast: [1.0, 0.30, 0.040],
            belly: [1.0, 0.66, 0.32],
            back: [0.046, 0.088, 0.170],
            tips: [1.0, 0.62, 0.24],
        }
    }
}

/// The light around a bird.
#[derive(Clone, Copy, Debug)]
pub struct Around<'a> {
    pub above: [f32; 3],
    pub below: [f32; 3],
    /// A light from behind that draws the edges, and where it comes from.
    pub rim: [f32; 3],
    pub from: V3,
    pub lamps: &'a [Lamp],
}

impl<'a> Around<'a> {
    pub fn new(sky: &Sky, lamps: &'a [Lamp]) -> Self {
        Self {
            above: std::array::from_fn(|i| sky.ambient[i] * 5.0 + sky.key[i] * 0.55),
            below: std::array::from_fn(|i| sky.ambient[i] * 1.5 + sky.horizon[i]),
            rim: std::array::from_fn(|i| sky.glow[i] * 2.6 + sky.moon[i] * 2.0 + sky.key[i] * 0.4),
            from: v3(0.25, 0.55, -1.0).normalize(),
            lamps,
        }
    }
}

// ---- the coat, made once -------------------------------------------------------------

/// A small feather of the body at rest.
pub struct Down {
    /// Relative to the middle of the body, along its axes.
    root: V3,
    normal: V3,
    comb: V3,
    /// Relative to the middle of the head, along the axes of the head.
    head_root: V3,
    head_normal: V3,
    head_comb: V3,
    /// 1 where it moves with the head.
    head: f32,
    length: f32,
    width: f32,
    breast: f32,
    belly: f32,
    seed: u32,
}

fn soft_min(a: f32, b: f32, k: f32) -> f32 {
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}

fn egg(p: V3, center: V3, r: V3) -> f32 {
    let q = p - center;
    let k = v3(q.x / r.x, q.y / r.y, q.z / r.z).length();
    let g = v3(q.x / (r.x * r.x), q.y / (r.y * r.y), q.z / (r.z * r.z)).length();
    k * (k - 1.0) / g.max(1e-4)
}

/// The distance to the skin of the bird at rest.
fn skin(p: V3) -> f32 {
    let body = egg(p, v3(-0.03, 0.0, 0.0), v3(0.32, 0.240, 0.232));
    let breast = egg(p, v3(0.12, -0.040, 0.0), v3(0.222, 0.232, 0.230));
    let rump = egg(p, v3(-0.29, 0.045, 0.0), v3(0.19, 0.105, 0.115));
    let head = egg(p, HEAD, v3(0.192, 0.184, 0.180));
    let trunk = soft_min(soft_min(body, breast, 0.10), rump, 0.14);
    soft_min(trunk, head, 0.17)
}

fn skin_normal(p: V3) -> V3 {
    let e = 0.004;
    v3(
        skin(p + v3(e, 0.0, 0.0)) - skin(p - v3(e, 0.0, 0.0)),
        skin(p + v3(0.0, e, 0.0)) - skin(p - v3(0.0, e, 0.0)),
        skin(p + v3(0.0, 0.0, e)) - skin(p - v3(0.0, 0.0, e)),
    )
    .normalize()
}

/// The axes of the head at rest, along those of the body.
fn head_axes() -> Frame3 {
    Frame3::facing(
        v3(BOW.cos(), -BOW.sin(), 0.0),
        v3(BOW.sin(), BOW.cos(), 0.0),
    )
}

/// Where the eye sits in the head, `side` is 1 on the right.
fn eye_at(side: f32) -> V3 {
    v3(0.082, 0.026, 0.150 * side)
}

const BEAK: V3 = v3(0.170, -0.018, 0.0);

pub static COAT: LazyLock<Vec<Down>> = LazyLock::new(|| {
    let axes = head_axes();
    let mut coat: Vec<Down> = Vec::new();
    let (mut id, wanted) = (0u32, 9500);
    // Feathers keep a distance from each other, so that no spot is bald and none is a tuft.
    let cell = 0.016;
    let mut grid = std::collections::HashMap::<(i32, i32, i32), Vec<usize>>::new();
    while coat.len() < wanted && id < 900_000 {
        id += 1;
        let mut p = v3(
            lerp(-0.52, 0.52, hash(id)),
            lerp(-0.30, 0.44, hash(id ^ 0x1111)),
            lerp(-0.27, 0.27, hash(id ^ 0x2222)),
        );
        for _ in 0..6 {
            p = p - skin_normal(p) * skin(p);
        }
        if skin(p).abs() > 0.003 {
            continue;
        }
        let normal = skin_normal(p);
        let q = axes.into_local(p - HEAD);
        let head =
            ramp(0.31, 0.19, q.length()) * ramp(0.06, 0.20, (p - NECK).dot(v3(0.7, 0.71, 0.0)));
        let room = lerp(0.0148, 0.0104, head);
        let key = |p: V3| {
            (
                (p.x / cell).floor() as i32,
                (p.y / cell).floor() as i32,
                (p.z / cell).floor() as i32,
            )
        };
        let (kx, ky, kz) = key(p);
        let crowded = (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                (-1..=1).any(|dz| {
                    grid.get(&(kx + dx, ky + dy, kz + dz)).is_some_and(|list| {
                        list.iter().any(|i| (coat[*i].root - p).length() < room)
                    })
                })
            })
        });
        if crowded {
            continue;
        }
        // Nothing grows on the beak and in the eyes.
        let eye = (q - eye_at(q.z.signum())).length();
        let beak = (q - BEAK).length();
        if eye < 0.036 || beak < 0.017 {
            continue;
        }
        // Combed away from the beak and along the body, a little down at the sides.
        let from_beak = p - (HEAD + axes.out(BEAK));
        let back = v3(-1.0, -0.10 - 0.25 * ramp(0.0, 0.2, p.z.abs()), 0.0);
        let mut comb = from_beak
            .normalize()
            .lerp(back.normalize(), ramp(0.12, 0.50, from_beak.length()));
        if eye < 0.10 {
            // Around the eye.
            let away = axes.out(q - eye_at(q.z.signum())).normalize();
            comb = comb.lerp(away, ramp(0.10, 0.04, eye) * 0.7);
        }
        let comb = (comb - normal * comb.dot(normal)).normalize();
        let wobble = noise3(p * 9.0, 0, 3) * 0.045 + noise3(p * 23.0, 0, 4) * 0.02;
        // The orange mask of a robin: face, throat and breast.
        let mask = ramp(
            0.10,
            0.045,
            q.y + wobble - 0.5 * ramp(0.02, -0.10, q.x) * 0.2,
        ) * ramp(-0.075, -0.02, q.x + wobble);
        let bib = ramp(
            -0.10,
            0.02,
            p.x + wobble * 1.4 - 0.30 * (p.y + 0.05).max(0.0),
        ) * ramp(0.115, 0.045, p.y + wobble);
        let breast = lerp(
            bib,
            mask.max(bib * ramp(0.02, -0.04, q.y)),
            ramp(0.3, 0.8, head),
        );
        let belly = ramp(0.04, -0.06, p.y + wobble + 0.10 * ramp(-0.15, -0.45, p.x));
        let size = lerp(1.0, 0.46, head) * lerp(1.0, 0.55, ramp(0.15, 0.03, beak));
        let size = size * lerp(1.0, 0.45, ramp(0.085, 0.045, eye));
        grid.entry((kx, ky, kz)).or_default().push(coat.len());
        coat.push(Down {
            root: p,
            normal,
            comb,
            head_root: q,
            head_normal: axes.into_local(normal),
            head_comb: axes.into_local(comb),
            head,
            length: size * (0.098 + 0.04 * hash(id ^ 5)),
            width: size * 0.027,
            breast: breast.clamp(0.0, 1.0),
            belly,
            seed: id,
        });
    }
    coat
});

// ---- one bird ------------------------------------------------------------------------

/// The joints of one wing in the world.
struct Arm {
    shoulder: V3,
    elbow: V3,
    wrist: V3,
    tip: V3,
    /// Out of the upper side, at the arm and at the hand.
    flat: [V3; 2],
    /// Where all feathers point when the wing is folded.
    back: V3,
}

impl Arm {
    fn new(p: &Pose, wings: &Wings, side: f32) -> Self {
        let o = wings.open;
        // Directions along the axes of the body, folded and spread.
        let blend = |folded: V3, spread: V3| folded.lerp(spread, o).normalize();
        let flap = |d: V3, angle: f32| d.turn(v3(1.0, 0.0, 0.0), -angle);
        let up = wings.flap * o;
        let hand_up = up + wings.bend * o;
        let twist = |n: V3, angle: f32| n.turn(v3(0.0, 0.0, 1.0), -angle);
        let shoulder = v3(0.135, lerp(0.085, 0.115, o), lerp(0.180, 0.155, o));
        let upper = flap(blend(v3(-0.86, -0.30, 0.22), v3(-0.42, 0.05, 0.90)), up);
        let fore = flap(blend(v3(0.92, 0.02, 0.10), v3(0.36, 0.0, 0.93)), up);
        let hand = flap(
            blend(v3(-0.96, -0.34, -0.02), v3(-0.10, 0.0, 0.995)),
            hand_up,
        );
        let elbow = shoulder + upper * 0.155;
        let wrist = elbow + fore * lerp(0.155, 0.215, o);
        let tip = wrist + hand * lerp(0.16, 0.20, o);
        let folded = v3(0.0, 0.30, 0.95).normalize();
        let flat_arm = twist(flap(blend(folded, V3::UP), up), wings.twist * 0.5 * o);
        let flat_hand = twist(flap(blend(folded, V3::UP), hand_up), wings.twist * o);
        let world = |d: V3| p.body.out(v3(d.x, d.y, d.z * side));
        let place = |d: V3| p.at + world(d) * p.scale;
        Self {
            shoulder: place(shoulder),
            elbow: place(elbow),
            wrist: place(wrist),
            tip: place(tip),
            flat: [world(flat_arm), world(flat_hand)],
            back: world(blend(v3(-0.985, -0.17, -0.02), v3(-1.0, 0.0, 0.0))),
        }
    }

    /// About where the longest feather ends.
    fn end(&self) -> V3 {
        self.tip + (self.tip - self.wrist) * 2.4
    }
}

struct Painter<'a> {
    pose: &'a Pose,
    part: Part,
    wings: Wings,
    /// Without this the feathers of the wings stay black.
    lit: bool,
    around: &'a Around<'a>,
    heart: V3,
    /// Seen from here.
    eye: V3,
    /// The size of a pixel at the bird, in meters.
    unit: f32,
}

impl Painter<'_> {
    /// The light that falls on a spot that looks to `normal`.
    /// `thin` is how much of the light from behind comes through.
    fn light(&self, at: V3, normal: V3, thin: f32) -> [f32; 3] {
        let up = 0.5 + 0.5 * normal.y;
        let view = (self.eye - at).normalize();
        let edge = (1.0 - view.dot(normal).abs()).powi(3).max(thin);
        let back = (normal.dot(self.around.from) * 0.7 + 0.3).max(0.0) * (0.10 + 3.6 * edge);
        let mut light: [f32; 3] = std::array::from_fn(|i| {
            lerp(self.around.below[i], self.around.above[i], up) + self.around.rim[i] * back
        });
        for lamp in self.around.lamps {
            let to = lamp.at - at;
            let d2 = to.dot(to);
            // Its own light comes from inside, see `lantern`.
            if d2 > 900.0 || (lamp.at - self.heart).length() < 0.3 * self.pose.scale {
                continue;
            }
            let lit =
                (normal.dot(to) / d2.sqrt() * 0.75 + 0.25).max(0.0) / (d2 + lamp.size * lamp.size);
            for (l, c) in light.iter_mut().zip(lamp.light) {
                *l += c * lit;
            }
        }
        light
    }

    /// How much of the bird has grown at this distance from its heart.
    fn grown(&self, at: V3) -> f32 {
        let far = (at - self.heart).length() / self.pose.scale;
        ramp(0.0, 0.30, self.pose.grown * 1.75 - far)
    }

    /// The light of the breast on a feather of the wing.
    fn lantern(&self, at: V3, normal: V3) -> f32 {
        let to = self.heart - at;
        let far = to.length() / self.pose.scale;
        let facing = (normal.dot(to.normalize()) * 0.7 + 0.3).max(0.05);
        self.pose.glow * facing * 0.16 / (far * far + 0.06)
    }

    fn coat(&self, out: &mut Vec<Ink>) {
        let p = self.pose;
        let neck = p.neck * -0.55;
        let head_at = p.at
            + p.body
                .out(NECK + (HEAD - NECK).turn(v3(0.0, 0.0, 1.0), neck))
                * p.scale;
        // Far away one feather stands for several.
        let skip = match p.scale / self.unit {
            s if s > 260.0 => 1,
            s if s > 130.0 => 2,
            s if s > 60.0 => 4,
            s if s > TINY => 8,
            _ => 14,
        };
        // Nothing shines through the bird from the other side.
        let c = &p.plumage;
        let full = ramp(0.75, 1.0, p.grown);
        if full > 0.0 {
            for (at, size) in [
                (p.at + p.body.out(v3(0.10, -0.03, 0.0)) * p.scale, 0.185),
                (p.at + p.body.out(v3(-0.10, 0.0, 0.0)) * p.scale, 0.175),
                (head_at, 0.142),
                (
                    head_at + p.head.out(v3(0.092, -0.012, 0.0)) * p.scale,
                    0.082,
                ),
            ] {
                let color = [
                    c.breast[0] * 0.30,
                    c.breast[1] * 0.30,
                    c.breast[2] * 0.30,
                    full,
                ];
                out.push(Ink::Line(Line {
                    a: at,
                    b: at,
                    radius: [size * p.scale; 2],
                    color: [color.map(|v| v * p.glow.max(0.2)); 2]
                        .map(|c| [c[0], c[1], c[2], full]),
                    form: Form::Hair,
                    soft: 0.0,
                }));
            }
        }
        for d in COAT.iter().step_by(skip) {
            let wide = (skip as f32).sqrt();
            let body = p.at + p.body.out(d.root) * p.scale;
            let head = head_at + p.head.out(d.head_root) * p.scale;
            let root = body.lerp(head, d.head);
            let normal = p
                .body
                .out(d.normal)
                .lerp(p.head.out(d.head_normal), d.head)
                .normalize();
            let grown = self.grown(root);
            // The far side of the bird is not seen.
            let away = (root - self.eye).normalize().dot(normal) > 0.45;
            if grown <= 0.01 || (away && p.grown >= 1.0) {
                continue;
            }
            let comb = p
                .body
                .out(d.comb)
                .lerp(p.head.out(d.head_comb), d.head)
                .normalize();
            let sway = 0.10 * bell(d.seed ^ 0x99);
            let lift = lerp(0.10, 0.62, p.fluff)
                * (0.75 + 0.5 * hash(d.seed ^ 0x31))
                * lerp(1.0, 0.75, d.head);
            let side = normal.cross(comb);
            let along = (comb * lift.cos() + normal * lift.sin() + side * sway).normalize();
            let flat = (normal * lift.cos() - comb * lift.sin()).normalize();
            let length = d.length * p.scale * grown * lerp(0.95, 1.18, p.fluff) * wide.sqrt();
            let lit = self.light(root + normal * (0.02 * p.scale), normal, 0.0);
            let far = (d.root - HEART).length();
            // The light inside shines through the breast and fades to the edges of the bib.
            let core = (-(far / 0.215).powi(2)).exp();
            let view = (self.eye - root).normalize();
            let facing = normal.dot(view).max(0.0);
            // The light comes from inside: strongest where the coat is seen from the front.
            let inside = lerp(0.45, 1.25, facing.powf(1.5));
            let shine = p.glow * d.breast * (0.12 + 1.25 * core * inside) + (1.0 - grown) * 2.5;
            let through = p.glow * d.belly * (1.0 - d.breast) * (0.015 + 0.55 * core);
            let albedo: [f32; 3] = std::array::from_fn(|i| {
                let under = lerp(c.back[i], 0.30 + 0.10 * c.belly[i], d.belly);
                lerp(under, c.breast[i] * 0.60, d.breast)
            });
            // Every feather has its own tone. The light leaks out between them, so that
            // they are bright at the root and deep in color at the tip.
            let own = 1.0 + 0.30 * spread(d.seed ^ 0x61);
            let mix = |glow: f32, white: f32, own: f32| -> [f32; 3] {
                std::array::from_fn(|i| {
                    let hot = lerp(c.breast[i], c.belly[i], white);
                    (albedo[i] * lit[i] + c.belly[i] * through) * own + hot * shine * glow
                })
            };
            let tip = mix(0.62 * own, 0.0, 1.25 * own);
            out.push(Ink::Vane(Vane {
                root,
                along,
                across: flat.cross(along).normalize(),
                length,
                curl: normal * (-0.32 * lift) + v3(0.0, -0.05, 0.0),
                widths: [d.width * p.scale * grown * wide; 2],
                tones: [
                    mix(1.9, 0.55 * core, 0.35),
                    mix(1.0 * own, 0.22 * core, 0.80 * own),
                    tip,
                ],
                rim: tip.map(|c| c * 0.22),
                shaft: tip.map(|c| c * 0.10),
                alpha: 0.96 * grown,
                barbs: 26.0,
                loose: lerp(0.55, 1.0, p.fluff),
                round: 0.8,
                seed: d.seed,
                over: 0.0,
                soft: 0.0,
            }));
        }
    }

    fn face(&self, out: &mut Vec<Ink>) {
        let p = self.pose;
        let grown = ramp(0.62, 0.9, p.grown);
        if grown <= 0.0 {
            return;
        }
        let neck = p.neck * -0.55;
        let head_at = p.at
            + p.body
                .out(NECK + (HEAD - NECK).turn(v3(0.0, 0.0, 1.0), neck))
                * p.scale;
        let at = |q: V3| head_at + p.head.out(q) * p.scale;
        let lit = self.light(at(BEAK), p.head.y, 0.0);
        let horn: [f32; 4] = {
            let c: [f32; 3] = std::array::from_fn(|i| {
                [0.46, 0.36, 0.25][i] * lit[i] + p.plumage.belly[i] * 0.17 * p.glow
            });
            [c[0], c[1], c[2], grown]
        };
        // Two halves that open. The upper one is longer and bends down at its end.
        let gape = p.beak * 0.62;
        let base = BEAK + v3(0.016, 0.0, 0.0);
        let rod = |a, b, ra: f32, rb: f32, c| {
            Ink::Line(Line {
                a: at(a),
                b: at(b),
                radius: [ra * p.scale, rb * p.scale],
                color: [c, c],
                form: Form::Rod,
                soft: 0.0,
            })
        };
        let upper = v3(1.0, 0.0, 0.0).turn(v3(0.0, 0.0, 1.0), gape * 0.4 - 0.05);
        let lower = v3(1.0, 0.0, 0.0).turn(v3(0.0, 0.0, 1.0), -gape * 0.8 - 0.10);
        let bridge = base + upper * 0.080 + v3(0.0, 0.004, 0.0);
        out.push(rod(
            base + v3(0.0, -0.012, 0.0),
            base + lower * 0.106,
            0.021,
            0.004,
            horn.map(|c| c * 0.8),
        ));
        out.push(rod(base + v3(0.0, 0.006, 0.0), bridge, 0.028, 0.015, horn));
        out.push(rod(
            bridge,
            base + upper * 0.136 + v3(0.0, -0.008, 0.0),
            0.015,
            0.003,
            horn,
        ));
        if p.beak > 0.15 {
            // Light in the open throat.
            let c = p.plumage.belly.map(|c| c * 5.0 * p.beak);
            out.push(Ink::Line(Line {
                a: at(base + v3(0.018, -0.004, 0.0)),
                b: at(base + v3(0.072, -0.008, 0.0)),
                radius: [0.022 * p.scale, 0.012 * p.beak * p.scale],
                color: [[c[0], c[1], c[2], 1.0]; 2],
                form: Form::Hair,
                soft: 0.0,
            }));
        }
        for side in [-1.0, 1.0] {
            let center = at(eye_at(side));
            let out_of = p.head.out(v3(0.30, 0.10, side)).normalize();
            let view = (self.eye - center).normalize();
            let facing = out_of.dot(view);
            if facing < -0.05 {
                continue;
            }
            // Sits in the feathers, seen flatter from the front.
            let center = center + view * (0.044 * p.scale);
            let around = self.light(center, out_of, 0.0);
            let skin = std::array::from_fn(|i| {
                if i == 3 {
                    grown
                } else {
                    p.plumage.breast[i] * (0.26 * p.glow + around[i] * 0.7)
                }
            });
            let mirror: [f32; 4] = std::array::from_fn(|i| {
                if i == 3 {
                    grown
                } else {
                    self.around.above[i] * 6.0 + p.plumage.belly[i] * 0.9 * p.glow + 0.18
                }
            });
            let top = p.head.y;
            // The direction of the top of the head on the screen.
            let right = view.cross(V3::UP).normalize() * -1.0;
            let screen_up = right.cross(view) * -1.0;
            let mut up = [top.dot(right), top.dot(screen_up)];
            let long = up[0].hypot(up[1]).max(1e-3);
            up = [up[0] / long, -up[1] / long];
            let radius = 0.0385 * p.scale * ramp(-0.05, 0.35, facing).sqrt();
            // A thin ring of pale skin.
            out.push(Ink::Line(Line {
                a: center - view * (0.002 * p.scale),
                b: center - view * (0.002 * p.scale),
                radius: [radius * 1.18; 2],
                color: [skin; 2],
                form: Form::Hair,
                soft: 0.0,
            }));
            out.push(Ink::Line(Line {
                a: center,
                b: center,
                radius: [radius; 2],
                color: [skin, mirror],
                form: Form::Eye { lid: p.lid, up },
                soft: 0.0,
            }));
        }
    }

    /// Where a feather of the folded wing starts and points. `k` runs from the back of the
    /// bird down to the front edge of the wing, `row` 0 for the long feathers, then the
    /// rows of short ones that cover them.
    fn folded(&self, side: f32, k: f32, row: f32) -> (V3, V3, V3) {
        let p = self.pose;
        // Around the side of the body, from the back down to the flank.
        let angle = lerp(1.02, 0.02, k.powf(0.85));
        let ahead = lerp(-0.03, 0.02, k) + 0.042 * row;
        // At the shoulder they lie under the feathers of the breast.
        let out = 0.012 + 0.020 * (1.0 - k) - 0.036 * ramp(1.6, 3.2, row);
        let round = |x: f32, angle: f32, out: f32| {
            let shrink = (1.0 - ((x + 0.03) / 0.44).powi(2)).max(0.05).sqrt();
            v3(
                x,
                0.012 + angle.sin() * (0.235 * shrink + out),
                angle.cos() * (0.232 * shrink + out),
            )
        };
        let root = round(ahead, angle, out);
        // They meet near the root of the tail.
        let end = round(ahead - 0.36, lerp(0.92, 0.42, k), out + 0.012);
        let world = |d: V3| p.body.out(v3(d.x, d.y, d.z * side));
        let flat = v3(0.0, angle.sin(), angle.cos());
        (
            p.at + world(root) * p.scale,
            world((end - root).normalize()),
            world(flat),
        )
    }

    /// The light on a feather of the wing or the tail, at its root, middle and tip.
    fn tones(&self, vane: &Vane, flat: V3, under: f32) -> [[f32; 3]; 3] {
        if !self.lit {
            return [[0.0; 3]; 3];
        }
        let c = &self.pose.plumage;
        [0.12, 0.5, 0.95].map(|s| {
            let at = vane.point(s);
            // The side that the camera sees.
            let above = flat.dot(self.eye - at) > 0.0;
            let seen = if above { flat } else { flat * -1.0 };
            let lit = self.light(at, seen, 0.0);
            // A little of the light from the other side comes through.
            let behind = self
                .light(at, seen * -1.0, 1.0)
                .map(|c| c * lerp(0.02, 0.5, self.wings.open));
            let warm = (self.lantern(at, seen) + 0.35 * self.lantern(at, seen * -1.0))
                * lerp(0.12, 1.0, self.wings.open);
            let below = if above { 0.0 } else { under };
            std::array::from_fn(|i| {
                let albedo = c.back[i] * lerp(1.0, 0.85, below) + 0.028 * c.belly[i] * below;
                albedo * (lit[i] + behind[i]) + c.breast[i] * warm * lerp(0.05, 0.32, below)
            })
        })
    }

    /// The way of a wing across the view during this part of the time, for every meter from
    /// the shoulder. This much softer, the feathers of all parts add up without stripes.
    fn swing(&self, side: f32) -> f32 {
        if self.part.long <= 0.0 {
            return 0.0;
        }
        let half = 0.5 * self.part.long;
        let [from, to] = [-half, half].map(|k| {
            let wings = self.pose.wings(self.part.middle + k);
            Arm::new(self.pose, &wings, side)
        });
        let view = (self.eye - from.shoulder).normalize();
        let way = to.end() - from.end();
        let across = way - view * way.dot(view);
        across.length() / (from.end() - from.shoulder).length()
    }

    fn wing(&self, side: f32, out: &mut Vec<Ink>) {
        let p = self.pose;
        let c = &p.plumage;
        let o = self.wings.open;
        let s = p.scale;
        let arm = Arm::new(p, &self.wings, side);
        let swing = self.swing(side);
        // It turns around the shoulder.
        let soft = |at: V3| swing * (at - arm.shoulder).length();
        let detail = s / self.unit;
        let spine = |k: f32| {
            // From the elbow over the wrist to the end of the hand.
            if k < 0.5 {
                arm.elbow.lerp(arm.wrist, k * 2.0)
            } else {
                arm.wrist.lerp(arm.tip, k * 2.0 - 1.0)
            }
        };
        let flat_at = |k: f32| {
            arm.flat[0]
                .lerp(arm.flat[1], ramp(0.35, 0.75, k))
                .normalize()
        };
        let hand = (arm.tip - arm.wrist).normalize();
        // The rows cover each other: from above the upper ones, from below the lower ones.
        let over = |at: V3, flat: V3, layer: f32| {
            let facing = flat.dot((self.eye - at).normalize());
            layer * facing.clamp(-0.5, 0.5) * 0.034 * s * lerp(0.45, 1.0, o) + 0.012 * s * (1.0 - o)
        };
        let left = usize::from(side > 0.0);
        for i in 0..LONG_FEATHERS {
            let k = i as f32 / (LONG_FEATHERS - 1) as f32;
            // Folded they lie in a stack, spread they form a fan.
            let fan = ramp(0.40, 1.0, k);
            let outward = arm.back.lerp(hand, fan.powf(1.10) * 0.90).normalize();
            let (r, a, n) = self.folded(side, k, 0.0);
            let flat = n.lerp(flat_at(k), o).normalize();
            let root = r.lerp(spine(lerp(0.04, 1.0, k)), o);
            let along = a.lerp(outward, o).normalize();
            let along = (along - flat * along.dot(flat)).normalize();
            let length = {
                let spread =
                    lerp(0.36, 0.60, ramp(0.25, 0.86, k)) * (1.0 - 0.12 * ramp(0.84, 1.0, k));
                let folded = lerp(0.30, 0.52, ramp(0.10, 0.75, k));
                lerp(folded, spread, o) * s
            };
            let grown = self.grown(root + along * (length * 0.5));
            if grown <= 0.01 {
                continue;
            }
            let wide = lerp(0.060, 0.066, k) * s * lerp(0.62, 1.0, o) * grown;
            // The front vane of the outer feathers is narrow.
            let (front, rear) = (wide * lerp(0.85, 0.40, fan), wide * lerp(1.0, 1.20, fan));
            let mut widths = [front, rear];
            widths.rotate_right(left);
            let mut vane = Vane {
                root: root + flat * ((LONG_FEATHERS - i) as f32 * 0.0014 * s),
                along,
                across: flat.cross(along).normalize(),
                length: length * grown,
                curl: arm.back * (0.13 * fan * o)
                    + flat * (self.wings.load * (0.06 + 0.24 * k) * o - 0.05 * (1.0 - o)),
                widths,
                tones: [[0.0; 3]; 3],
                rim: c.tips.map(|c| c * p.glow * lerp(0.06, 0.20 + 0.20 * k, o)),
                shaft: c.tips.map(|c| c * p.glow * lerp(0.05, 0.55, o)),
                alpha: grown,
                barbs: 74.0,
                loose: 0.14,
                round: lerp(0.40, 0.55, fan * o),
                seed: 4000 + i as u32 + left as u32 * 100,
                over: over(root, flat, 0.9 - 0.9 * k),
                soft: soft(root + along * (length * 0.9)),
            };
            vane.tones = self.tones(&vane, flat, 1.0);
            out.push(Ink::Vane(vane));
        }
        // Three rows that cover the roots of the long ones, above and below.
        let skip = if detail > TINY { 1 } else { 2 };
        let rows = [
            (17usize, 0.40, 0.038, 0.030),
            (18, 0.25, 0.032, 0.050),
            (22, 0.160, 0.027, 0.066),
        ];
        for (row, (count, share, wide, reach)) in rows.into_iter().enumerate() {
            for face in [1.0f32, -1.0] {
                if face < 0.0 && o < 0.3 {
                    continue;
                }
                for i in (0..count).step_by(skip) {
                    let k = i as f32 / (count - 1) as f32;
                    let fan = ramp(0.45, 1.0, k);
                    let (r, a, n) = self.folded(side, k, 1.0 + row as f32);
                    let normal = n.lerp(flat_at(k), o).normalize() * face;
                    let open = spine(lerp(0.0, 0.98, k)) - arm.back * (reach * 0.35 * s)
                        + normal * ((0.008 + 0.006 * row as f32) * s);
                    let root = r.lerp(open, o);
                    let along = arm.back.lerp(hand, fan * 0.72).normalize();
                    let along = a.lerp(along, o).normalize() + normal * 0.06;
                    let long = lerp(0.40, 0.56, k) * share * s * lerp(1.05, 1.0, o);
                    let grown = self.grown(root);
                    if grown <= 0.01 {
                        continue;
                    }
                    let glow = lerp([0.10, 0.05, 0.03][row], 0.08, o) * p.glow;
                    let mut vane = Vane {
                        root,
                        along: along.normalize(),
                        across: normal.cross(along).normalize(),
                        length: long * grown,
                        curl: normal * -0.10,
                        widths: [wide * skip as f32 * s * grown; 2],
                        tones: [[0.0; 3]; 3],
                        rim: c.tips.map(|c| c * glow),
                        shaft: c.tips.map(|c| c * glow * 0.6),
                        alpha: grown,
                        barbs: 40.0,
                        loose: 0.30,
                        round: 0.65,
                        seed: 5000 + (row * 200 + i) as u32 + if face > 0.0 { 0 } else { 100 },
                        over: over(root, normal, 1.8 + row as f32 - 0.5 * k),
                        soft: soft(root + along * (long * 0.9)),
                    };
                    let own = 1.0 + 0.22 * spread(vane.seed);
                    vane.tones = self.tones(&vane, normal * face, 1.0);
                    for (tone, k) in vane.tones.iter_mut().zip([0.55, 0.9, 1.35]) {
                        *tone = tone.map(|c| c * k * own);
                    }
                    out.push(Ink::Vane(vane));
                }
            }
        }
        // Small feathers over the bones, the front edge of the wing.
        let small = match detail {
            d if d > 90.0 => 210,
            d if d > TINY => 50,
            _ => 24,
        };
        for i in 0..small {
            let id = 7000 + i as u32;
            let k = hash(id);
            let t = hash(id ^ 0x4444);
            let bone = if t < 0.32 {
                arm.shoulder.lerp(arm.elbow, k)
            } else {
                spine(k)
            };
            let turn = hash(id ^ 0x5555) * std::f32::consts::TAU;
            let flat = flat_at(if t < 0.32 { 0.0 } else { k });
            let normal = (flat * turn.sin() - arm.back * (turn.cos() * 0.8 + 0.2)).normalize();
            let root = bone + normal * (0.022 * s);
            let along = (arm.back + (hand - arm.back) * (0.45 * o * k) + normal * 0.12).normalize();
            // Folded they lie on the shoulder, over the rows.
            let (r, a, n) = self.folded(side, lerp(0.14, 0.86, k), 2.2 + 1.0 * t);
            let root = r.lerp(root, o);
            let along = (a + n * 0.08).lerp(along, o).normalize();
            let normal = n.lerp(normal, o).normalize();
            let grown = self.grown(root);
            if grown <= 0.01 {
                continue;
            }
            let mut vane = Vane {
                root,
                along,
                across: normal.cross(along).normalize(),
                length: 0.092 * s * grown,
                curl: normal * -0.2,
                widths: [0.024 * s * grown; 2],
                tones: [[0.0; 3]; 3],
                rim: c.tips.map(|c| c * p.glow * 0.02),
                shaft: [0.0; 3],
                alpha: grown,
                barbs: 24.0,
                loose: 0.55,
                round: 0.8,
                seed: id,
                over: over(root, normal, 5.0 + 0.5 * t),
                soft: soft(root),
            };
            let own = 1.0 + 0.25 * spread(id ^ 0x71);
            vane.tones = self.tones(&vane, normal, 0.0);
            for (tone, k) in vane.tones.iter_mut().zip([0.55, 0.9, 1.35]) {
                *tone = tone.map(|c| c * k * own);
            }
            out.push(Ink::Vane(vane));
        }
    }

    fn tail(&self, out: &mut Vec<Ink>) {
        let p = self.pose;
        let s = p.scale;
        let c = &p.plumage;
        let base = p.at + p.body.out(v3(-0.415, 0.055, 0.0)) * s;
        for i in 0..12 {
            let k = i as f32 / 11.0 * 2.0 - 1.0;
            let turn = k * lerp(0.055, 0.52, p.fan);
            let dir = v3(-1.0, 0.0, 0.0)
                .turn(v3(0.0, 1.0, 0.0), turn)
                .turn(v3(0.0, 0.0, 1.0), -p.tail);
            let along = p.body.out(dir);
            let flat = p
                .body
                .out(v3(0.0, 1.0, 0.0).turn(v3(0.0, 0.0, 1.0), -p.tail) + v3(0.0, 0.0, 0.22 * k))
                .normalize();
            let length = (0.43 - 0.03 * k.abs()) * s;
            let lift = 0.024 * (1.0 - k.abs()) - 0.012;
            let root = base + p.body.out(v3(0.0, lift, 0.028 * k)) * s;
            let grown = self.grown(root + along * (length * 0.6));
            if grown <= 0.01 {
                continue;
            }
            let mut vane = Vane {
                root,
                along,
                across: flat.cross(along).normalize(),
                length: length * grown,
                curl: flat * (-0.05 + self.wings.load * 0.05) + p.body.out(v3(0.0, 0.0, 0.06 * k)),
                widths: [0.032 * s * grown; 2],
                tones: [[0.0; 3]; 3],
                rim: c.tips.map(|c| c * p.glow * 0.10),
                shaft: c.tips.map(|c| c * p.glow * 0.28),
                alpha: grown,
                barbs: 64.0,
                loose: 0.14,
                round: 0.32,
                seed: 9000 + i as u32,
                over: 0.012 * s * (1.0 - k.abs()) * flat.dot(self.eye - root).signum(),
                soft: 0.0,
            };
            vane.tones = self.tones(&vane, flat, 0.4);
            out.push(Ink::Vane(vane));
        }
    }

    fn legs(&self, out: &mut Vec<Ink>) {
        let p = self.pose;
        if p.legs <= 0.02 || p.grown < 0.7 {
            return;
        }
        let s = p.scale;
        let lit = self.light(p.at, v3(0.0, 0.2, 0.0), 0.0);
        let tone: [f32; 4] = std::array::from_fn(|i| {
            if i == 3 {
                1.0
            } else {
                [0.15, 0.085, 0.06][i] * lit[i] + p.plumage.breast[i] * 0.09 * p.glow
            }
        });
        let rod = |a, b, ra: f32, rb: f32| {
            Ink::Line(Line {
                a,
                b,
                radius: [ra * s, rb * s],
                color: [tone; 2],
                form: Form::Rod,
                soft: 0.0,
            })
        };
        // The way ahead on the ground.
        let ahead = v3(p.body.x.x, 0.0, p.body.x.z).normalize();
        let right = v3(-ahead.z, 0.0, ahead.x);
        for side in [-1.0f32, 1.0] {
            let hip = p.at + p.body.out(v3(-0.06, -0.20, 0.085 * side)) * s;
            let ground =
                p.at + right * (0.085 * side * s) + ahead * (0.05 * s) - V3::UP * (STAND * s);
            let tucked = p.at + p.body.out(v3(-0.24, -0.20, 0.07 * side)) * s;
            let foot = tucked.lerp(ground, p.legs);
            let ankle = hip.lerp(foot, 0.42) - ahead * (0.055 * s * p.legs);
            out.push(rod(hip, ankle, 0.017, 0.0095));
            out.push(rod(ankle, foot, 0.0085, 0.0075));
            for (turn, long) in [(-0.45, 0.085), (0.0, 0.10), (0.45, 0.085), (PI, 0.07)] {
                let dir = ahead.turn(V3::UP, turn);
                let dir = dir
                    .lerp(p.body.out(v3(-1.0, -0.3, 0.0)), 1.0 - p.legs)
                    .normalize();
                let knuckle = foot + dir * (long * 0.5 * s) + V3::UP * (0.007 * s);
                out.push(rod(foot, knuckle, 0.0075, 0.007));
                out.push(rod(knuckle, foot + dir * (long * s), 0.007, 0.0035));
            }
        }
    }
}

/// How high the middle of a standing bird is above its feet.
pub const STAND: f32 = 0.36;

/// Paints birds as the camera at `eye` sees them, `focal` is its focal length in pixels.
#[derive(Clone, Copy)]
pub struct Brush<'a> {
    pub around: &'a Around<'a>,
    pub eye: V3,
    pub focal: f32,
}

impl Brush<'_> {
    fn painter<'a>(&'a self, pose: &'a Pose, part: Part) -> Painter<'a> {
        Painter {
            pose,
            part,
            wings: pose.wings(part.middle),
            lit: true,
            around: self.around,
            heart: heart(pose),
            eye: self.eye,
            unit: (pose.at - self.eye).length().max(0.05) / self.focal,
        }
    }

    /// Everything but the wings.
    pub fn body(&self, pose: &Pose, out: &mut Vec<Ink>) {
        let painter = self.painter(pose, Part::STILL);
        painter.tail(out);
        painter.coat(out);
        painter.legs(out);
        painter.face(out);
    }

    /// Both wings during a part of the time that the shutter is open.
    pub fn wings(&self, pose: &Pose, part: Part, out: &mut Vec<Ink>) {
        let painter = self.painter(pose, part);
        painter.wing(-1.0, out);
        painter.wing(1.0, out);
    }

    /// The same wings in another part of this time, still in the light of `like`.
    pub fn wings_like(&self, like: &[Ink], pose: &Pose, part: Part, out: &mut Vec<Ink>) {
        let painter = Painter {
            lit: false,
            ..self.painter(pose, part)
        };
        let from = out.len();
        painter.wing(-1.0, out);
        painter.wing(1.0, out);
        if out.len() - from != like.len() {
            // A wing that opens gets more feathers.
            out.truncate(from);
            self.wings(pose, part, out);
            return;
        }
        for (ink, like) in out[from..].iter_mut().zip(like) {
            if let (Ink::Vane(vane), Ink::Vane(like)) = (ink, like) {
                vane.tones = like.tones;
            }
        }
    }
}

/// How far the wings of a bird swing across the picture while the shutter is open, in pixels.
pub fn sweep(pose: &Pose, camera: &Camera) -> f32 {
    let far = |side: f32| {
        let [a, b, c] = pose.wings.map(|wings| {
            let p = camera.project(Arm::new(pose, &wings, side).end());
            [p.x, p.y]
        });
        let long = |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        long(a, b) + long(b, c)
    };
    far(-1.0).max(far(1.0))
}

/// No feather of a bird is further away from its place than this, times its scale.
pub const REACH: f32 = 1.6;

/// Where the light of the bird is.
pub fn heart(pose: &Pose) -> V3 {
    pose.at + pose.body.out(HEART) * pose.scale
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cast::Fly, stage::night};

    #[test]
    fn the_parts_of_the_time_are_all_of_it() {
        for n in [1, 2, 3, 7, 20, 32] {
            let light: f32 = (0..n).map(|i| Part::of(i, n).light()).sum();
            assert!((light - 1.0).abs() < 1e-4, "{n}: {light}");
        }
    }

    #[test]
    fn no_feather_sticks_out() {
        let around = Around::new(&night(), &[]);
        let eye = v3(0.0, 1.0, 6.0);
        for step in 0..16 {
            let mut pose = Fly {
                beat: step as f32 / 16.0,
                fan: 1.0,
                legs: 1.0,
                ..Default::default()
            }
            .pose();
            pose.fluff = 1.0;
            let mut inks = Vec::new();
            let brush = Brush {
                around: &around,
                eye,
                focal: 1000.0,
            };
            brush.body(&pose, &mut inks);
            brush.wings(&pose, Part::STILL, &mut inks);
            assert!(!inks.is_empty());
            let far = inks
                .iter()
                .flat_map(|ink| match ink {
                    Ink::Line(line) => vec![line.a, line.b],
                    Ink::Vane(vane) => vec![vane.root, vane.point(1.0)],
                })
                .map(|p| (p - pose.at).length() / pose.scale)
                .fold(0.0, f32::max);
            assert!((0.8..REACH - 0.1).contains(&far), "{far}");
        }
    }
}
