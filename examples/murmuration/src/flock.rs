//! The flock. Every bird steers by its seven nearest neighbours and nothing else in the
//! flock, as measured on the starlings of Rome (Ballerini et al., PNAS 2008). The film only
//! chooses where the flock as a whole would like to be, and sends a falcon.
//!
//! The simulation runs once at 30 steps per second. It is deterministic, and the result is
//! kept in the temporary directory, so later commands start at once.

use std::{fs, path::PathBuf};

use rayon::prelude::*;

use crate::{
    math::{V3, hash, hermite3, ramp, spread, track, v3, wave_noise},
    score::{BAR, CASCADE, POUR, STRIKES, THREADS},
    wires,
};

/// Birds in the flock. The first one is the bird from the wire, the next seven its neighbours.
pub const BIRDS: usize = 10_000;
/// Birds that fly around the first one before the flock gathers.
const COMPANIONS: usize = 700;
/// Birds and the falcon in every step of the recording.
const STRIDE: usize = BIRDS + 1;
/// How many neighbours a bird watches.
pub const SEVEN: usize = 7;

const RATE: f32 = 30.0;
const START: f32 = 10.0;
const END: f32 = 78.0;
/// Before this second the first birds follow a path, after it they are free.
pub const FREE: f32 = CASCADE + 0.4;
const ARRIVE: f32 = CASCADE - 1.6;

/// The middle of the sky over the marsh.
pub const STAGE: V3 = v3(40.0, 40.0, 125.0);
/// The reeds where the flock sleeps.
pub const ROOST: V3 = v3(33.0, 0.0, 96.0);

const CRUISE: f32 = 12.5;
const FLEE_RADIUS: f32 = 13.0;

/// One thread from a bird to a neighbour it watches.
#[derive(Clone, Copy, Debug)]
pub struct Thread {
    pub from: usize,
    pub to: usize,
    /// The second when it is drawn.
    pub at: f32,
    /// Steps from the first bird, starting with 1.
    pub hop: u32,
}

/// A bird at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    pub at: V3,
    pub velocity: V3,
    pub acceleration: V3,
    /// 0 calm, 1 warned of the falcon.
    pub alarm: f32,
}

#[derive(Debug)]
pub struct Flock {
    /// `x, y, z, alarm` of every bird, step after step.
    steps: Vec<[f32; 4]>,
    centers: Vec<V3>,
    pub threads: Vec<Thread>,
}

/// The path of the first bird from the wire until it is free.
pub fn first_bird(t: f32) -> V3 {
    use crate::score::TAKEOFF;
    const JOIN: f32 = 10.4;

    let cruise = |t: f32| {
        STAGE
            + v3(
                5.6 * (t - FREE),
                1.1 * (t * 0.8).sin() + 0.12 * (t * 2.7).sin(),
                9.0 - 0.26 * (t - 15.0).powi(2),
            )
    };
    if t < TAKEOFF {
        return wires::perch(6, t);
    }
    if t >= JOIN {
        return cruise(t);
    }
    let h = JOIN - TAKEOFF;
    let end = (cruise(JOIN + 0.01) - cruise(JOIN)) * 100.0;
    let u = (t - TAKEOFF) / h;
    // The slow first wing beats, then the climb.
    let u = u + 0.10 * (u * std::f32::consts::PI).sin() * (u - 1.0);
    hermite3(
        wires::perch(6, TAKEOFF),
        v3(16.0, 26.0, 10.0),
        cruise(JOIN),
        end * h,
        u,
    )
}

/// Where the seven neighbours fly: a pixel of the picture and meters behind the first bird.
const PLACES: [(f32, f32, f32); SEVEN] = [
    (640.0, 265.0, 0.30),
    (1420.0, 215.0, 0.45),
    (1665.0, 480.0, 0.20),
    (400.0, 590.0, 0.0),
    (1455.0, 800.0, -0.05),
    (985.0, 800.0, 0.35),
    (1015.0, 175.0, 0.80),
];

