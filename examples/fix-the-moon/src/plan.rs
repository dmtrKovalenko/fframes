//! The flight plan: which bird carries which piece, and where every bird and every stone
//! is at any time. Nothing is simulated, so every frame can be painted on its own.

use std::{f32::consts::TAU, ops::Range, sync::LazyLock};

use rayon::prelude::*;

use crate::{
    clock::{ALL_RISE, BURST, CLICK, HUSH, IGNITION, LIFT, LOCKS, STARS, STREAM, TAUT, lock},
    light::{
        stone::Placed,
        volume::SMOKE,
        weather::{galaxy_axis, galaxy_core},
    },
    math::{
        Frame3, V3, bell, direction, flash, glide, hash, lerp, ramp, settle, spread, track, unit,
        v3, wander,
    },
    moon::{MOON, RADIUS},
    stage::{MOON_AT, ROOT, askew, broken, hangs},
    swarm::{SEVEN, TOP, TREE, count, leaf},
};

pub const BIRDS: usize = count(TOP);

// ---- the stones ------------------------------------------------------------------------

/// One stone on its way from the water into the moon.
#[derive(Clone, Copy, Debug)]
pub struct Piece {
    pub stone: usize,
    pub rest: Placed,
    hangs: bool,
    /// It leaves the water, it starts for the moon, it is in its place.
    pub lift: f32,
    go: f32,
    pub lock: f32,
    rise: f32,
}

/// A stone waits this far outside of its gap, and then falls in.
const STAGE: f32 = 24.0;
const APPROACH: f32 = 0.85;

/// The stones in the order of [`broken`]: the largest fallen one is the first.
pub static PIECES: LazyLock<Vec<Piece>> = LazyLock::new(|| {
    let rest = broken(BURST);
    let falls = |p: &Placed| !hangs(p.stone);
    let size = |i: usize| MOON.stones[rest[i].stone].reach;
    let mut order: Vec<usize> = (0..rest.len())
        .filter(|i| falls(&rest[*i]) && rest[*i].stone != 0)
        .collect();
    // The gap closes from the outside in.
    order.sort_by_key(|i| (10 - MOON.stones[rest[*i].stone].ring, *i));
    let all: f32 = order.iter().map(|i| size(*i)).sum();
    let mut locks = vec![0.0; rest.len()];
    let mut sum = 0.0;
    for i in order {
        locks[i] = lock(((sum / all * LOCKS as f32) as usize).min(LOCKS - 1));
        sum += size(i);
    }
    rest.iter()
        .enumerate()
        .map(|(i, rest)| {
            let id = i as u32 * 17 + 3;
            let lift = if i == 0 {
                LIFT
            } else {
                ALL_RISE + 0.1 + 1.3 * hash(id)
            };
            Piece {
                stone: rest.stone,
                rest: *rest,
                hangs: !falls(rest),
                lift,
                go: if i == 0 { 70.6 } else { lift + 1.2 },
                lock: locks[i],
                rise: if i == 0 {
                    40.0
                } else {
                    22.0 + 34.0 * hash(id ^ 1)
                },
            }
        })
        .collect()
});

/// From one direction to the other on the shortest way.
fn slide(a: V3, b: V3, k: f32) -> V3 {
    let cos = a.dot(b).clamp(-1.0, 1.0);
    let side = b - a * cos;
    // Two opposite directions have no shortest way. Any will do.
    let side = if side.length() > 1e-3 {
        side.normalize()
    } else {
        a.side()
    };
    let (s, c) = (cos.acos() * k).sin_cos();
    a * c + side * s
}

/// From `a` to `b` on an arc around the origin, so never through it. If they are opposite
/// to each other, the arc bends to `side`.
fn around(a: V3, b: V3, side: V3, k: f32) -> V3 {
    let (near, far) = (a.length(), b.length());
    let (from, to) = (a * (1.0 / near), b * (1.0 / far));
    let middle = (from + to + side * 0.5).normalize();
    let way = slide(slide(from, middle, k), slide(middle, to, k), k);
    way * lerp(near, far, k)
}

