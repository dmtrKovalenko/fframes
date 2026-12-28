//! Pieces of the moon: torn out of the water, fitted together, and the last one.

use super::Foley;
use super::plain::GALE;
use crate::action::{AFTER, LEAK, REST, SLIDES, TURNS};
use crate::clock::{ALL_RISE, ASSEMBLY, CLICK, FALTER, HUSH, LIFT, LOCKS, lock};
use crate::dsp::{
    Biquad, Rng, SR, curve, db, filter, hertz, mix, peak, repitch, samples, scale, smooth,
};
use crate::foley::{
    bed, chip, crumbs, glass, highpassed, key, piece, resonate, scatter, sub, sweep,
};
use crate::mixer::{Stem, at, wobble};
use crate::sample::Stereo;
use crate::wings::{Crowd, FIRST, Flyer, Motion};

const RUBBLE: &str = "asset-library/Effects/Impacts/Rubble-Debris-Crash.ogg";
const STRIKE: &str = "asset-library/Effects/Weather/Thunder-Close-Strike.ogg";

impl Foley<'_> {
    /// A hammer that falls on concrete. Slowed down it is the hard edge of a very large stone,
    /// which small speakers need to show its weight.
    fn anvil(&self) -> Stereo {
        let hammer = self
            .lib
            .get("earshot/hammer-drop.mp3")
            .trimmed()
            .cut(0.0, 0.11);
        hammer
            .filter(&[Biquad::highpass(520.0, 0.7), Biquad::lowpass(7000.0, 0.7)])
            .peak_at(0.0)
    }

    /// A stone as large as a building comes loose, and the water runs off it.
    fn tear(&self, stem: &mut Stem, time: f32, size: f32, level: f32, pan: f32, rng: &mut Rng) {
        let lib = self.lib;
        let speed = 1.0 / size;
        let place = |late: f32, down: f32| at(time + late).db(level + down).pan(pan).plain(-12.0);
        // The crack, the weight, and what breaks off.
        let crack = lib
            .get(STRIKE)
            .cut(0.66, 1.9)
            .trimmed()
            .peak_at(0.0)
            .repitch(1.05 * speed.sqrt())
            .fade(0.0, 0.6);
        stem.put(&crack, place(0.0, -5.0));
        let slam = piece(
            lib,
            "game-sounds/opengameart/ground_slam-5.mp3",
            0.62 * speed,
            0.7,
        )
        .filter(&[Biquad::low_shelf(110.0, 4.0)])
        .peak_at(0.0);
        stem.put(&slam, place(0.0, -5.0));
        // The edge of it: hard, and loud enough for small speakers.
        let edge = self.anvil().repitch(0.36 * speed.sqrt()).fade(0.0, 0.2);
        stem.put(&edge, place(0.0, 2.0));
        let split = lib
            .get("asset-library/Effects/Impacts/Wood-Crack.ogg")
            .trimmed()
            .cut(0.0, 0.5)
            .peak_at(0.0)
            .repitch(0.5 * speed.sqrt())
            .filter(&[Biquad::highpass(260.0, 0.7)])
            .fade(0.0, 0.4);
        stem.put(&split, place(0.0, -2.0).width(1.5));
        // Roots that give way: a tree that falls, much slower.
        let rock = lib
            .get("earshot/tree-fall.mp3")
            .cut(1.6, 4.2)
            .peak_at(0.0)
            .repitch(0.6 * speed)
            .filter(&[Biquad::low_shelf(160.0, 4.0)])
            .fade(0.004, 1.5);
        stem.put(&rock, place(0.003, -6.0));
        let rubble = piece(lib, RUBBLE, 0.85 * speed, 4.4).peak_at(0.0);
        stem.put(&rubble, place(0.0, -3.5).width(1.4));
        let splinters = piece(lib, "game-sounds/opengameart/ice-2.mp3", 0.62 * speed, 1.6)
            .filter(&[Biquad::highpass(250.0, 0.7)])
            .peak_at(0.0);
        stem.put(&splinters, place(0.02, -10.0));
        // Debris that rains down again.
        let grit = crumbs(&lib.hit(RUBBLE).mid(), 12, (0.05, 0.2), rng);
        scatter(
            rng,
            (time + 0.5, time + 3.2 * size),
            |t| 9.0 * (-(t - time - 0.5) / (1.1 * size)).exp(),
            |rng, t| {
                let bit = repitch(&grit[rng.below(grit.len())], rng.log_range(0.7, 1.9));
                stem.put_mono(
                    &bit,
                    at(t)
                        .db(level - 15.0 + wobble(rng, 3.0))
                        .pan(pan + wobble(rng, 0.45))
                        .plain(-5.0),
                );
            },
        );
    }

    /// Water that pours off a rising stone: a wall of it, then streams, then drops.
    fn pour(
        &self,
        stem: &mut Stem,
        time: f32,
        seconds: f32,
        level: f32,
        (left, right): (f32, f32),
        rng: &mut Rng,
    ) {
        let lib = self.lib;
        let place = f32::midpoint(left, right);
        let falls = [
            ("earshot/waves-rocks.mp3", 0.4, -1.0, 0.0),
            (
                "asset-library/Soundscape/Mid/Mid-Rain-On-Canopy.ogg",
                6.0,
                -3.0,
                0.12,
            ),
            ("game-sounds/opengameart/ocean_wave-3.mp3", 0.6, -4.0, 0.0),
        ];
        for (name, offset, down, late) in falls {
            let shape = [
                (0.0, -34.0),
                (0.1, -9.0),
                (0.3, 0.0),
                (0.22 * seconds, -2.0),
                (0.55 * seconds, -10.0),
                (seconds, -30.0),
            ];
            let water = bed(&lib.get(name), seconds, offset)
                .each(|x| {
                    sweep(x, 0, 0.6, |t| {
                        curve(
                            &[
                                (0.0, 2500.0),
                                (0.35, 9000.0),
                                (0.5 * seconds, 6500.0),
                                (seconds, 3000.0),
                            ],
                            t,
                        )
                    });
                })
                .filter(&[Biquad::low_shelf(220.0, 4.0), Biquad::highpass(70.0, 0.7)])
                .shape(|t| db(curve(&shape, t)))
                .fade(0.01, 0.3);
            stem.put(
                &water,
                at(time + late)
                    .db(level + down)
                    .pan(place)
                    .width(1.4)
                    .plain(-13.0),
            );
        }
        // Heavy gushes that hit the plain.
        let gushes = [
            "game-sounds/opengameart/splash-3.mp3",
            "game-sounds/opengameart/splash-5.mp3",
            "earshot/splash-plunge.mp3",
            "game-sounds/opengameart/splash-2.mp3",
        ];
        scatter(
            rng,
            (time + 0.35, time + seconds),
            |t| 5.5 * (1.0 - 0.8 * (t - time) / seconds),
            |rng, t| {
                let gush = piece(lib, gushes[rng.below(4)], rng.log_range(0.42, 0.95), 1.5);
                let down = 3.0 + 9.0 * (t - time) / seconds;
                stem.put(
                    &gush,
                    at(t)
                        .db(level + 5.0 - down + wobble(rng, 2.5))
                        .pan(mix(left, right, rng.unit()))
                        .plain(-6.0),
                );
            },
        );
        self.drip(
            stem,
            (time + 0.45 * seconds, time + 1.05 * seconds),
            |t| 20.0 - 12.0 * (t - time) / seconds,
            |_| level - 4.0,
            right.max(-left),
            rng,
        );
    }
}