/// The place of a neighbour relative to the first bird, for the camera next to it.
fn place(k: usize) -> V3 {
    let (x, y, behind) = PLACES[k];
    let depth = 1.75 + behind;
    v3(
        (x - 1120.0) / 1600.0 * depth - 0.011,
        (1700.0 - y) / 1600.0 * depth - 1.3125,
        behind,
    )
}

fn companion(i: usize, t: f32) -> V3 {
    let seed = i as u32 * 31;
    let sway = v3(
        0.05 * wave_noise(t * 0.7, seed),
        0.05 * wave_noise(t * 0.9, seed + 1),
        0.07 * wave_noise(t * 0.6, seed + 2),
    );
    let place = if i <= SEVEN {
        let k = i - 1;
        let arrive = 10.6 + k as f32 * 0.52;
        let away = v3(
            -3.6,
            place(k).y * 0.7 + 0.3 * spread(seed + 5),
            1.6 * place(k).z,
        ) * (1.0 - crate::math::settle(arrive, arrive + 2.4, t));
        place(k) + away
    } else {
        // Around the first bird, but outside of the picture until the camera moves back.
        (0..200u32)
            .map(|k| {
                let s = seed.wrapping_add(k * 977);
                let direction =
                    v3(spread(s + 10), 0.7 * spread(s + 11), spread(s + 12)).normalize();
                direction * (1.25 + 8.0 * hash(s + 13).powf(0.6))
            })
            .find(|p| {
                // The picture of the camera next to the first bird, with a margin.
                let depth = p.z + 1.75;
                let x = 1120.0 + 1600.0 * (p.x + 0.01) / depth;
                let y = 1700.0 - 1600.0 * (p.y + 1.31) / depth;
                depth < 0.05
                    || !(-300.0 - 700.0 / depth..2220.0 + 700.0 / depth).contains(&x)
                    || !(-200.0 - 500.0 / depth..1280.0 + 500.0 / depth).contains(&y)
            })
            .unwrap_or(v3(0.0, -6.0, 0.0))
    };
    first_bird(t) + place + sway
}

/// The place the flock circles around, which moves faster than the flock can follow.
fn lure(t: f32) -> V3 {
    let a = t * 0.47;
    STAGE
        + v3(
            30.0 * a.sin() + 7.0 * (a * 2.3 + 1.0).sin(),
            8.0 * (a * 1.63 + 0.6).sin() + 3.0 * (a * 2.9).cos(),
            15.0 * (a * 1.27 + 2.0).cos(),
        )
}

/// The place of bird `i` in the flock, as a wide ribbon that follows the lure, twists, and
/// is pinched in places. The pull to it is weak: the neighbours decide the details.
fn ribbon(i: usize, t: f32, trail: f32) -> V3 {
    let seed = i as u32 * 41;
    let u = lag(i);
    let late = t - u * trail;
    let on = lure(late);
    let ahead = (lure(late + 0.05) - on).normalize();
    let side = ahead.cross(v3(0.0, 1.0, 0.0)).normalize();
    let up = side.cross(ahead);
    let twist = u * 2.6 + t * 0.42;
    let across = side * twist.cos() + up * twist.sin();
    let through = up * twist.cos() - side * twist.sin();
    let pinch = (std::f32::consts::PI * (u * 1.35 + t * 0.105)).sin().abs();
    let width = 2.5 + 14.5 * pinch.powf(1.4) / (0.55 + 0.14 * trail);
    on + across * (spread(seed + 1) * width) + through * (spread(seed + 2) * (1.2 + 2.6 * pinch))
}

/// The falcon relative to the middle of the flock.
pub fn falcon_offset(t: f32) -> V3 {
    let [first, second] = STRIKES;
    let keys = |f: [f32; 11]| -> f32 {
        let times = [
            first - 5.0,
            first - 2.4,
            first - 1.0,
            first,
            first + 0.8,
            first + 1.9,
            second - 1.1,
            second,
            second + 0.9,
            second + 2.6,
            second + 4.6,
        ];
        let keys: Vec<_> = times.into_iter().zip(f).collect();
        track(&keys, t)
    };
    v3(
        keys([-105., -66., -30., 0., 24., 47., 40., 0., -28., -72., -135.]),
        keys([50., 40., 20., 0., -11., 4., 17., 0., -8., 12., 34.]),
        keys([-45., -22., -8., 0., 4., 3., 1., 0., -5., -28., -60.]),
    )
}

