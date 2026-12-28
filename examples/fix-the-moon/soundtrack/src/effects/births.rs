//! How birds are born. The first seven whirl up and wind their threads into a trunk. Then
//! every bird calls its own seven: with each note a spark of light pops out of it, and opens
//! small wings on its way.

use std::f32::consts::TAU;

use super::Foley;
use super::swarm::TUNE;
use crate::action::{births, lift};
use crate::clock::LEVELS;
use crate::dsp::{Biquad, Rng, SR, db, fade, hertz, mix, repitch, samples, semitones, smooth};
use crate::foley::{bend, chip, crumbs, glass, highpassed, panned, piece};
use crate::mixer::{Stem, at, wobble};
use crate::sample::Stereo;
use crate::wings::{Flyer, Motion};

/// Where the seven sit around the first bird, in turns. 0 is next to the listener.
const SEATS: [f32; 7] = [-0.14, 0.41, -0.29, 0.28, -0.42, 0.15, 0.0];

/// A bird that calls: its number in its level, its side, and how many meters away it is.
type Caller = (usize, f32, f32);

/// The seven, seen from the front.
const SEVEN: [Caller; 7] = [
    (0, 0.48, 2.2),
    (1, -0.48, 2.4),
    (2, 0.12, 2.7),
    (3, -0.02, 2.2),
    (4, -0.44, 2.6),
    (5, 0.44, 2.8),
    (6, -0.35, 2.3),
];
/// Those of the forty-nine that are close to the camera in the crown.
const CROWN: [Caller; 14] = [
    (0, -0.1, 1.6),
    (4, -0.3, 2.5),
    (41, 0.8, 2.6),
    (1, 0.25, 2.7),
    (6, -0.82, 2.8),
    (40, 1.0, 2.8),
    (3, 0.0, 3.0),
    (36, 0.6, 3.0),
    (2, 0.5, 3.1),
    (5, -0.4, 3.1),
    (26, -0.5, 3.9),
    (27, -0.7, 4.1),
    (44, -0.9, 5.0),
    (45, -1.0, 5.5),
];

/// The sounds of a birth, one for every note of the call.
struct Sparks {
    pops: Vec<Stereo>,
    glints: Vec<Vec<f32>>,
    flames: Vec<Vec<f32>>,
}

