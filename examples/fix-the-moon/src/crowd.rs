//! How the swarm looks: feathers close by, small wings of light further away, streaks when
//! they are fast, and the threads that they hold.

use std::f32::consts::{PI, TAU};

use rayon::prelude::*;

use crate::{
    bird::Pose,
    cast::Fly,
    clock::{IGNITION, STARS, TAUT},
    light::{
        camera::SHUTTER,
        scene::{Batch, Lamp, World, lamp},
        stone::Placed,
        stroke::Stroke,
    },
    math::{V3, bell, flash, hash, lerp, ramp, spread, v3},
    moon::MOON,
    plan::{BIRDS, HEAVEN, PIECES, Plan, TEAMS, moon_frame, team_of},
    swarm::{FAMILIES, TOP, colored, family, glyph, light},
};

/// Where a bird is, and how far it flew while the shutter was open.
#[derive(Clone, Copy)]
struct Seat {
    at: V3,
    way: V3,
}

/// All the birds of the swarm, their threads and their light.
pub struct Crowd {
    pub now: Plan,
    /// The plan shortly before and after, for the turns of the birds.
    around: [Plan; TURN + 2],
    seats: Vec<Seat>,
    /// The light of a bird and of a thread.
    pub power: f32,
    pub thread: f32,
    /// How much of their light falls on the stones and the water.
    pub lamps: f32,
    /// One factor for the light of every team.
    pub teams: Vec<f32>,
    /// A bird that the shot draws itself.
    pub without: Option<usize>,
    /// Nobody comes closer to the camera than this.
    pub room: f32,
    /// How far the camera flies while the shutter is open.
    pub pan: V3,
}

impl Crowd {
    /// The swarm at the second `t` of its flight plan, while time runs `rate` times as fast
    /// as in the world.
    pub fn new(t: f32, rate: f32) -> Self {
        let now = Plan::new(t);
        let before = Plan::new(t - rate * SHUTTER);
        let seats = (0..BIRDS)
            .into_par_iter()
            .map(|j| {
                let at = now.bird(j);
                Seat {
                    at,
                    way: at - before.bird(j),
                }
            })
            .collect();
        Self {
            now,
            around: around(t, rate),
            seats,
            power: 0.42,
            thread: 0.035,
            lamps: 1.0,
            teams: vec![1.0; TEAMS.len()],
            without: None,
            room: 0.0,
            pan: V3::ZERO,
        }
    }

    /// Puts the birds, their threads and their light into the world.
    pub fn enter(self, world: &mut World<'_>) {
        let t = world.t;
        let eye = world.camera.eye;
        let camera = world.camera;
        let forward = camera.forward;
        self.shine(world);
        let Self {
            now,
            around,
            seats,
            power,
            thread,
            teams,
            without,
            room,
            pan,
            ..
        } = self;
        // Birds that are more than a few pixels large show their feathers. They fade in while
        // they come closer.
        let large = 26.0 * camera.size[1] as f32 / 1080.0;
        let near = 0.5 * camera.focal / large;
        let (wide, high) = (camera.size[0] as f32 + 200.0, camera.size[1] as f32 + 200.0);
        let feathered = move |at: V3| {
            let p = camera.project(at);
            let seen = (room.max(0.25)..near).contains(&p.z)
                && (-200.0..wide).contains(&p.x)
                && (-200.0..high).contains(&p.y);
            if seen {
                ramp(near, 0.8 * near, p.z)
            } else {
                0.0
            }
        };
        let close: Vec<Pose> = seats
            .par_iter()
            .enumerate()
            .map(|(j, seat)| (j, seat, feathered(seat.at)))
            .filter(|(j, _, solid)| *solid > 0.0 && Some(*j) != without)
            .map(|(j, seat, solid)| Pose {
                way: seat.way - pan,
                solid,
                ..dressed(j, seat.at, course(j, &around), t)
            })
            .collect();
        world.birds.extend(close);
        world.batches.push(Batch::new(BIRDS, move |j, out| {
            if Some(j) == without {
                return;
            }
            let Seat { at, way } = seats[j];
            let id = j as u32;
            let z = (at - eye).dot(forward);
            let team = teams[team_of(j)];
            let c = light(TOP, j).map(|c| c * team);
            let [there, held] = now.thread(j);
            if thread > 0.0 && there > 0.0 && held > 0.0 {
                const PARTS: usize = 3;
                let end = at.lerp(now.knot(j), there);
                let tight = ramp(TAUT - 0.35, TAUT, now.t);
                let hang = (1.0 - tight) * 5.0;
                let hum = 1.0 + 7.0 * flash(TAUT, 0.12, now.t);
                let c = c.map(|c| c * thread * held * hum);
                let radius = 0.010 + 0.00030 * z.max(0.0);
                let point = |k: f32| at.lerp(end, k) - V3::UP * (hang * 4.0 * k * (1.0 - k));
                for n in 0..PARTS {
                    out.push(Stroke::link(n, PARTS, |k| (point(k), radius, c)));
                }
            }
            let solid = feathered(at);
            if z < room.max(0.3) || solid >= 1.0 {
                return;
            }
            let power = power * (1.0 - solid);
            let c = gilded(c, team, t);
            let star = now.star(j);
            if t > STARS && (star > 0.0 || way.length() > 0.5) {
                heavenly(
                    out,
                    j,
                    [at - way, at],
                    [z / camera.focal, power, star],
                    c,
                    t,
                );
                return;
            }
            // Too fast for wings: a streak.
            let fast = ramp(0.35, 0.65, way.length());
            let seen = way - pan;
            let shine = (t * (0.8 + hash(id)) + hash(id ^ 3) * 9.0)
                .sin()
                .max(0.0)
                .powi(12);
            let power = power * (0.6 + 7.8 * shine * hash(id ^ 9).powi(3));
            let radius = 0.040 + 0.00022 * z;
            let c = c.map(|c| c * power);
            if fast > 0.0 {
                let c = c.map(|c| c * 0.9 * fast);
                out.push(Stroke::line(at - seen, at, radius, c));
            }
            if fast >= 1.0 {
                return;
            }
            let c = c.map(|c| c * (1.0 - fast));
            let ahead = (way * (1.0 / SHUTTER) + own_look(id) * 1.5).normalize();
            let flap = (t * (26.0 + 9.0 * hash(id ^ 5)) + hash(id) * TAU).sin();
            glyph(out, at, ahead, flap, 0.36, radius, c);
        }));
    }