fn falcon_out(t: f32) -> bool {
    (STRIKES[0] - 5.0..STRIKES[1] + 4.6).contains(&t)
}

/// A uniform grid over the birds, to find neighbours without looking at all of them.
struct Grid {
    cells: std::collections::HashMap<(i32, i32, i32), Vec<u32>>,
}

const CELL: f32 = 2.6;

impl Grid {
    fn key(p: V3) -> (i32, i32, i32) {
        (
            (p.x / CELL).floor() as i32,
            (p.y / CELL).floor() as i32,
            (p.z / CELL).floor() as i32,
        )
    }

    fn new(positions: &[V3]) -> Self {
        let mut cells: std::collections::HashMap<_, Vec<u32>> = std::collections::HashMap::new();
        for (i, &p) in positions.iter().enumerate() {
            cells.entry(Self::key(p)).or_default().push(i as u32);
        }
        Self { cells }
    }

    /// The seven nearest birds of bird `i` with their squared distances, nearest first.
    fn nearest(&self, positions: &[V3], i: usize) -> ([(f32, usize); SEVEN], usize) {
        let p = positions[i];
        let (cx, cy, cz) = Self::key(p);
        let mut best = [(f32::MAX, usize::MAX); SEVEN];
        let mut found = 0;
        // Look further only when the first shell has too few birds.
        for reach in [1i32, 3] {
            best = [(f32::MAX, usize::MAX); SEVEN];
            found = 0;
            for x in cx - reach..=cx + reach {
                for y in cy - reach..=cy + reach {
                    for z in cz - reach..=cz + reach {
                        let Some(cell) = self.cells.get(&(x, y, z)) else {
                            continue;
                        };
                        for &j in cell {
                            let j = j as usize;
                            if j == i {
                                continue;
                            }
                            let d = positions[j] - p;
                            let d = d.dot(d);
                            if d < best[SEVEN - 1].0 {
                                let at = best.partition_point(|b| b.0 <= d);
                                best[at..].rotate_right(1);
                                best[at] = (d, j);
                                found = (found + 1).min(SEVEN);
                            }
                        }
                    }
                }
            }
            if found == SEVEN {
                break;
            }
        }
        (best, found)
    }
}

/// How far behind the lure a bird flies, from 0 to 1. Long trails become ribbons.
fn lag(i: usize) -> f32 {
    hash(i as u32 * 17 + 3)
}

struct Simulation {
    positions: Vec<V3>,
    velocities: Vec<V3>,
    alarms: Vec<f32>,
    landed: Vec<bool>,
}

impl Simulation {
    fn new() -> Self {
        let mut positions = Vec::with_capacity(BIRDS);
        let mut velocities = Vec::with_capacity(BIRDS);
        for i in 0..BIRDS {
            let seed = i as u32 * 13 + 7;
            let p = if i <= COMPANIONS {
                if i == 0 {
                    first_bird(START)
                } else {
                    companion(i, START)
                }
            } else {
                // Bands of birds that come from every side but the one the camera looks at.
                let band = (i - COMPANIONS) as u32 % 17;
                let angle = (35.0 + 290.0 * (band as f32 + 0.5) / 17.0).to_radians();
                let distance = 78.0 + 62.0 * hash(band + 900);
                let center = STAGE
                    + v3(
                        angle.sin() * distance,
                        26.0 * spread(band + 40) + 4.0,
                        angle.cos() * distance * 0.72,
                    );
                let along = v3(angle.cos(), 0.0, -angle.sin());
                center
                    + along * (15.0 * spread(seed))
                    + v3(
                        5.0 * spread(seed + 1),
                        4.5 * spread(seed + 2),
                        5.0 * spread(seed + 3),
                    )
            };
            positions.push(p);
            velocities.push((STAGE - p).normalize() * CRUISE);
        }
        Self {
            positions,
            velocities,
            alarms: vec![0.0; BIRDS],
            landed: vec![false; BIRDS],
        }
    }