/// The axis and the angle that turn `a` into `b`.
fn turning(a: &Frame3, b: &Frame3) -> (V3, f32) {
    let one = Frame3::IDENTITY;
    let image = |v: V3| b.out(a.into_local(v));
    let (x, y, z) = (image(one.x), image(one.y), image(one.z));
    let angle = ((x.x + y.y + z.z - 1.0) * 0.5).clamp(-1.0, 1.0).acos();
    let odd = v3(y.z - z.y, z.x - x.z, x.y - y.x);
    if odd.length() > 1e-3 {
        return (odd.normalize(), angle);
    }
    // Half a turn, or none at all.
    let even = [x + one.x, y + one.y, z + one.z];
    let long = even
        .into_iter()
        .max_by(|a, b| a.length().total_cmp(&b.length()))
        .unwrap_or(V3::UP);
    (long.normalize(), angle)
}

/// The moon trembles when a piece falls into its place.
fn tremble(t: f32) -> V3 {
    let mut sum = V3::ZERO;
    for i in 0..LOCKS {
        let k = flash(lock(i), 0.09, t);
        if k > 0.01 {
            let swing = ((t - lock(i)) * 46.0).cos();
            sum += direction(i as u32 + 70) * (0.55 * k * swing);
        }
    }
    sum
}

impl Piece {
    /// The direction from the middle of the moon to its place at the moment when it falls in.
    fn outward(&self) -> V3 {
        moon_frame(self.lock).out(MOON.stones[self.stone].center.normalize())
    }

    /// Where it is at `t`. `moon` is how the moon is turned.
    pub fn at(&self, t: f32, moon: &Frame3) -> Placed {
        let center = MOON.stones[self.stone].center;
        if self.stone == 0 {
            // Nobody but the first bird touches the last pebble.
            return if t < CLICK {
                self.rest
            } else {
                Placed {
                    stone: 0,
                    at: MOON_AT + moon.out(center),
                    turned: *moon,
                    ember: 0.6,
                }
            };
        }
        if self.hangs {
            // The shell closes its cracks before the first piece comes.
            let k = glide(72.5, lock(0) - 0.2, t);
            let broken = askew(1.0);
            let loose = broken.into_local(self.rest.at - MOON_AT) - center;
            let turned = Frame3 {
                x: broken.into_local(self.rest.turned.x),
                y: broken.into_local(self.rest.turned.y),
                z: broken.into_local(self.rest.turned.z),
            };
            return Placed {
                stone: self.stone,
                at: MOON_AT + moon.out(center + loose * (1.0 - k)) + tremble(t),
                turned: moon.after(&turned.blend(&Frame3::IDENTITY, k)),
                ember: self.rest.ember,
            };
        }
        if t <= self.lift {
            return self.rest;
        }
        let slot = MOON_AT + moon.out(center);
        if t >= self.lock {
            return Placed {
                stone: self.stone,
                at: slot + tremble(t),
                turned: *moon,
                ember: 0.6 + 2.6 * flash(self.lock, 0.16, t),
            };
        }
        let id = self.stone as u32 * 5;
        let out = moon.out(center.normalize());
        let arrive = self.lock - APPROACH;
        let high = self.rise * glide(self.lift, self.lift + 6.5, t).max(ramp(self.go, arrive, t));
        let sway = wander(t * 0.35, id) * (1.3 * ramp(self.lift + 1.0, self.lift + 4.0, t));
        let go = glide(self.go, arrive, t);
        // The arc itself stands still, although the stone rises and the moon turns.
        let start = self.rest.at + V3::UP * (0.6 * self.rise);
        let left = V3::UP * (high - 0.6 * self.rise) + sway;
        let end = self.outward() * (center.length() + STAGE);
        let turned = slot + out * STAGE - MOON_AT - end;
        let at =
            MOON_AT + around(start - MOON_AT, end, V3::UP, go) + left * (1.0 - go) + turned * go
                - out * (STAGE * unit(arrive, self.lock, t).powf(2.3));
        let rock = 0.05 * ramp(self.lift, self.lift + 1.0, t) * (t * 1.1 + hash(id) * TAU).sin();
        let last = moon_frame(self.lock);
        let (axis, angle) = turning(&self.rest.turned, &last);
        let (small, rest) = turning(&last, moon);
        Placed {
            stone: self.stone,
            at,
            turned: self
                .rest
                .turned
                .turn(direction(id ^ 9), rock * (1.0 - go))
                .turn(axis, angle * go)
                .turn(small, rest * go),
            ember: lerp(self.rest.ember, 0.6, go),
        }
    }
}