/// The largest piece breaks out of the plain. Then all the others.
pub fn lift(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(65);
    let mut stem = Stem::between(LIFT - 0.3, FALTER + 4.5);
    stem.put_mono(&sub(hertz(26.0), 1.2, 0.004, 1.0), at(LIFT).db(-6.0));
    stem.put_mono(&sub(hertz(38.0), 0.8, 0.003, 0.28), at(LIFT).db(-9.0));
    let blast = piece(lib, "earshot/explosion-huge.mp3", 0.8, 3.6)
        .filter(&[Biquad::lowpass(2600.0, 0.6)])
        .peak_at(0.0);
    stem.put(&blast, at(LIFT).db(-7.0).plain(-14.0));
    f.tear(&mut stem, LIFT, 1.25, -1.5, 0.0, &mut rng);
    f.pour(&mut stem, LIFT + 0.1, 5.2, -11.0, (-0.9, 0.9), &mut rng);
    // It groans on its way up.
    for (name, time, speed, level, pan) in [
        ("earshot/swing-creak.mp3", 65.9, 0.19, -14.0, -0.2),
        ("earshot/door-creak.mp3", 67.1, 0.17, -14.0, 0.25),
        ("earshot/bed-creak.mp3", 68.7, 0.2, -16.0, 0.0),
    ] {
        let slow = piece(lib, name, speed, 2.2).mid();
        let mut groan = resonate(
            &slow,
            &[
                (46.2, 0.8, 0.0),
                (69.3, 0.6, -2.0),
                (110.0, 0.5, -4.0),
                (185.0, 0.3, -8.0),
            ],
            0.5,
        );
        filter(&mut groan, &[Biquad::highpass(36.0, 0.7)]);
        let gain = 1.0 / peak(&groan).max(1e-6);
        scale(&mut groan, gain);
        crate::dsp::fade(&mut groan, 0.15, 0.6);
        stem.put_mono(&groan, at(time).db(level).pan(pan).plain(-8.0));
    }
    // All rise: one near, the others all over the plain.
    stem.put_mono(&sub(hertz(23.0), 1.0, 0.004, 0.8), at(ALL_RISE).db(-8.0));
    for (late, size, level, pan) in [
        (0.0, 1.15, -1.5, 0.1),
        (0.21, 0.95, -9.0, -0.75),
        (0.4, 1.0, -9.5, 0.7),
        (0.66, 0.85, -12.0, -0.4),
        (0.86, 0.9, -12.0, 0.9),
    ] {
        f.tear(&mut stem, ALL_RISE + late, size, level, pan, &mut rng);
    }
    f.pour(
        &mut stem,
        ALL_RISE + 0.08,
        3.6,
        -11.5,
        (-1.0, 1.0),
        &mut rng,
    );
    // When one bird falters, everything else moves away.
    stem.ride(|t| {
        db(curve(
            &[
                (FALTER - 0.05, 0.0),
                (FALTER + 0.18, -17.0),
                (72.5, -21.0),
                (75.0, -40.0),
            ],
            t,
        ))
    })
}