    fn center(&self) -> V3 {
        let (sum, count) = self
            .positions
            .iter()
            .zip(&self.landed)
            .filter(|(p, landed)| !**landed && (**p - STAGE).length() < 90.0)
            .fold((V3::ZERO, 0.0), |(s, n), (p, _)| (s + *p, n + 1.0));
        if count < 1.0 {
            ROOST
        } else {
            sum * (1.0 / count)
        }
    }

    fn step(&mut self, t: f32, falcon: Option<(V3, V3)>) {
        let dt = 1.0 / RATE;
        let grid = Grid::new(&self.positions);
        let next: Vec<(V3, V3, f32, bool)> = (0..BIRDS)
            .into_par_iter()
            .map(|i| {
                let (p, v) = (self.positions[i], self.velocities[i]);
                if self.landed[i] {
                    return (p, V3::ZERO, 0.0, true);
                }
                if i <= COMPANIONS && t < FREE {
                    let path = |t| {
                        if i == 0 {
                            first_bird(t)
                        } else {
                            companion(i, t)
                        }
                    };
                    let q = path(t + dt);
                    return (q, (q - path(t)) * RATE, 0.0, false);
                }
                if i > COMPANIONS && t < ARRIVE {
                    return (p, v, 0.0, false);
                }
                self.steer(i, t, dt, &grid, falcon)
            })
            .collect();
        for (i, (p, v, alarm, landed)) in next.into_iter().enumerate() {
            self.positions[i] = p;
            self.velocities[i] = v;
            self.alarms[i] = alarm;
            self.landed[i] = landed;
        }
    }

