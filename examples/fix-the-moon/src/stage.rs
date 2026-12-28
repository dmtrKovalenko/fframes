//! The stage: where the stones are, what the sky looks like, and an empty world to start
//! every shot from.

use std::f32::consts::TAU;

use crate::{
    clock::{ALL_RISE, ASSEMBLY, BURST, CLOUDS, HOME, HUSH, LEVELS, REVEAL, SNAP, STREAM},
    light::{
        camera::Camera,
        post::Finish,
        scene::{Gold, Haze, World},
        sky::Sky,
        stone::Placed,
    },
    math::{Frame3, V3, direction, hash, lerp, ramp, spread, v3},
    moon::MOON,
};

/// The middle of the moon.
pub const MOON_AT: V3 = v3(0.0, 96.0, -135.0);

/// Where the first bird falls onto the water, and where the tree grows.
pub const ROOT: V3 = v3(-30.0, 0.0, 20.0);

/// The far side of the moon still hangs in the sky, an empty shell.
pub fn hangs(stone: usize) -> bool {
    let s = &MOON.stones[stone];
    let d = s.center.normalize();
    s.ring >= 8 || (s.ring == 7 && !(d.x > 0.10 && d.y < 0.62))
}

/// Where the stones are before the swarm comes. The largest fallen ones have their places,
/// the small ones lie around them. What still hangs in the sky floats a little, until the
/// tree is grown.
pub fn broken(t: f32) -> Vec<Placed> {
    // Meters to the right and to the north.
    const PLACES: [(f32, f32); 22] = [
        (-74.0, 42.0),
        (88.0, 66.0),
        (-128.0, 150.0),
        (56.0, 214.0),
        (168.0, 128.0),
        (-46.0, 262.0),
        (128.0, 330.0),
        (-206.0, 60.0),
        (-178.0, 330.0),
        (262.0, 240.0),
        (24.0, 420.0),
        (112.0, -30.0),
        (-104.0, -36.0),
        (-290.0, 250.0),
        (210.0, 440.0),
        (-60.0, 520.0),
        (-230.0, -70.0),
        (210.0, 20.0),
        (90.0, 600.0),
        (-300.0, 480.0),
        (-36.0, 118.0),
        (40.0, 104.0),
    ];
    let mut order: Vec<usize> = (0..MOON.stones.len()).filter(|s| !hangs(*s)).collect();
    order.sort_by(|a, b| MOON.stones[*b].reach.total_cmp(&MOON.stones[*a].reach));
    let mut placed: Vec<Placed> = order
        .iter()
        .enumerate()
        .map(|(rank, stone)| {
            let reach = MOON.stones[*stone].reach;
            let id = rank as u32 * 13 + 5;
            let (x, north) = PLACES.get(rank).copied().unwrap_or_else(|| {
                let (px, pn) = PLACES[(hash(id) * 21.9) as usize];
                let away = 14.0 + 40.0 * hash(id ^ 3);
                let around = direction(id ^ 4);
                (px + around.x * away, pn + around.z * away)
            });
            let ahead = direction(id ^ 0x91);
            let sink = 0.16 + 0.30 * hash(id ^ 0x92);
            Placed {
                stone: *stone,
                at: v3(x, reach * sink, -north),
                turned: Frame3::facing(ahead, v3(spread(id), 1.0, spread(id ^ 9))),
                ember: 0.22,
            }
        })
        .collect();
    let moon = askew(1.0);
    let float = 1.0 - ramp(LEVELS[2], BURST - 0.5, t);
    placed.extend((0..MOON.stones.len()).filter(|s| hangs(*s)).map(|stone| {
        let center = MOON.stones[stone].center;
        let out = center.normalize();
        let id = stone as u32 * 7;
        let swing = |id: u32| float * (t * TAU / lerp(9.0, 16.0, hash(id)) + 6.0 * hash(id)).sin();
        let loose = center
            + out * (0.8 + 3.0 * hash(id) + 0.7 * swing(id ^ 4))
            + direction(id ^ 1) * (1.0 + 0.4 * swing(id ^ 5));
        Placed {
            stone,
            at: MOON_AT + moon.out(loose),
            turned: moon.turn(
                direction(id ^ 2),
                0.07 * spread(id ^ 3) + 0.022 * swing(id ^ 6),
            ),
            ember: 0.6,
        }
    }));
    placed
}

/// How the broken moon hangs, and how it turns back while it heals: 1 is broken, 0 whole.
pub fn askew(k: f32) -> Frame3 {
    Frame3::IDENTITY
        .turn(V3::UP, 0.80 * k)
        .turn(v3(0.0, 0.0, 1.0), 0.18 * k)
}

/// How far the wind has carried the clouds, measured in their height. It begins again
/// behind some of the cuts, so the clouds never get far away from the light that was
/// computed for them.
pub fn wind(t: f32) -> f32 {
    const GUSTS: [f32; 10] = [
        CLOUDS, REVEAL, SNAP, LEVELS[1], LEVELS[4], STREAM, ALL_RISE, ASSEMBLY, HUSH, HOME,
    ];
    let start = GUSTS.into_iter().rev().find(|s| t >= *s).unwrap_or(0.0);
    let speed = if t < HOME { 0.030 } else { 0.012 };
    speed * (t - start) - 0.10
}

pub fn night() -> Sky {
    Sky {
        zenith: [0.0035, 0.010, 0.024],
        horizon: [0.009, 0.032, 0.050],
        glow: [0.040, 0.13, 0.16],
        ambient: [0.012, 0.015, 0.030],
        moon: [0.0; 3],
        key: [0.17, 0.24, 0.31],
        cleared: 0.0,
        front: 0.0,
        stars: 0.0,
        galaxy: 0.0,
        drift: 0.0,
    }
}

pub fn moonlit() -> Sky {
    Sky {
        zenith: [0.0065, 0.0095, 0.036],
        horizon: [0.022, 0.046, 0.088],
        glow: [0.0; 3],
        ambient: [0.018, 0.026, 0.055],
        moon: [0.155, 0.135, 0.125],
        key: [0.020, 0.030, 0.042],
        cleared: 9.0,
        front: 0.0,
        stars: 0.55,
        galaxy: 2.6,
        drift: 0.0,
    }
}

/// What every shot knows: the second, the number of the frame and the size of the picture.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    pub t: f32,
    pub frame: u32,
    pub size: [usize; 2],
}

impl Moment {
    /// The night over the flooded plain, with nothing alive in it.
    pub fn world<'a>(&self, camera: Camera) -> World<'a> {
        World {
            t: self.t,
            camera,
            focus: 100.0,
            aperture: 0.0,
            sky: Sky {
                drift: wind(self.t),
                ..night()
            },
            haze: Haze {
                thick: 0.0015,
                height: 46.0,
                mist: 0.010,
                mist_height: 9.0,
            },
            swell: 0.010,
            chop: 0.006,
            rings: Vec::new(),
            lamps: Vec::new(),
            stones: Vec::new(),
            birds: Vec::new(),
            gold: Gold::default(),
            moon_at: MOON_AT,
            batches: Vec::new(),
            lines: Vec::new(),
            finish: Finish {
                frame: self.frame,
                exposure: 2.0,
                ..Default::default()
            },
            shafts: 0.0,
        }
    }
}