    /// One lamp for every team.
    fn shine(&self, world: &mut World) {
        const SAMPLES: usize = 12;
        for team in TEAMS.iter() {
            let n = team.birds.len();
            let seats: [V3; SAMPLES] =
                std::array::from_fn(|k| self.seats[team.birds.start + k * n / SAMPLES].at);
            let share = 1.0 / SAMPLES as f32;
            let at = seats.iter().fold(V3::ZERO, |sum, s| sum + *s * share);
            // A crowd that is far apart lights everything a little and nothing much.
            let wide = seats.iter().map(|s| (*s - at).length()).sum::<f32>() * share;
            let c = FAMILIES[team.family];
            let c: [f32; 3] = std::array::from_fn(|k| lerp(c[k], [1.0, 0.72, 0.45][k], 0.25));
            world.lamps.push(Lamp {
                halo: 0.012,
                ..lamp(
                    at,
                    c,
                    0.18 * self.lamps * (n as f32).powf(0.9),
                    14.0f32.max(wide * 1.1),
                )
            });
        }
    }
}

/// The light of the moon turns them all into gold: the color `c` of a bird at the second
/// `t`, when gold is as bright as `power`.
fn gilded(c: [f32; 3], power: f32, t: f32) -> [f32; 3] {
    const GOLD: [f32; 3] = [1.0, 0.68, 0.34];
    let warm = 0.72 * ramp(IGNITION, IGNITION + 0.5, t);
    std::array::from_fn(|k| lerp(c[k], power * GOLD[k], warm))
}

/// A bird on its way into the sky: smaller and whiter, until it twinkles. `pixel` is the
/// size of a pixel at its distance, `power` its light as a bird, `star` how much of a star
/// it is.
fn heavenly(
    out: &mut Vec<Stroke>,
    j: usize,
    [a, b]: [V3; 2],
    [pixel, power, star]: [f32; 3],
    color: [f32; 3],
    t: f32,
) {
    let id = j as u32;
    let light = HEAVEN[j].light;
    let twinkle = 1.0 + 0.5 * (t * (4.0 + 5.0 * hash(id ^ 0x0b)) + hash(id) * TAU).sin();
    let radius = pixel * lerp(1.0, 0.85 + 0.40 * light.sqrt(), star);
    // The faster it is, the thinner is its light.
    let long = (b - a).length() / pixel;
    let thin = 1.6 / (1.6 + long);
    let power = lerp(power * 1.5 * thin, light * 1.7 * twinkle, star);
    let white = [1.0, 0.94, 0.86];
    let c: [f32; 3] = std::array::from_fn(|k| lerp(color[k], white[k], 0.75 * star) * power);
    out.push(Stroke::line(a, b, radius, c));
    if light > 0.75 && star > 0.6 {
        // The brightest ones have rays.
        let long = pixel * 9.0 * light.min(2.0) * twinkle * ramp(0.6, 1.0, star);
        for way in [v3(1.0, 0.0, 0.0), V3::UP] {
            for sign in [-1.0, 1.0] {
                out.push(Stroke {
                    a: b,
                    b: b + way * (sign * long),
                    radius: [pixel * 0.9, pixel * 0.5],
                    color: [c.map(|c| c * 0.35), [0.0; 3]],
                    ends: [None; 2],
                });
            }
        }
    }
}