    fn steer(
        &self,
        i: usize,
        t: f32,
        dt: f32,
        grid: &Grid,
        falcon: Option<(V3, V3)>,
    ) -> (V3, V3, f32, bool) {
        let (p, v) = (self.positions[i], self.velocities[i]);
        let seed = i as u32 * 29;

        // The birds around the first one let go of their formation slowly.
        let freedom = if i <= COMPANIONS {
            0.04 + 0.96 * ramp(FREE + 1.0, FREE + 7.0, t)
        } else {
            1.0
        };

        // Rule one to three: keep apart from the seven, fly along with them, stay with them.
        let (seven, count) = grid.nearest(&self.positions, i);
        let mut apart = V3::ZERO;
        let mut heading = V3::ZERO;
        let mut middle = V3::ZERO;
        let mut warned: f32 = 0.0;
        for &(d2, j) in &seven[..count] {
            let away = p - self.positions[j];
            let d = d2.sqrt().max(0.05);
            apart += away * (1.0 / d) * (1.0 - d / 1.9).max(0.0);
            heading += self.velocities[j];
            middle += self.positions[j];
            warned = warned.max(self.alarms[j]);
        }
        let mut push = V3::ZERO;
        if count > 0 {
            let n = 1.0 / count as f32;
            push += apart * (34.0 * freedom);
            push += (heading * n - v) * 3.4;
            push += (middle * n - p) * 0.9;
        }

        // Where the flock would like to be.
        let pour_at = POUR + 0.3 + 7.6 * lag(i).powf(0.85);
        let pour = ramp(pour_at - 1.5, pour_at + 0.5, t);
        let trail = track(
            &[
                (24.0, 1.4),
                (30.0, 5.0),
                (36.0, 7.0),
                (41.0, 4.2),
                (47.0, 7.5),
                (53.0, 2.6),
                (60.0, 4.0),
                (66.0, 3.0),
            ],
            t,
        );
        let gather = ramp(POUR - 2.0, POUR + 2.0, t);
        let above = ROOST + v3(0.0, 31.0, 0.0);
        let target = ribbon(i, t, trail).lerp(
            above
                + v3(
                    13.0 * (t * 0.9 - lag(i) * 3.2).cos(),
                    5.0 * (t * 0.7 + lag(i) * 6.0).sin(),
                    13.0 * (t * 0.9 - lag(i) * 3.2).sin(),
                ),
            gather,
        );
        let to = target - p;
        let pull = to.limit(22.0) * 0.95;
        push += pull * ((1.0 - pour) * freedom);

        // Pouring into the reeds: a funnel that narrows as it comes down.
        if pour > 0.0 {
            let out = v3(p.x - ROOST.x, 0.0, p.z - ROOST.z);
            let radius = out.length().max(0.3);
            let out = out * (1.0 / radius);
            let around = v3(-out.z, 0.0, out.x);
            let wanted = 1.2 + 6.5 * hash(seed + 4) * ramp(0.0, 34.0, p.y) + 1.6 * hash(seed + 5);
            let fall = 5.0 + 11.0 * ramp(34.0, 6.0, p.y);
            let desired = around * (9.0 * ramp(0.0, 6.0, radius) + 2.0)
                + out * ((wanted - radius) * 1.7).clamp(-15.0, 8.0)
                - v3(0.0, fall, 0.0);
            push += (desired - v) * (4.2 * pour);
        }

        // Small moods, so that no two birds do the same.
        push += v3(
            wave_noise(t * 0.8, seed + 6),
            0.6 * wave_noise(t * 0.8, seed + 7),
            wave_noise(t * 0.8, seed + 8),
        ) * (3.2 * freedom);

        // The falcon. A bird that sees it turns away. A bird whose neighbour is warned is
        // warned a moment later, and that is how the news outruns the falcon.
        let mut alarm = (self.alarms[i] - dt * 1.5).max(0.0);
        if warned > 0.55 && self.alarms[i] < 0.12 {
            alarm = warned * 0.985;
        }
        if let Some((at, velocity)) = falcon {
            let away = p - at;
            let d = away.length();
            if d < FLEE_RADIUS {
                let line = velocity.normalize();
                let side = away - line * away.dot(line);
                let force = (1.0 - d / FLEE_RADIUS).powf(0.7);
                push += (side.normalize() * 1.0 + away.normalize() * 0.6) * (130.0 * force);
                alarm = alarm.max(0.75 + 0.25 * force);
            }
        }
        if alarm > 0.3 {
            // The escape turn: a sharp roll to one side and down.
            push += v3(0.0, -7.0, 0.0) * alarm + v.normalize() * (9.0 * alarm);
        }

        let speed = v.length();
        push += v * ((CRUISE * (1.0 + 0.35 * alarm) - speed) * 0.35 / speed.max(1.0));
        // Never into the ground before it is time.
        if pour < 0.5 && p.y < 14.0 {
            push += v3(0.0, (14.0 - p.y) * 3.0, 0.0);
        }
        let v = (v + push.limit(46.0 + 60.0 * alarm) * dt).limit(21.0);
        let q = p + v * dt;
        (q, v, alarm, pour > 0.5 && q.y < 1.2)
    }
}

impl Flock {
    /// Runs the simulation, or reads it when this version of it already ran.
    pub fn new() -> Self {
        let mut this = Self {
            steps: read_cache().unwrap_or_else(|| {
                let steps = simulate();
                write_cache(&steps);
                steps
            }),
            centers: Vec::new(),
            threads: Vec::new(),
        };
        this.centers = this
            .steps
            .par_chunks(STRIDE)
            .map(|step| {
                let (sum, n) = step[..BIRDS]
                    .iter()
                    .map(|b| v3(b[0], b[1], b[2]))
                    .filter(|p| p.y > 1.2 && (*p - STAGE).length() < 90.0)
                    .fold((V3::ZERO, 0.0f32), |(s, n), p| (s + p, n + 1.0));
                if n < 1.0 { ROOST } else { sum * (1.0 / n) }
            })
            .collect();
        this.threads = this.spread_threads();
        this
    }