/// The place of the last pebble in [`PIECES`].
pub static PEBBLE: LazyLock<usize> =
    LazyLock::new(|| PIECES.iter().position(|p| p.stone == 0).unwrap_or(0));

/// How many of the pieces are in their places.
pub fn placed(t: f32) -> usize {
    PIECES
        .iter()
        .filter(|p| {
            p.hangs
                || if p.stone == 0 {
                    t >= CLICK
                } else {
                    t >= p.lock
                }
        })
        .count()
}

/// How the moon is turned.
pub fn moon_frame(t: f32) -> Frame3 {
    askew(1.0 - glide(ALL_RISE, lock(9), t))
}

// ---- the birds -------------------------------------------------------------------------

/// The birds that carry one stone. All of them have grown on the same bough.
#[derive(Clone, Debug)]
pub struct Team {
    pub piece: usize,
    pub family: usize,
    pub birds: Range<usize>,
    /// The middle of its leaves in the grown tree and of its place in the moon.
    leaves: V3,
    place: V3,
}

/// Large stones get many birds, so that every bird carries about the same.
pub static TEAMS: LazyLock<Vec<Team>> = LazyLock::new(|| {
    let weight = |i: usize| MOON.stones[PIECES[i].stone].reach.powi(2);
    let mut load = [0.0f32; SEVEN];
    let mut members: [Vec<usize>; SEVEN] = Default::default();
    for (i, piece) in PIECES.iter().enumerate() {
        if piece.hangs || piece.stone == 0 {
            continue;
        }
        let least = (0..SEVEN)
            .min_by(|a, b| load[*a].total_cmp(&load[*b]))
            .unwrap_or(0);
        load[least] += weight(i);
        members[least].push(i);
    }
    let crowd = count(TOP - 1);
    let mut teams = Vec::new();
    for (family, pieces) in members.iter().enumerate() {
        let mut from = family * crowd;
        let end = from + crowd;
        for (n, piece) in pieces.iter().enumerate() {
            let share = (crowd as f32 * weight(*piece) / load[family]) as usize;
            let to = if n + 1 == pieces.len() {
                end
            } else {
                from + share
            };
            let leaves = TREE[TOP][from..to]
                .iter()
                .fold(V3::ZERO, |sum, n| sum + n.at)
                * (1.0 / (to - from) as f32);
            teams.push(Team {
                piece: *piece,
                family,
                birds: from..to,
                leaves,
                place: MOON.stones[PIECES[*piece].stone].center.normalize() * RADIUS,
            });
            from = to;
        }
    }
    teams.sort_by_key(|t| t.piece);
    teams
});

/// What one bird does.
#[derive(Clone, Copy, Debug)]
pub struct Duty {
    team: u16,
    /// Its place on the surface of the whole moon.
    crust: V3,
    /// Where its thread is tied, from the middle of the stone.
    knot: V3,
    /// From the knot to the bird while the stone lies on the plain.
    pull: V3,
}