/// Where a hovering bird looks.
fn own_look(id: u32) -> V3 {
    let turn = hash(id ^ 5) * TAU;
    v3(turn.cos(), 0.35, turn.sin()).normalize()
}

/// A bird turns over this many steps, of this many seconds each.
const TURN: usize = 13;
const STEP: f32 = 0.06;

/// The plan at all the steps of a turn, with one more at both ends.
fn around(t: f32, rate: f32) -> [Plan; TURN + 2] {
    let middle = 0.5 * (TURN + 1) as f32;
    std::array::from_fn(|k| Plan::new(t + (k as f32 - middle) * STEP * rate))
}

/// Where bird `j` points, and how fast it is. It turns softly: it knows a moment before
/// where it will fly, and needs a moment longer to come around.
fn course(j: usize, around: &[Plan; TURN + 2]) -> (V3, f32) {
    let own = own_look(j as u32);
    let at = around.each_ref().map(|plan| plan.bird(j));
    let (mut ahead, mut speeds, mut all) = (V3::ZERO, 0.0, 0.0);
    for k in 0..TURN {
        let velocity = (at[k + 2] - at[k]) * (0.5 / STEP);
        let speed = velocity.length();
        let flies = ramp(2.0, 9.0, speed);
        let weight = ((k + 1) as f32 / (TURN + 1) as f32 * PI).sin().powi(2);
        ahead += (own * (1.0 - flies) + velocity * (flies / speed.max(0.01))) * weight;
        speeds += speed * weight;
        all += weight;
    }
    let ahead = ahead * (1.0 / all);
    // The more it has to turn back, the shorter is the sum. Then it rears up.
    let rears = V3::UP * (0.9 * (1.0 - ahead.length()));
    ((ahead + rears).normalize(), speeds / all)
}

/// Bird `j` with all its feathers.
fn dressed(j: usize, at: V3, (ahead, speed): (V3, f32), t: f32) -> Pose {
    let id = j as u32;
    let hovers = 1.0 - ramp(1.0, 5.0, speed);
    let rate = 4.4 + 1.6 * hash(id ^ 6);
    let ahead = ahead + V3::UP * (0.3 * hovers);
    Fly {
        at,
        velocity: ahead,
        roll: 0.25 * (t * (1.0 + hash(id)) + hash(id ^ 7) * TAU).sin(),
        beat: t * rate + hash(id),
        rate,
        power: lerp(0.95, 0.75, hovers),
        fan: lerp(0.15, 0.6, hovers),
        look: [0.25 * spread(id ^ 8), -0.2 * hovers],
        plumage: colored(gilded(FAMILIES[family(TOP, j)], 1.0, t)),
        glow: 0.9,
        ..Default::default()
    }
    .pose()
}

/// How fast the air takes the speed from a drop, per second.
const DRAG: f32 = 0.55;

