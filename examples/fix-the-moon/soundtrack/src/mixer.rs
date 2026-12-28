//! Places sounds in time and space. A stem collects them on one dry bus and on one bus for
//! every space, and the spaces answer when the stem is finished.

use crate::dsp::{Biquad, Rng, SR, Sweep, db, mix, read, samples};
use crate::sample::Stereo;
use crate::space::{Space, pan_gains};

const BUSES: usize = 5;
const DRY: usize = 0;
const ROOM: usize = 1;
const PLAIN: usize = 2;
const STAGE: usize = 3;
const SKY: usize = 4;

/// When, how loud and where. The levels of the spaces are relative to the sound itself.
#[derive(Debug, Clone, Copy)]
pub struct Spot {
    at: f32,
    gain: f32,
    pan: f32,
    width: f32,
    sends: [f32; BUSES],
}

/// A sound at `seconds`, in the middle, at its own level, without any space.
pub fn at(seconds: f32) -> Spot {
    Spot {
        at: seconds,
        gain: 1.0,
        pan: 0.0,
        width: 1.0,
        sends: [1.0, 0.0, 0.0, 0.0, 0.0],
    }
}

impl Spot {
    pub fn db(mut self, value: f32) -> Self {
        self.gain *= db(value);
        self
    }

    /// From -1 (left) to 1 (right).
    pub fn pan(mut self, value: f32) -> Self {
        self.pan = value.clamp(-1.0, 1.0);
        self
    }

    /// 0 folds a stereo sound to mono, 1 leaves it as it is.
    pub fn width(mut self, value: f32) -> Self {
        self.width = value;
        self
    }

    pub fn dry(self, level: f32) -> Self {
        self.send(DRY, level)
    }

    pub fn room(self, level: f32) -> Self {
        self.send(ROOM, level)
    }

    pub fn plain(self, level: f32) -> Self {
        self.send(PLAIN, level)
    }

    pub fn stage(self, level: f32) -> Self {
        self.send(STAGE, level)
    }

    pub fn sky(self, level: f32) -> Self {
        self.send(SKY, level)
    }

    fn send(mut self, bus: usize, level: f32) -> Self {
        self.sends[bus] = db(level);
        self
    }

    /// The same place and level at another time.
    pub fn starting(mut self, seconds: f32) -> Self {
        self.at = seconds;
        self
    }
}

/// The finished spaces, shared by everything.
#[derive(Debug)]
pub struct Spaces([Space; BUSES - 1]);

impl Spaces {
    pub fn build() -> Self {
        let ((room, plain), (stage, sky)) = rayon::join(
            || rayon::join(Space::room, Space::plain),
            || rayon::join(Space::stage, Space::sky),
        );
        Self([room, plain, stage, sky])
    }
}

#[derive(Debug)]
pub struct Stem {
    origin: usize,
    buses: [Stereo; BUSES],
}

impl Stem {
    /// A stem that holds the time between two moments (and whatever fits in there).
    pub fn between(from: f32, to: f32) -> Self {
        let n = samples(to - from);
        Self {
            origin: samples(from),
            buses: std::array::from_fn(|_| Stereo::silence(n)),
        }
    }

    /// Adds a sound. Its `lead` lands on the moment of the spot.
    pub fn put(&mut self, sound: &Stereo, spot: Spot) {
        let start = ((spot.at - sound.lead) * SR).round() as isize - self.origin as isize;
        let (left, right) = pan_gains(spot.pan);
        // A sound from the side also reaches the far ear, later and duller.
        let k = std::f32::consts::SQRT_2 * spot.gain;
        let (left, right) = (left * k, right * k);
        let late = (spot.pan.abs() * 0.000_3 * SR).round() as usize;
        let (late_l, late_r) = if spot.pan > 0.0 { (late, 0) } else { (0, late) };
        let dull = Biquad::high_shelf(3500.0, -9.0 * spot.pan.abs());
        let (mut dull_l, mut dull_r) = (dull, dull);
        let n = sound.len();
        let edge = self.buses[DRY].len() as isize;
        for i in 0..n + late {
            let to = start + i as isize;
            let get = |x: &[f32], late: usize| i.checked_sub(late).and_then(|i| x.get(i)).copied();
            let (l, r) = (
                get(&sound.l, late_l).unwrap_or(0.0),
                get(&sound.r, late_r).unwrap_or(0.0),
            );
            let mid = f32::midpoint(l, r);
            let mut l = mix(mid, l, spot.width) * left;
            let mut r = mix(mid, r, spot.width) * right;
            if spot.pan > 0.0 {
                l = dull_l.run(l);
            } else if spot.pan < 0.0 {
                r = dull_r.run(r);
            }
            if to < 0 || to >= edge {
                continue;
            }
            for (bus, &level) in self.buses.iter_mut().zip(&spot.sends) {
                if level > 0.0 {
                    bus.l[to as usize] += l * level;
                    bus.r[to as usize] += r * level;
                }
            }
        }
    }