pub static DUTIES: LazyLock<Vec<Duty>> = LazyLock::new(|| {
    let mut duties = vec![
        Duty {
            team: 0,
            crust: V3::UP,
            knot: V3::ZERO,
            pull: V3::UP,
        };
        BIRDS
    ];
    let lists: Vec<Vec<(usize, Duty)>> = TEAMS
        .par_iter()
        .enumerate()
        .map(|(index, team)| {
            let piece = &PIECES[team.piece];
            let stone = &MOON.stones[piece.stone];
            let turned = &piece.rest.turned;
            let (mut edge, mut face, mut top) = (Vec::new(), Vec::new(), Vec::new());
            for (at, normal) in stone.at.iter().zip(&stone.normal) {
                let r = at.length();
                let out = *at * (1.0 / r);
                if r > RADIUS - 2.5 && normal.dot(out) > 0.35 {
                    if MOON.skin.crack(out) < 0.9 {
                        edge.push(out);
                    } else {
                        face.push(out);
                    }
                }
                let world = turned.out(*normal);
                let high = piece.rest.at.y + turned.out(*at - stone.center).y;
                if world.y > -0.15 && high > 1.2 {
                    top.push((*at - stone.center, world));
                }
            }
            if edge.is_empty() && face.is_empty() {
                // Its outside is too small for a corner. The furthest ones will do.
                let far = stone.at.iter().map(|p| p.length()).fold(0.0, f32::max);
                face.extend(
                    stone
                        .at
                        .iter()
                        .filter(|p| p.length() > far - 1.2)
                        .map(|p| p.normalize()),
                );
            }
            let pick = |list: &Vec<V3>, id: u32| list[(hash(id) * list.len() as f32) as usize];
            team.birds
                .clone()
                .map(|j| {
                    let id = j as u32;
                    let on_edge = edge.len() > 8 && (hash(id ^ 0x31) < 0.62 || face.is_empty());
                    let crust = if on_edge {
                        pick(&edge, id ^ 0x32)
                    } else if face.is_empty() {
                        (stone.center.normalize() + direction(id ^ 0x36) * 0.035).normalize()
                    } else {
                        pick(&face, id ^ 0x32)
                    };
                    let (knot, normal) = if top.is_empty() {
                        (V3::ZERO, V3::UP)
                    } else {
                        top[(hash(id ^ 0x33) * top.len() as f32) as usize]
                    };
                    let ahead =
                        (normal * 0.42 + V3::UP * 0.95 + direction(id ^ 0x34) * 0.24).normalize();
                    let long = 3.0 + stone.reach * lerp(0.55, 1.45, hash(id ^ 0x35).powf(0.8));
                    let duty = Duty {
                        team: index as u16,
                        crust,
                        knot,
                        pull: ahead * long,
                    };
                    (j, duty)
                })
                .collect()
        })
        .collect();
    for (j, duty) in lists.into_iter().flatten() {
        duties[j] = duty;
    }
    duties
});

/// How far the ring of waiting birds has turned.
fn orbit(t: f32) -> f32 {
    track(
        &[
            (72.0, 0.0),
            (75.6, 0.55),
            (80.0, 1.75),
            (84.0, 2.60),
            (HUSH + 1.6, 2.86),
            (93.0, 2.92),
        ],
        t,
    )
}

/// The axis of that ring.
fn axis() -> V3 {
    v3(0.27, 0.93, 0.24).normalize()
}

fn bezier(a: V3, b: V3, c: V3, d: V3, k: f32) -> V3 {
    let j = 1.0 - k;
    a * (j * j * j) + b * (3.0 * j * j * k) + c * (3.0 * j * k * k) + d * (k * k * k)
}

/// The world of the birds at one moment.
pub struct Plan {
    pub t: f32,
    pub moon: Frame3,
    /// The stones in the order of [`PIECES`].
    pub placed: Vec<Placed>,
    outward: Vec<V3>,
}

impl Plan {
    pub fn new(t: f32) -> Self {
        let moon = moon_frame(t);
        Self {
            t,
            moon,
            placed: PIECES.iter().map(|p| p.at(t, &moon)).collect(),
            outward: PIECES.iter().map(Piece::outward).collect(),
        }
    }