/// Water that runs off a stone while the birds pull it out of the plain. `rate` drops
/// leave it every second.
pub fn pouring<'a>(piece: usize, rate: f32, t: f32) -> Batch<'a> {
    /// How long a drop falls at most.
    const FALL: f32 = 2.4;
    /// Drops leave in bunches of this many.
    const BUNCH: usize = 32;
    let whole = &PIECES[piece];
    let stone = &MOON.stones[whole.stone];
    let rest = whole.rest;
    let bottom = stone
        .at
        .iter()
        .map(|at| rest.at.y + rest.turned.out(*at - stone.center).y)
        .fold(f32::MAX, f32::min);
    let every = BUNCH as f32 / rate;
    let from = (((t - FALL).max(whole.lift)) / every).ceil() as usize;
    let to = (t / every).floor() as usize;
    let count = if t > whole.lift {
        (to + 1).saturating_sub(from)
    } else {
        0
    };
    Batch::new(count, move |n, out| {
        let start = (from + n) as f32 * every;
        let placed = whole.at(start, &moon_frame(start));
        let base = (bottom + placed.at.y - rest.at.y).max(0.0);
        // It gets less when the stone hangs in the air.
        let dry = (-(bottom + placed.at.y - rest.at.y).max(0.0) / 9.0).exp();
        let age = t - start;
        for k in 0..BUNCH {
            let id = ((from + n) * BUNCH + k) as u32 ^ (piece as u32 * 77_713);
            if hash(id ^ 9) > dry {
                continue;
            }
            // Where the stone has just come out of the water, or its lowest edge.
            let found = (0..14u32).find_map(|round| {
                let id = id ^ (round * 0x0101_0101);
                let k = (hash(id) * stone.at.len() as f32) as usize;
                let local = stone.at[k] - stone.center;
                let at = placed.at + placed.turned.out(local);
                let high = at.y - base;
                let normal = placed.turned.out(stone.normal[k]);
                (at.y > 0.2 && high > 0.0 && hash(id ^ 1) < (-high / 2.6).exp())
                    .then(|| at + normal * 0.25)
            });
            let Some(at) = found else {
                continue;
            };
            let fall = |age: f32| {
                let slow = (1.0 - (-DRAG * age).exp()) / DRAG;
                let push = v3(bell(id ^ 3), 0.0, bell(id ^ 4)) * 0.35;
                at + push * slow - V3::UP * (9.8 * (age - slow) / DRAG)
            };
            let now = fall(age);
            if now.y < 0.0 {
                continue;
            }
            let before = fall((age - 0.075).max(0.0));
            let c = FAMILIES[(id % 7) as usize];
            let size = lerp(0.3, 1.7, hash(id ^ 5).powi(2));
            let light: [f32; 3] =
                std::array::from_fn(|n| ([0.050, 0.100, 0.118][n] + 0.030 * c[n]) * size);
            out.push(Stroke {
                a: before,
                b: now,
                radius: [0.020 * size, 0.050 * size],
                color: [light.map(|c| c * 0.3), light],
                ends: [None; 2],
            });
        }
    })
}

/// The white line where a stone breaks through the water.
pub fn foam<'a>(placed: &Placed, t: f32) -> Batch<'a> {
    let stone = &MOON.stones[placed.stone];
    let placed = *placed;
    Batch::new(stone.at.len(), move |k, out| {
        let at = placed.at + placed.turned.out(stone.at[k] - stone.center);
        if at.y.abs() > 0.45 {
            return;
        }
        let normal = placed.turned.out(stone.normal[k]);
        let id = k as u32;
        let boil = hash(id ^ ((t * 12.0) as u32 * 911)).powi(2);
        let away = 0.3 + 1.5 * hash(id ^ ((t * 5.0) as u32 * 13));
        let at = v3(
            at.x + normal.x * away,
            0.12 + 0.5 * boil,
            at.z + normal.z * away,
        );
        out.push(Stroke::point(
            at,
            0.35 + 0.9 * hash(id ^ 3),
            [0.030, 0.062, 0.072].map(|c| c * boil * 1.5),
        ));
    })
}

/// Spray over the water where a stone was, `wide` meters around `at`.
pub fn spray<'a>(at: V3, wide: f32, from: f32, to: f32, t: f32) -> Batch<'a> {
    Batch::new(90, move |i, out| {
        let id = i as u32 * 7 + 11;
        let start = lerp(from, to, hash(id));
        let age = t - start;
        let life = 2.6;
        if !(0.0..life).contains(&age) {
            return;
        }
        let turn = hash(id ^ 1) * TAU;
        let far = wide * hash(id ^ 2).sqrt();
        let up = 0.6 + 1.6 * age;
        let place = v3(
            at.x + turn.cos() * (far + age),
            up,
            at.z + turn.sin() * (far + age),
        );
        let k = ramp(0.0, 0.4, age) * (1.0 - ramp(0.6, life, age));
        out.push(Stroke::point(
            place,
            1.8 + 2.4 * age,
            [0.010, 0.021, 0.026].map(|c| c * k),
        ));
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{ASSEMBLY, HUSH};

    #[test]
    fn birds_turn_softly() {
        let (mut turns, mut hard) = (0, 0);
        let mut worst: f32 = 0.0;
        let mut before: Option<Vec<V3>> = None;
        for frame in 0..=((HUSH - ASSEMBLY) * 30.0) as usize {
            let plans = around(ASSEMBLY + frame as f32 / 30.0, 1.0);
            let now: Vec<V3> = (0..BIRDS)
                .step_by(1009)
                .map(|j| course(j, &plans).0)
                .collect();
            for (a, b) in before.iter().flatten().zip(&now) {
                let angle = a.dot(*b).clamp(-1.0, 1.0).acos();
                worst = worst.max(angle);
                turns += 1;
                hard += usize::from(angle > 0.6);
            }
            before = Some(now);
        }
        assert!(hard * 1000 < turns, "{hard} of {turns}, worst {worst}");
    }
}