    /// Walks from the first bird to its seven, to the seven of each of those, and so on.
    fn spread_threads(&self) -> Vec<Thread> {
        let step = self.step(FREE + 0.6);
        let positions: Vec<V3> = step.iter().map(|b| v3(b[0], b[1], b[2])).collect();
        let grid = Grid::new(&positions);
        let mut seen = vec![false; BIRDS];
        let mut threads: Vec<Thread> = (0..SEVEN)
            .map(|k| Thread {
                from: 0,
                to: k + 1,
                at: THREADS + k as f32 * BAR / 7.0,
                hop: 1,
            })
            .collect();
        seen[..=SEVEN].fill(true);
        let mut edge: Vec<usize> = (1..=SEVEN).collect();
        for hop in 2..=9u32 {
            let mut next = Vec::new();
            for &from in &edge {
                let (seven, count) = grid.nearest(&positions, from);
                for (k, &(d2, to)) in seven[..count].iter().enumerate() {
                    if to == 0 || d2 > 60.0 || (seen[to] && hop > 2 && k > 2) {
                        continue;
                    }
                    let jitter = hash((from * 7 + k) as u32) * 0.5;
                    threads.push(Thread {
                        from,
                        to,
                        at: CASCADE + (hop - 2) as f32 * 0.5 + jitter,
                        hop,
                    });
                    if !seen[to] {
                        seen[to] = true;
                        next.push(to);
                    }
                }
            }
            edge = next;
        }
        threads
    }

    fn step(&self, t: f32) -> &[[f32; 4]] {
        let count = self.steps.len() / STRIDE;
        let i = (((t - START) * RATE).round().max(0.0) as usize).min(count - 1);
        &self.steps[i * STRIDE..i * STRIDE + BIRDS]
    }

    fn locate(&self, t: f32) -> (usize, f32) {
        let count = self.steps.len() / STRIDE;
        let s = ((t - START) * RATE).clamp(3.0, count as f32 - 5.0);
        (s as usize, s.fract())
    }

    /// Bird `i` at second `t`. `None` when it already sleeps in the reeds, or has not come yet.
    pub fn pose(&self, i: usize, t: f32) -> Option<Pose> {
        if !(START..END).contains(&t) || (i > COMPANIONS && i < BIRDS && t < ARRIVE) {
            return None;
        }
        let (s, f) = self.locate(t);
        let at = |k: usize| {
            let b = self.steps[(s + k - 3) * STRIDE + i];
            v3(b[0], b[1], b[2])
        };
        if self.steps[(s + 1) * STRIDE + i][1] < 1.2 {
            return None;
        }
        // Catmull-Rom between the steps.
        let (a, b, c, d) = (at(2), at(3), at(4), at(5));
        let position = hermite3(b, (c - a) * 0.5, c, (d - b) * 0.5, f);
        let velocity = ((c - a) * (1.0 - f) + (d - b) * f) * (0.5 * RATE);
        let acceleration = (at(6) - at(3) * 2.0 + at(0)) * (RATE * RATE / 9.0);
        Some(Pose {
            at: position,
            velocity,
            acceleration,
            alarm: self.steps[s * STRIDE + i][3],
        })
    }

    /// The way of bird `i` without its small moves, for the camera.
    pub fn calm(&self, i: usize, t: f32) -> V3 {
        let (sum, n) = (-9i16..=9)
            .filter_map(|k| {
                let t = t + f32::from(k) * 0.05;
                if t < FREE {
                    Some(first_bird(t))
                } else {
                    self.pose(i, t).map(|p| p.at)
                }
            })
            .fold((V3::ZERO, 0.0f32), |(s, n), p| (s + p, n + 1.0));
        // The average runs in from the exact path, so that the camera does not jump.
        let mean = if n > 0.0 { sum * (1.0 / n) } else { STAGE };
        first_bird(t).lerp(mean, ramp(FREE, FREE + 1.0, t))
    }