    /// The bird in the picture that the swarm draws of the whole moon.
    fn vision(&self, duty: &Duty, id: u32) -> V3 {
        let breath = 1.012 + 0.012 * (self.t * 1.7 + hash(id) * TAU).sin();
        MOON_AT + self.moon.out(duty.crust * (RADIUS * breath))
    }

    /// Where the thread of bird `j` is tied.
    pub fn knot(&self, j: usize) -> V3 {
        let duty = &DUTIES[j];
        let placed = &self.placed[TEAMS[duty.team as usize].piece];
        placed.at + placed.turned.out(duty.knot)
    }

    /// The bird above its stone.
    fn hover(&self, duty: &Duty, id: u32) -> V3 {
        let team = &TEAMS[duty.team as usize];
        let piece = &PIECES[team.piece];
        let placed = &self.placed[team.piece];
        let knot = placed.at + placed.turned.out(duty.knot);
        // On the plain they pull up, at the moon they pull it outwards.
        let go = glide(piece.go, piece.lock - APPROACH, self.t);
        let long = duty.pull.length();
        let end = (self.outward[team.piece] + V3::UP * 0.25).normalize();
        let open = (knot - MOON_AT).normalize() - (placed.at - MOON_AT).normalize();
        let pull = (slide(duty.pull * (1.0 / long), end, go * 0.85) + open * go).normalize();
        // The threads are not tight yet when they tie them.
        let tight = ramp(TAUT - 0.5, TAUT, self.t);
        let bob = wander(self.t * 0.9 + hash(id) * 40.0, id % 97) * 0.35;
        knot + pull * (long * lerp(0.86, 1.0, tight)) + bob
    }

    /// The bird in the ring around the moon.
    fn ring(&self, id: u32) -> V3 {
        let n = axis();
        let a = n.side();
        let b = n.cross(a);
        let r = 80.0 + 74.0 * hash(id ^ 0x41).powf(0.75);
        let turn = hash(id ^ 0x42) * TAU + orbit(self.t) * (80.0 / r).powf(1.2);
        let (s, c) = turn.sin_cos();
        let thick = 2.0 + 5.0 * ((r - 80.0) / 74.0);
        let bob = 0.4 * (self.t * 1.3 + hash(id) * TAU).sin();
        MOON_AT + (a * c + b * s) * r + n * (bell(id ^ 0x43) * thick + bob)
    }