impl Foley<'_> {
    /// The seven leave their seats one after the other and circle once around the first bird
    /// while they rise. Their threads, each with a tone of its own, are wound into one. All
    /// of it runs into the first beat of the tree.
    pub(super) fn whirl(&self, stem: &mut Stem, rng: &mut Rng) {
        let lib = self.lib;
        let end = LEVELS[0];
        let drops = self.drops();
        for i in 0..7 {
            // No flock is as regular as a picture.
            let from = lift(i) + [0.0, -0.012, 0.018, 0.03, -0.027, 0.01, 0.024][i];
            let way = |t: f32| ((t - from) / (end + 0.02 - from)).clamp(0.0, 1.2);
            let turn = |t: f32| TAU * (SEATS[i] + way(t).powf(1.2));
            let path = |t: f32| {
                let (sin, cos) = turn(t).sin_cos();
                let wide = mix(1.9, 1.2, way(t));
                [
                    wide * sin,
                    0.2 + 0.8 * way(t),
                    mix(3.0, 2.5, way(t)) - wide * cos,
                ]
            };
            // One hears the bird that passes in front, the others are air around it.
            let force = |t: f32| {
                let ahead = turn(t).cos().max(0.0).powf(3.0);
                mix(0.45, 0.95, ahead) * smooth(end + 0.12, end - 0.03, t)
            };
            let rate = |t: f32| 1.1 + 0.12 * way(t);
            let bird = Flyer {
                size: rng.range(0.7, 0.95),
                rate: rng.range(7.4, 8.6),
                db: [-12.0, -16.0, -15.0, -14.5, -16.5, -12.5, -10.5][i] + 2.0,
            };
            self.wings.fly(
                stem,
                bird,
                (from, end + 0.15),
                Motion { rate, force, path },
                at(0.0).plain(-22.0),
                rng,
            );
            let side = turn(from).sin();
            let foot = drops[[9, 2, 6, 4, 10, 8, 3][i]]
                .clone()
                .repitch([1.5, 1.7, 1.6, 1.9, 1.45, 1.75, 1.35][i]);
            stem.put(
                &foot,
                at(from + 0.012)
                    .db(-30.0 - 2.0 * path(from)[2])
                    .pan(0.8 * side)
                    .plain(-4.0),
            );
            // The thread. The seven tones meet in two, an octave apart.
            let start = [76.0, 100.0, 81.0, 98.0, 88.0, 93.0, 90.0][i];
            let goal = if start > 89.0 { 95.0 } else { 83.0 };
            let long = end - from;
            let mut tone = bend(&glass(lib, start, 1.4, 0.02, 0.02), |t| {
                semitones((goal - start) * (t / long).min(1.0).powf(1.3))
            });
            tone.truncate(samples(long));
            // It trembles with the wings, faster and faster.
            let mut phase = i as f32 / 7.0;
            for (n, v) in tone.iter_mut().enumerate() {
                let k = n as f32 / SR / long;
                phase += mix(7.0, 22.0, k * k) / SR;
                *v *= db(mix(-9.0, 0.0, k)) * (0.66 + 0.34 * (TAU * phase).sin());
            }
            fade(&mut tone, 0.04, 0.012);
            stem.put(
                &panned(&tone, |t| 0.9 * turn(from + t).sin()),
                at(from).db(-27.0).plain(-9.0),
            );
            stem.put_mono(
                &chip(lib, [83.0, 86.0, 88.0, 90.0, 93.0, 95.0, 97.0][i], 0.5),
                at(from).db(-32.0).pan(0.8 * side).plain(-4.0),
            );
        }
        // The air that they stir.
        let air = lib
            .get("earshot/whoosh-soft.mp3")
            .peak_at(0.0)
            .repitch(0.95)
            .filter(&[Biquad::highpass(500.0, 0.7)])
            .fade(0.1, 0.12);
        let peak = air.onset().max(0.2);
        let spin = |t: f32| (TAU * (1.4 * t).powf(1.3)).sin();
        stem.put(
            &panned(&air.mid(), spin),
            at(end - 0.12 - peak).db(-24.0).plain(-12.0),
        );
    }

    fn sparks(&self, rng: &mut Rng) -> Sparks {
        // The tones of the three pops are at 825, 1039 and 1109 Hz.
        let pops = [("pop-1", 825.0), ("pop-2", 1039.0), ("pop-4", 1109.0)];
        let pop = |(i, midi): (usize, &f32)| {
            let (name, hz) = pops[i % 3];
            let speed = hertz(*midi - 12.0) / hz;
            piece(
                self.lib,
                &format!("game-sounds/opengameart/{name}.mp3"),
                speed,
                0.06,
            )
            .filter(&[Biquad::highpass(500.0, 0.7)])
            .peak_at(0.0)
        };
        let match_ = self.lib.hit("earshot/match-light.mp3").mid();
        Sparks {
            pops: TUNE.iter().chain(&TUNE).enumerate().map(pop).collect(),
            glints: TUNE
                .iter()
                .map(|midi| chip(self.lib, *midi, 0.35))
                .collect(),
            flames: crumbs(&match_, 14, (0.04, 0.13), rng)
                .into_iter()
                .map(|x| highpassed(x, 1400.0))
                .collect(),
        }
    }

    /// Two small wings open like a fan.
    fn opening(silk: &[Vec<f32>], rng: &mut Rng) -> Vec<f32> {
        let mut out = vec![0.0; samples(0.4)];
        let mut late = 0.0;
        for (i, level) in [-9.0, -4.0, 0.0, -2.0, -7.0].into_iter().enumerate() {
            let mut feather = highpassed(
                repitch(
                    &silk[rng.below(silk.len())],
                    (1.3 + 0.22 * i as f32) * rng.range(0.9, 1.15),
                ),
                900.0,
            );
            fade(&mut feather, 0.006, 0.02);
            for (o, v) in out[samples(late)..].iter_mut().zip(&feather) {
                *o += v * db(level);
            }
            late += rng.range(0.022, 0.04);
        }
        out
    }

    /// The first forty-nine, in front of the listener.
    pub(super) fn first_births(&self, stem: &mut Stem) {
        self.births(stem, LEVELS[0], &SEVEN, -13.5, 401);
    }

    /// The next three hundred, all around.
    pub(super) fn crown_births(&self, stem: &mut Stem) {
        self.births(stem, LEVELS[1], &CROWN, -12.0, 426);
    }

    /// Every caller sings the whole call at once: one note for each of its seven, and with the
    /// note the spark leaves.
    fn births(&self, stem: &mut Stem, start: f32, callers: &[Caller], loud: f32, seed: u64) {
        let mut rng = Rng::new(seed);
        let sparks = self.sparks(&mut rng);
        let silk = self.silk(&mut rng);
        let lists = [
            &self.birds.songs,
            &self.birds.falls,
            &self.birds.songs,
            &self.birds.small,
        ];
        for (b, &(number, pan, far)) in callers.iter().enumerate() {
            let list = lists[b % 4];
            let voice = &list[(b * 3) % list.len()];
            let up = [0.0, 0.0, 12.0, 0.0, -5.0, 7.0, 0.0][b % 7];
            let level = loud - 24.0 * (far / 1.6).log10();
            let send = -13.0 + 1.6 * far;
            for (i, late) in births(number).into_iter().enumerate() {
                let time = start + late;
                let sound = voice.at_note(
                    TUNE[i] + up + wobble(&mut rng, 0.12),
                    rng.range(0.34, 0.48),
                    rng.range(0.4, 0.8),
                    &mut rng,
                );
                // Only the seven next to the listener sing, the others are light.
                if b < 7 {
                    stem.put_mono(
                        &sound,
                        at(time)
                            .db(level - 3.0 + wobble(&mut rng, 1.5))
                            .pan(pan + wobble(&mut rng, 0.05))
                            .plain(send),
                    );
                }
                // The spark flies outwards, seven ways from every bird.
                let side = (pan + 0.11 * (i as f32 - 3.0)).clamp(-1.0, 1.0);
                // Dry: with the echo of the plain they would be shots. And only some of them pop,
                // or they would melt into a buzz.
                let clear = (i + 2 * b) % 3 == 0 && far < 3.2;
                let spot = at(time)
                    .db(level + if clear { 0.0 } else { -12.0 } + wobble(&mut rng, 1.5))
                    .pan(side)
                    .plain(-24.0)
                    .sky(-20.0);
                if clear || far < 3.2 {
                    stem.put(&sparks.pops[(i + 7 * (b % 2) + b) % 14], spot.db(1.0));
                }
                stem.put_mono(
                    &sparks.flames[rng.below(sparks.flames.len())],
                    spot.db(-7.0),
                );
                if clear {
                    stem.put_mono(&sparks.glints[i], spot.db(-17.0).plain(-6.0));
                }
                // Its wings open on the way, like those of the first bird, but quick and small.
                let wing = Self::opening(&silk, &mut rng);
                let way = |t: f32| (side + 0.6 * side.signum() * t).clamp(-1.0, 1.0);
                stem.put(
                    &panned(&wing, way),
                    spot.pan(0.0).starting(time + 0.04).db(-7.0),
                );
            }
        }
    }
}