    pub fn put_mono(&mut self, sound: &[f32], spot: Spot) {
        self.put(&Stereo::mono(sound.to_vec()), spot);
    }

    /// A sound that moves. `path` gives its place in meters (right, up, front) at every
    /// second of the film; pitch, level, side and air follow from the distance. The spot
    /// gives the time the sound starts, its level at one meter and the spaces.
    pub fn fly(&mut self, sound: &[f32], spot: Spot, path: impl Fn(f32) -> [f32; 3]) {
        const STEP: usize = 64;
        let place = |t: f32| {
            let [x, y, z] = path(t);
            let distance = (x * x + y * y + z * z).sqrt().max(0.35);
            (distance, x / distance, z / distance)
        };
        let start = (spot.at * SR) as isize - self.origin as isize;
        // The first sound needs a moment to arrive; the last one a moment longer.
        let reach = place(spot.at + sound.len() as f32 / SR)
            .0
            .max(place(spot.at).0);
        let total = sound.len() + samples(reach / 343.0);
        let (mut left, mut right) = (Sweep::default(), Sweep::default());
        let edge = self.buses[DRY].len() as isize;
        let mut i = 0;
        while i < total {
            let (t0, t1) = (spot.at + i as f32 / SR, spot.at + (i + STEP) as f32 / SR);
            let (a, b) = (place(t0), place(t1));
            let level = |d: f32| spot.gain / d.max(0.35);
            let (ga, gb) = (level(a.0), level(b.0));
            let (pa, pb) = (pan_gains(a.1), pan_gains(b.1));
            // Air and the head take the treble of far sounds and of sounds from behind.
            let air = (16_000.0 / (1.0 + a.0 / 35.0)) * if a.2 < 0.0 { 0.72 } else { 1.0 };
            for k in 0..STEP {
                let u = k as f32 / STEP as f32;
                let from = (i + k) as f64 - f64::from(mix(a.0, b.0, u) / 343.0 * SR);
                let x = read(sound, from) * std::f32::consts::SQRT_2;
                let gain = mix(ga, gb, u);
                let near = |g: f32| 1.0 - 0.75 * (1.0 - g * std::f32::consts::SQRT_2).max(0.0);
                let l = left.run(x * mix(pa.0, pb.0, u), air * near(pa.0), 0.7)[0];
                let r = right.run(x * mix(pa.1, pb.1, u), air * near(pa.1), 0.7)[0];
                let to = start + (i + k) as isize;
                if to < 0 || to >= edge {
                    continue;
                }
                for (bus, &send) in self.buses.iter_mut().zip(&spot.sends).skip(1) {
                    // The space hears a far sound almost as loud as a near one.
                    let g = send * (gain * spot.gain).sqrt();
                    if send > 0.0 {
                        bus.l[to as usize] += l * g;
                        bus.r[to as usize] += r * g;
                    }
                }
                self.buses[DRY].l[to as usize] += l * gain * spot.sends[DRY];
                self.buses[DRY].r[to as usize] += r * gain * spot.sends[DRY];
            }
            i += STEP;
        }
    }

    /// Changes the level over time, before the spaces answer.
    pub fn ride(mut self, gain: impl Fn(f32) -> f32) -> Self {
        let origin = self.origin;
        for bus in &mut self.buses {
            for x in [&mut bus.l, &mut bus.r] {
                for (i, v) in x.iter_mut().enumerate() {
                    *v *= gain((origin + i) as f32 / SR);
                }
            }
        }
        self
    }

    pub fn add(&mut self, other: &Self) {
        for (to, from) in self.buses.iter_mut().zip(&other.buses) {
            for (to, from) in [(&mut to.l, &from.l), (&mut to.r, &from.r)] {
                let (skip, start) = (
                    self.origin.saturating_sub(other.origin),
                    other.origin.saturating_sub(self.origin),
                );
                for (a, b) in to.iter_mut().skip(start).zip(from.iter().skip(skip)) {
                    *a += b;
                }
            }
        }
    }

    /// Adds the answers of the spaces to the dry sound. Below 15 Hz there is nothing to hear,
    /// only an offset that some recordings bring along.
    pub fn finish(self, spaces: &Spaces) -> Stereo {
        let [mut out, wet @ ..] = self.buses;
        for (space, send) in spaces.0.iter().zip(&wet) {
            let answer = space.apply(send);
            for (a, b) in out.l.iter_mut().zip(&answer.l) {
                *a += b;
            }
            for (a, b) in out.r.iter_mut().zip(&answer.r) {
                *a += b;
            }
        }
        out.filter(&[Biquad::highpass(15.0, 0.7)])
    }
}

/// A small random deviation, so that nothing repeats like a machine.
pub fn wobble(rng: &mut Rng, amount: f32) -> f32 {
    (rng.gauss() * amount).clamp(-2.5 * amount, 2.5 * amount)
}