    /// Where bird `j` is.
    pub fn bird(&self, j: usize) -> V3 {
        /// How long the way from its stone into the ring takes.
        const LONG: f32 = 2.4;
        const PUSH: f32 = 0.18;
        let t = self.t;
        let id = j as u32;
        let duty = &DUTIES[j];
        let team = &TEAMS[duty.team as usize];
        let crew = hash(u32::from(duty.team) ^ 0x51);
        let late = hash(id ^ 0x52);
        let leave = BURST + 0.10 * late + 0.25 * crew;
        if t <= leave {
            return leaf(TOP, j, t);
        }
        let there = leave + 2.0 + 0.7 * hash(id ^ 0x53);
        let again = STREAM - 0.1 + 0.7 * crew + 0.9 * late;
        if t <= again {
            let to = self.vision(duty, id);
            if t >= there {
                return to;
            }
            let from = leaf(TOP, j, leave);
            let middle = ROOT + team.leaves;
            let crown = ROOT + V3::UP * 44.0;
            let burst = (from - crown).times(v3(1.0, 0.7, 1.0));
            let out = self.moon.out(team.place.normalize());
            // Up and out of the crown, then once around the moon.
            let b = crown + burst * 1.7 + V3::UP * 46.0 + (from - middle) * 0.5;
            let c = MOON_AT
                + out.turn(V3::UP, 1.0) * 128.0
                + V3::UP * 18.0
                + (to - MOON_AT - out * RADIUS) * 0.7;
            let u = unit(leave, there, t);
            let e = 1.0 - (1.0 - u).powf(2.1);
            return self.drift(bezier(from, b, c, to, e), e, 9.0);
        }
        let piece = &PIECES[team.piece];
        let free = piece.lock + 0.05 + 0.45 * hash(id ^ 0x54);
        let arrive = again + 2.0;
        if t <= free {
            let to = self.hover(duty, id);
            if t >= arrive {
                return to;
            }
            let from = self.vision(duty, id);
            let out = self.moon.out(team.place.normalize());
            let stone = self.placed[team.piece].at;
            let reach = MOON.stones[piece.stone].reach;
            // A river that is narrow in its middle.
            let b = MOON_AT + out * 118.0 - V3::UP * 8.0 + (from - MOON_AT - out * RADIUS) * 0.35;
            let back = (stone - MOON_AT).times(v3(1.0, 0.0, 1.0)).normalize();
            let c = stone - back * (reach * 0.8)
                + V3::UP * (reach * 1.1 + 34.0)
                + (to - stone - V3::UP * reach) * 0.30;
            let u = unit(again, arrive, t);
            let e = u * u * (3.0 - 2.0 * u);
            return self.drift(bezier(from, b, c, to, e), e, 7.0);
        }
        if t >= IGNITION {
            return self.risen(j);
        }
        let to = self.ring(id);
        let age = t - free;
        if age >= LONG {
            return to;
        }
        let from = self.hover(duty, id);
        // They need a moment to get up to speed.
        let u = settle(0.0, LONG, age * age / (age + PUSH) * (1.0 + PUSH / LONG));
        // Out and around the moon.
        let bow = 4.0 * u * (1.0 - u);
        // All of them turn the way of the ring.
        let out = from - MOON_AT;
        let side = axis().cross(out).normalize();
        let p = around(out, to - MOON_AT, side, u) * (1.0 + 0.16 * bow);
        MOON_AT + p + axis() * (9.0 * spread(id ^ 0x55) * bow)
    }

    /// The light of the moon throws the birds away, and they hang in the air like sparks.
    fn blown(&self, id: u32) -> V3 {
        let from = self.ring(id);
        let out = from - MOON_AT;
        let far = out.length();
        let age = self.t - IGNITION - (far - RADIUS) / 260.0;
        if age <= 0.0 {
            return from;
        }
        let slow = (1.0 - (-1.7 * age).exp()) / 1.7;
        let wild = direction(id ^ 0x63);
        let speed = out * (lerp(25.0, 250.0, hash(id ^ 0x61).powf(1.5)) / far)
            + V3::UP * lerp(2.0, 60.0, hash(id ^ 0x62).powi(2))
            + wild * lerp(10.0, 130.0, hash(id ^ 0x64));
        // Then they rise slowly in the warm air.
        let p = from + speed * slow + V3::UP * (1.8 * age * hash(id ^ 0x65));
        self.drift(p, 0.4, 14.0 * ramp(0.0, 2.5, age)).max_y(0.6)
    }

    /// On its way from the moon to the place that it has as a star. All of them take the
    /// same river: to the core of the milky way, and then along it.
    fn risen(&self, j: usize) -> V3 {
        let id = j as u32;
        let from = self.blown(id);
        let u = unit(leaves(id), arrives(id), self.t);
        if u <= 0.0 {
            return from;
        }
        let away = from - WATCH;
        let near = away.length();
        let (a, c) = (away * (1.0 / near), HEAVEN[j].at);
        let mouth = galaxy_core() + direction(id ^ 0x66) * (0.05 + 0.16 * hash(id ^ 0x67).powi(2));
        let e = u * u * (3.0 - 2.0 * u);
        let bend = lerp(0.9, 1.5, hash(id ^ 0x68)) * e * (1.0 - e);
        let d = a * ((1.0 - e) * (1.0 - e)) + mouth * (2.0 * bend) + c * (e * e);
        WATCH + d.normalize() * (near * (DOME / near).powf(e))
    }

    /// How much bird `j` looks like a star.
    pub fn star(&self, j: usize) -> f32 {
        let id = j as u32;
        ramp(0.45, 1.0, unit(leaves(id), arrives(id), self.t))
    }