/// Fourteen stones find their places. Each lands on a note of the call.
pub fn assembly(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(75);
    let mut stem = Stem::between(ASSEMBLY - 1.0, HUSH + 3.0);
    let thuds: Vec<Stereo> = [
        ("game-sounds/opengameart/ground_slam-5.mp3", 0.75),
        ("game-sounds/opengameart/ground_slam-4.mp3", 0.7),
        ("game-sounds/opengameart/ground_slam-2.mp3", 0.66),
        ("game-sounds/opengameart/ground_slam-1.mp3", 0.7),
    ]
    .iter()
    .map(|&(name, speed)| piece(lib, name, speed, 0.7))
    .collect();
    let edges: Vec<Stereo> = (0..5)
        .map(|i| {
            piece(
                lib,
                &format!("game-sounds/impact-sounds/impactMining_00{i}.mp3"),
                0.62,
                0.6,
            )
        })
        .collect();
    let hammer = f.anvil();
    let ground = lib
        .get("earshot/land-concrete.mp3")
        .trimmed()
        .cut(0.0, 0.2)
        .filter(&[Biquad::highpass(240.0, 0.7)])
        .peak_at(0.0);
    let grit = crumbs(&lib.hit(RUBBLE).mid(), 14, (0.03, 0.12), &mut rng);
    // A saw, and gravel, both much slower: stone that rubs on stone.
    let saw = lib.get("game-sounds/opengameart/sawing-1.mp3").mid();
    let pebbles = lib.hit("earshot/step-pebbles.mp3").mid();
    let scrape: Vec<f32> = bed(&Stereo::mono(repitch(&saw, 0.4)), 2.4, 0.2)
        .mid()
        .iter()
        .zip(bed(&Stereo::mono(repitch(&pebbles, 0.6)), 2.4, 0.0).mid())
        .map(|(a, b)| 0.9 * a + 0.4 * b)
        .collect();
    for i in 0..LOCKS {
        let time = lock(i);
        let k = i as f32 / (LOCKS - 1) as f32;
        let last = i + 1 == LOCKS;
        let note = [45.0, 50.0, 52.0, 54.0, 57.0, 55.0, 52.0][i % 7] - 12.0;
        // From the edge of the moon to its middle.
        let pan = [
            -0.7, 0.65, -0.5, 0.55, -0.62, 0.45, -0.35, 0.5, -0.45, 0.35, -0.3, 0.25, -0.15, 0.0,
        ][i];
        let level = mix(-13.0, -6.5, k) + if last { 1.5 } else { 0.0 };
        // It falls towards its place and pushes the air ahead.
        // Just before it lands there is nothing in the way.
        let still = |t: f32| 1.0 - 0.75 * smooth(-0.075, -0.03, t) * smooth(0.08, 0.0, t);
        let air = lib
            .get("earshot/whoosh-heavy.mp3")
            .peak_at(0.0)
            .repitch(0.72 + 0.03 * (i % 3) as f32)
            .lead(0.44 / 0.75)
            .fade(0.2, 0.1);
        let air = air.shape(|t| still(t - 0.44 / 0.75 - 0.05));
        stem.put(
            &air,
            at(time - 0.05).db(level - 8.5).pan(pan * 1.3).sky(-14.0),
        );
        // One edge touches first, and the stone slides home.
        let mut slide: Vec<f32> = scrape
            .iter()
            .skip(samples(0.14 * i as f32))
            .take(samples(0.24))
            .copied()
            .collect();
        sweep(&mut slide, 1, 0.8, |t| {
            curve(&[(0.0, 1300.0), (0.24, 420.0)], t)
        });
        for (n, v) in slide.iter_mut().enumerate() {
            *v *= db(curve(
                &[
                    (0.0, -14.0),
                    (0.03, -6.0),
                    (0.17, -3.0),
                    (0.2, -20.0),
                    (0.24, -40.0),
                ],
                n as f32 / SR,
            ));
        }
        crate::dsp::fade(&mut slide, 0.012, 0.006);
        stem.put_mono(
            &slide,
            at(time - 0.236).db(level - 5.0).pan(pan * 1.1).sky(-12.0),
        );
        let first = edges[(i + 2) % 5]
            .clone()
            .repitch(1.5 + wobble(&mut rng, 0.08))
            .cut(0.0, 0.2)
            .fade(0.0, 0.15);
        stem.put(
            &first,
            at(time - 0.115).db(level - 9.0).pan(pan * 1.2).sky(-12.0),
        );
        // Stone meets stone.
        let thud = thuds[i % 4].clone().repitch(1.0 + wobble(&mut rng, 0.03));
        stem.put(
            &thud,
            at(time).db(level).pan(pan * 0.7).sky(-9.0).plain(-18.0),
        );
        let edge = edges[i % 5].clone().repitch(1.0 + wobble(&mut rng, 0.04));
        stem.put(&edge, at(time).db(level - 1.5).pan(pan).sky(-9.0));
        let clack = hammer
            .clone()
            .repitch(0.5 + 0.02 * (i * 3 % 5) as f32 - 0.08 * k + wobble(&mut rng, 0.01))
            .fade(0.0, 0.12);
        stem.put(&clack, at(time).db(level + 1.0).pan(pan * 0.8).sky(-7.0));
        let step = ground.clone().repitch(0.74 - 0.1 * k).fade(0.0, 0.1);
        stem.put(
            &step,
            at(time + 0.004)
                .db(level - 2.0)
                .pan(pan * 0.8)
                .width(1.4)
                .sky(-9.0),
        );
        // The whole moon rings with it.
        let mut strike = thud.mid();
        for (a, b) in strike.iter_mut().zip(edge.mid()) {
            *a += b;
        }
        let hz = hertz(note);
        let modes = [
            (hz, 1.5, 0.0),
            (2.0 * hz, 1.0, -3.0),
            (3.0 * hz, 0.7, -10.0),
            (4.0 * hz, 0.6, -13.0),
        ];
        let mut ring = resonate(&strike, &modes, 2.0);
        let gain = 1.0 / peak(&ring).max(1e-6);
        scale(&mut ring, gain);
        stem.put_mono(&ring, at(time).db(level - 8.0).pan(pan * 0.4).sky(-6.0));
        stem.put_mono(
            &sub(
                if hz > 60.0 { 0.5 * hz } else { hz },
                0.25,
                0.004,
                mix(0.2, 0.42, k),
            ),
            at(time).db(level - 1.0),
        );
        // Dust and crumbs.
        for _ in 0..(5 + i / 2) {
            let bit = highpassed(
                repitch(&grit[rng.below(grit.len())], rng.log_range(1.0, 2.6)),
                500.0,
            );
            stem.put_mono(
                &bit,
                at(time + 0.05 + 0.5 * rng.unit().powi(2))
                    .db(level - 9.5 + wobble(&mut rng, 3.0))
                    .pan(pan + wobble(&mut rng, 0.3))
                    .sky(-7.0),
            );
        }
        if last {
            let boom = piece(lib, "earshot/explosion-huge.mp3", 0.75, 3.0)
                .filter(&[Biquad::lowpass(1200.0, 0.6)])
                .peak_at(0.0);
            stem.put(&boom, at(time).db(-7.0).sky(-10.0));
        }
    }
    // The height: a wind that has nothing to blow against.
    let level = [
        (ASSEMBLY - 1.0, -60.0),
        (75.5, -38.0),
        (80.0, -36.0),
        (84.0, -36.0),
        (84.9, -42.0),
        (86.0, -70.0),
    ];
    let wind = f.wind(
        GALE,
        (ASSEMBLY - 1.0, 86.0),
        1.5,
        &level,
        &[
            (74.0, 900.0),
            (77.0, 1300.0),
            (80.0, 1000.0),
            (83.0, 1500.0),
            (86.0, 1200.0),
        ],
        0.8,
    );
    stem.put(&wind, at(ASSEMBLY - 1.0).width(1.4).sky(-14.0));
    // Those who carry them.
    let carriers = |t: f32| 50.0 - 1.5 * (t - ASSEMBLY);
    let mut wings = Stem::between(ASSEMBLY, HUSH + 1.0);
    f.wings.flock(
        &mut wings,
        (76.0, 84.6),
        &Crowd {
            birds: carriers,
            distance: |_| 0.62,
            sides: |t: f32| (-1.0 + 0.4 * (t * 0.8).sin(), 1.0),
        },
        at(0.0).db(-26.0).sky(-10.0),
        760,
    );
    stem.add(&wings.ride(|t| smooth(76.0, 77.0, t) * smooth(84.6, 83.9, t)));
    stem
}