    /// The middle of the flock.
    pub fn center(&self, t: f32) -> V3 {
        let (s, f) = self.locate(t);
        // Averaged over a second: the camera must not feel single wing beats.
        let mean = |s: usize| {
            let from = s.saturating_sub(15);
            let to = (s + 15).min(self.centers.len() - 1);
            self.centers[from..=to].iter().fold(V3::ZERO, |a, b| a + *b)
                * (1.0 / (to - from + 1) as f32)
        };
        mean(s).lerp(mean(s + 1), f)
    }

    /// The falcon and its velocity, while it hunts.
    pub fn falcon(&self, t: f32) -> Option<(V3, V3)> {
        let pose = self.pose(BIRDS, t)?;
        falcon_out(t).then_some((pose.at, pose.velocity))
    }

    /// Birds in the air (0 to 1), the mean alarm, and how fast birds land, for the sound.
    pub fn activity(&self, t: f32) -> (f32, f32, f32) {
        if !(START..END).contains(&t) {
            return (0.0, 0.0, 0.0);
        }
        let count = |t: f32| {
            let step = self.step(t);
            let near = step
                .iter()
                .filter(|b| b[1] > 1.2 && (v3(b[0], b[1], b[2]) - STAGE).length() < 60.0);
            near.count() as f32 / BIRDS as f32
        };
        let alarm = self.step(t).iter().map(|b| b[3]).sum::<f32>() / BIRDS as f32;
        let now = count(t);
        (now, alarm, ((count(t - 0.25) - now) * 4.0).max(0.0))
    }
}

impl Default for Flock {
    fn default() -> Self {
        Self::new()
    }
}

fn simulate() -> Vec<[f32; 4]> {
    let count = ((END - START) * RATE) as usize;
    let mut steps = Vec::with_capacity(count * STRIDE);
    let mut simulation = Simulation::new();
    let mut center = STAGE;
    for s in 0..count {
        let t = START + s as f32 / RATE;
        center = center.lerp(simulation.center(), 0.12);
        let hunter = center + falcon_offset(t);
        steps.extend(
            simulation
                .positions
                .iter()
                .zip(&simulation.alarms)
                .zip(&simulation.landed)
                .map(|((p, alarm), landed)| [p.x, if *landed { -9.0 } else { p.y }, p.z, *alarm]),
        );
        steps.push([hunter.x, hunter.y, hunter.z, 0.0]);
        let falcon = falcon_out(t).then(|| {
            let velocity = (falcon_offset(t + 0.05) - falcon_offset(t)) * 20.0;
            (hunter, velocity)
        });
        simulation.step(t, falcon);
    }
    steps
}

fn cache_file() -> PathBuf {
    std::env::temp_dir().join("fframes-murmuration.bin")
}

/// The first bytes of the cache. They change with every edit of the code that shapes the result.
fn version() -> [u8; 8] {
    let source = concat!(
        include_str!("flock.rs"),
        include_str!("math.rs"),
        include_str!("score.rs"),
        include_str!("wires.rs")
    );
    source
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
        })
        .to_le_bytes()
}

fn read_cache() -> Option<Vec<[f32; 4]>> {
    let bytes = fs::read(cache_file()).ok()?;
    let bytes = bytes.strip_prefix(&version())?;
    if bytes.len() != ((END - START) * RATE) as usize * STRIDE * 16 {
        return None;
    }
    let number = |b: &[u8]| f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    Some(
        bytes
            .par_chunks_exact(16)
            .map(|b| {
                [
                    number(b),
                    number(&b[4..]),
                    number(&b[8..]),
                    number(&b[12..]),
                ]
            })
            .collect(),
    )
}

fn write_cache(steps: &[[f32; 4]]) {
    let mut bytes = version().to_vec();
    bytes.extend(steps.iter().flatten().flat_map(|x| x.to_le_bytes()));
    // The cache only saves time. Without it the next run simulates again.
    if let Err(error) = fs::write(cache_file(), bytes) {
        fframes::log::warn!("cannot keep the simulation: {error}");
    }
}