    /// Birds that fly together make the same detours.
    fn drift(&self, p: V3, e: f32, wide: f32) -> V3 {
        let q = p * (1.0 / 120.0) + V3::UP * (self.t * 0.09);
        let k = 4.0 * e * (1.0 - e) * wide;
        p + v3(
            SMOKE.at(q),
            0.6 * SMOKE.at(q + v3(0.31, 0.17, 0.77)),
            SMOKE.at(q + v3(0.67, 0.43, 0.19)),
        ) * k
    }

    /// How much of the thread of bird `j` is there: it grows down to the stone, and goes
    /// out when the stone is in its place.
    pub fn thread(&self, j: usize) -> [f32; 2] {
        let id = j as u32;
        let duty = &DUTIES[j];
        let team = &TEAMS[duty.team as usize];
        let crew = hash(u32::from(duty.team) ^ 0x51);
        let start = STREAM + 1.9 + 0.7 * crew + 0.9 * hash(id ^ 0x52);
        let free = PIECES[team.piece].lock + 0.45 * hash(id ^ 0x54);
        [
            ramp(start, start + 0.35, self.t),
            1.0 - ramp(free, free + 0.35, self.t),
        ]
    }
}

// ---- the stars -------------------------------------------------------------------------

/// Where the sky full of birds is seen from, and how far away it is.
const WATCH: V3 = v3(0.0, 2.0, 130.0);
const DOME: f32 = 5000.0;

/// When a bird leaves for its place in the sky: many at first, the last ones one by one.
fn leaves(id: u32) -> f32 {
    STARS + 0.05 + 5.2 * hash(id ^ 0x69).powf(1.8)
}

fn arrives(id: u32) -> f32 {
    leaves(id) + lerp(2.6, 5.4, hash(id ^ 0x6a))
}

/// All of them in the order in which they arrive.
pub static ARRIVALS: LazyLock<Vec<f32>> = LazyLock::new(|| {
    let mut all: Vec<f32> = (0..BIRDS as u32).map(arrives).collect();
    all.sort_by(f32::total_cmp);
    all
});

/// How many birds have not become stars yet, with the first one, that never does.
pub fn left_over(t: f32) -> usize {
    BIRDS - ARRIVALS.partition_point(|at| *at <= t).min(BIRDS - 1)
}

/// The star that a bird becomes.
#[derive(Clone, Copy, Debug)]
pub struct Star {
    pub at: V3,
    pub light: f32,
}

/// One for every bird. Most of them live in the milky way.
pub static HEAVEN: LazyLock<Vec<Star>> = LazyLock::new(|| {
    let axis = galaxy_axis();
    (0..BIRDS as u32)
        .into_par_iter()
        .map(|id| {
            let mut at = direction(id ^ 0x71);
            if hash(id ^ 0x72) < 0.72 {
                let off = at.dot(axis);
                at = (at - axis * (off * (1.0 - 0.16 * hash(id ^ 0x73).sqrt()))).normalize();
                at = (at + axis * (0.085 * bell(id ^ 0x74))).normalize();
            }
            // Only those above the horizon can be seen.
            let at = v3(at.x, at.y.abs().max(0.01), at.z).normalize();
            Star {
                at,
                light: (0.018 * (1.0 - hash(id ^ 0x75)).max(1e-5).powf(-0.60)).min(2.6),
            }
        })
        .collect()
});

/// Where on the surface of the whole moon bird `j` belongs, around the middle of the moon.
pub fn crust(j: usize) -> V3 {
    DUTIES[j].crust * RADIUS
}