/// Light leaks out of the last gap: the seventh note, made of glass and thin air. It is there
/// from the moment the gap shows until the pebble closes it.
pub fn beam(f: &Foley) -> Stem {
    let mut stem = Stem::between(LEAK - 0.1, CLICK + 0.5);
    let end = CLICK - 0.012;
    // The light flickers like this in the picture.
    let flicker = |t: f32| 0.95 + 0.05 * (t * 7.0).sin() * (t * 2.3).cos();
    let level = |t: f32| {
        db(curve(
            &[
                (LEAK, -50.0),
                (84.2, -32.0),
                (HUSH + 0.8, -35.0),
                (88.9, -33.0),
                (TURNS.0, -36.0),
                (end, -40.0),
            ],
            t,
        )) * flicker(t)
    };
    for (midi, detune, gain, pan) in [
        (88.0, 0.0, 0.0, 0.0),
        (100.0, 0.05, -9.0, -0.5),
        (100.0, -0.05, -9.0, 0.5),
        (107.0, 0.0, -17.0, 0.1),
    ] {
        let mut tone = glass(f.lib, midi + detune, end - LEAK, 0.8, 0.012);
        for (i, v) in tone.iter_mut().enumerate() {
            *v *= level(LEAK + i as f32 / SR);
        }
        stem.put_mono(&tone, at(LEAK).db(gain - 5.0).pan(pan).sky(-14.0));
    }
    // The air around it, on the same notes.
    for (hz, side) in [(1318.5, -0.4), (2637.0, 0.4)] {
        let air = f.wind(
            GALE,
            (LEAK, end),
            3.0,
            &[(LEAK, -66.0), (84.2, -46.0), (89.0, -44.0), (end, -52.0)],
            &[(LEAK, hz)],
            5.0,
        );
        stem.put(
            &air.fade(0.5, 0.012),
            at(LEAK).db(-14.0).pan(side).sky(-22.0),
        );
    }
    stem
}