/// The team that bird `j` flies with.
pub fn team_of(j: usize) -> usize {
    DUTIES[j].team as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{GOLD, LANDED};

    #[test]
    fn every_bird_has_one_team() {
        let mut teams: Vec<&Team> = TEAMS.iter().collect();
        teams.sort_by_key(|team| team.birds.start);
        let mut next = 0;
        for team in teams {
            assert_eq!(team.birds.start, next);
            assert!(!team.birds.is_empty());
            next = team.birds.end;
        }
        assert_eq!(next, BIRDS);
    }

    #[test]
    fn a_team_gets_what_is_not_there_yet() {
        let mut pieces: Vec<usize> = TEAMS.iter().map(|team| team.piece).collect();
        pieces.sort_unstable();
        pieces.dedup();
        assert_eq!(pieces.len(), TEAMS.len());
        let missing: Vec<usize> = (0..PIECES.len())
            .filter(|i| !PIECES[*i].hangs && *i != *PEBBLE)
            .collect();
        assert_eq!(pieces, missing);
    }

    #[test]
    fn stones_fall_into_the_moon_before_the_silence() {
        for piece in PIECES.iter().filter(|p| !p.hangs && p.stone != 0) {
            assert!(piece.lift >= LIFT && piece.go >= piece.lift);
            assert!(piece.lock - APPROACH > piece.go);
            assert!(piece.lock < HUSH);
        }
    }

    #[test]
    fn the_moon_is_whole_when_the_gold_runs() {
        let moon = moon_frame(GOLD);
        for piece in PIECES.iter() {
            let is = piece.at(GOLD, &moon);
            let center = MOON.stones[piece.stone].center;
            assert!((is.at - (MOON_AT + center)).length() < 0.01, "{piece:?}");
            assert!((is.turned.x - v3(1.0, 0.0, 0.0)).length() < 1e-3);
        }
    }

    const STEP: f32 = 1.0 / 30.0;

    /// Nothing jumps or flips over from one frame to the next, apart from the pebble that
    /// the first bird carries.
    #[test]
    fn stones_move_smoothly() {
        let at = |t: f32| {
            let moon = moon_frame(t);
            PIECES.iter().map(|p| p.at(t, &moon)).collect::<Vec<_>>()
        };
        let mut before = at(LIFT);
        for frame in 1..(20.0 / STEP) as usize {
            let t = LIFT + frame as f32 * STEP;
            let now = at(t);
            for (a, b) in before.iter().zip(&now).filter(|(a, _)| a.stone != 0) {
                let step = (b.at - a.at).length();
                assert!(step < 9.0, "stone {} moves {step} m at {t} s", a.stone);
                let turn = turning(&a.turned, &b.turned).1;
                assert!(turn < 0.12, "stone {} turns {turn} at {t} s", a.stone);
            }
            before = now;
        }
    }

    #[test]
    fn birds_fly_smoothly() {
        let mut before = Plan::new(BURST);
        for frame in 1..((STARS - BURST) / STEP) as usize {
            let t = BURST + frame as f32 * STEP;
            let now = Plan::new(t);
            for j in (1..BIRDS).step_by(1_709) {
                let step = (now.bird(j) - before.bird(j)).length();
                assert!(step < 28.0, "bird {j} flies {step} m at {t} s");
            }
            before = now;
        }
    }

    #[test]
    fn arcs_go_around() {
        let (a, b) = (v3(80.0, 0.0, 0.0), v3(-120.0, 0.0, 0.0));
        assert!((around(a, b, V3::UP, 0.0) - a).length() < 1e-3);
        assert!((around(a, b, V3::UP, 1.0) - b).length() < 1e-3);
        for i in 0..=20 {
            let p = around(a, b, V3::UP, i as f32 / 20.0);
            assert!(p.length() > 79.9);
        }
        let turned = Frame3::IDENTITY.turn(V3::UP, 3.0);
        let (axis, angle) = turning(&Frame3::IDENTITY, &turned);
        assert!((axis - V3::UP).length() < 1e-3 && (angle - 3.0).abs() < 1e-3);
    }

    #[test]
    fn the_last_star_is_there_before_the_bird_is_home() {
        assert_eq!(ARRIVALS.len(), BIRDS);
        assert!(ARRIVALS[0] > STARS);
        assert!(ARRIVALS[BIRDS - 1] < LANDED);
    }
}