/// One gap is left. A heart, thin air, and one small pair of wings that is very tired.
pub fn hush(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(85);
    let mut stem = Stem::between(HUSH - 0.6, CLICK + 2.0);
    let level = [
        (84.4, -80.0),
        (85.4, -49.0),
        (86.6, -45.0),
        (88.0, -48.0),
        (89.2, -53.0),
        (89.9, -75.0),
    ];
    let colour = [
        (84.4, 900.0),
        (86.6, 1500.0),
        (88.0, 1100.0),
        (89.9, 1700.0),
    ];
    stem.put(
        &f.wind(GALE, (84.4, 89.95), 0.2, &level, &colour, 1.6),
        at(84.4).db(-2.0).width(1.5).sky(-20.0),
    );
    let beat = lib
        .get("earshot/heart-beat.mp3")
        .cut(0.93, 1.42)
        .trimmed()
        .peak_at(0.0)
        .filter(&[Biquad::lowpass(240.0, 0.6)])
        .fade(0.0, 0.1);
    // Its overtones, for speakers that can not play the beat itself.
    let chest = beat.clone().each(|x| {
        for v in x.iter_mut() {
            *v = (6.0 * *v).tanh();
        }
        filter(
            x,
            &[Biquad::highpass(190.0, 0.8), Biquad::lowpass(650.0, 0.6)],
        );
    });
    for (time, level) in [
        (85.55, -21.0),
        (86.68, -20.0),
        (87.83, -20.0),
        (89.02, -19.0),
    ] {
        stem.put(&beat.clone().repitch(0.92), at(time).db(level));
        stem.put(&chest.clone().repitch(0.92), at(time).db(level - 3.0));
    }
    // It comes up from far below.
    let path = |t: f32| {
        let left = smooth(89.5, 85.3, t).powf(1.3);
        [
            2.2 * left + 0.12 * (t * 2.3).sin(),
            -6.0 * left,
            1.05 + 7.0 * left,
        ]
    };
    let force = |t: f32| {
        if (REST.0..REST.1).contains(&t) {
            return 0.0;
        }
        curve(
            &[
                (85.3, 0.62),
                (87.2, 0.66),
                (87.5, 0.74),
                (88.5, 0.68),
                (89.2, 0.62),
                (89.45, 0.5),
                (89.55, 0.0),
            ],
            t,
        )
    };
    let rate = |t: f32| 1.0 + 0.14 * (t * 2.7).sin() - 0.1 * smooth(88.0, 89.4, t);
    f.wings.fly(
        &mut stem,
        Flyer {
            rate: 7.0,
            db: -15.0,
            ..FIRST
        },
        (85.3, 89.55),
        Motion { rate, force, path },
        at(0.0).sky(-13.0),
        &mut rng,
    );
    for (time, i, note, level) in [(87.36, 5, 93.0, -31.0), (88.72, 1, 96.0, -29.0)] {
        let effort = f.birds.songs[i].at_note(note, 0.5, 0.4, &mut rng);
        stem.fly(&effort, at(time).db(level + 4.0).sky(-5.0), path);
    }
    // The pebble touches the edge, turns, and slides.
    let grit = crumbs(
        &lib.hit("earshot/step-pebbles.mp3").mid(),
        10,
        (0.008, 0.03),
        &mut rng,
    );
    for (time, level) in [
        (TURNS.0, -23.0),
        (TURNS.0 + 0.055, -29.0),
        (TURNS.1 - 0.02, -26.0),
    ] {
        let tap = lib
            .hit("game-sounds/casino-audio/chip-lay-1.mp3")
            .cut(0.0, 0.05)
            .repitch(0.86)
            .filter(&[Biquad::lowpass(4500.0, 0.6)])
            .fade(0.0, 0.03);
        stem.put(&tap, at(time).db(level).pan(0.03).sky(-8.0));
    }
    scatter(
        &mut rng,
        SLIDES,
        |t| mix(150.0, 60.0, smooth(SLIDES.0, SLIDES.1, t)),
        |rng, t| {
            let bit = highpassed(
                repitch(&grit[rng.below(grit.len())], rng.range(1.3, 2.0)),
                900.0,
            );
            let level = curve(&[(SLIDES.0, -29.0), (89.86, -31.0), (SLIDES.1, -40.0)], t);
            stem.put_mono(
                &bit,
                at(t).db(level + wobble(rng, 2.0)).pan(0.02).sky(-10.0),
            );
        },
    );
    stem
}

/// It fits. The smallest sound of the film, and the one everything has waited for: a small
/// stone on stone and a latch that falls into place, close and dry. Then the missing note.
pub fn click(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut stem = Stem::between(CLICK - 0.2, CLICK + 6.0);
    let stone = lib
        .hit("game-sounds/casino-audio/chip-lay-1.mp3")
        .cut(0.0, 0.13)
        .fade(0.0, 0.05);
    stem.put(&stone, at(CLICK).db(-9.5).sky(-19.0));
    if let Some(switch) = key(lib, "cherry-mx-blue-pbt", "Enter", 0) {
        let down = switch
            .down
            .repitch(1.15)
            .peak_at(0.0)
            .cut(0.0, 0.07)
            .fade(0.0005, 0.03);
        stem.put(&down, at(CLICK).db(-13.5).sky(-24.0));
    }
    let latch = lib
        .get("earshot/lock-latch.mp3")
        .cut(0.03, 0.25)
        .trimmed()
        .peak_at(0.0)
        .filter(&[Biquad::lowpass(1400.0, 0.6)])
        .fade(0.0, 0.1);
    stem.put(&latch, at(CLICK + 0.001).db(-10.0).sky(-24.0));
    stem.put_mono(&sub(hertz(38.0), 0.3, 0.004, 0.09), at(CLICK).db(-15.0));
    // Only when it is over, the glass answers.
    stem.put_mono(&chip(lib, 98.0, 0.6), at(CLICK + AFTER).db(-25.0).sky(-2.0));
    stem
}
