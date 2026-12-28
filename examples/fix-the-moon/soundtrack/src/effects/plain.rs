//! The fall, the still water, and one bird alone with the stones.

use std::f32::consts::TAU;

use super::Foley;
use crate::action::{
    CHIRP_AGAIN, IDEA, LOW, LOW_PACE, LOW_STROKE, PULL_PACE, SHAKEN, STEPS, TUMBLE,
};
use crate::clock::{
    BAR, CALL, CHIRP, CLOUDS, FALL, PULL, REQUEST_ENTER, REVEAL, SHAKE, SNAP, SPLASH, TAKEOFF, TIE,
    TOUCHES, UNFOLD,
};
use crate::dsp::{
    Biquad, Rng, curve, db, filter, hertz, mix, peak, repitch, scale, semitones, smooth,
};
use crate::foley::{
    bed, bend, chip, crumbs, glass, highpassed, panned, piece, resonate, scatter, sub, sweep,
    texture,
};
use crate::mixer::{Stem, at, wobble};
use crate::sample::Stereo;
use crate::wings::{FIRST, Flyer, Motion};

const DRIP: &str = "asset-library/Effects/Interior/Drip-Single.ogg";
const DROP: &str = "game-sounds/freesound/drip-2.mp3";
const PLOOP: &str = "game-sounds/opengameart/bubbles-3.mp3";
pub(super) const GALE: &str = "earshot/wind-gale.mp3";
/// The bird comes to the stone.
const ARRIVES: f32 = 27.0;
const GUSTS: &str = "asset-library/Effects/Weather/Wind-Gust-Corridor.ogg";

impl Foley<'_> {
    /// Single recorded drops of many sizes: the round sound that rises when water closes.
    pub(super) fn drops(&self) -> Vec<Stereo> {
        let part = |name: &str, from: f32, to: f32| {
            self.lib
                .get(name)
                .cut(from, to)
                .trimmed()
                .peak_at(0.0)
                .fade(0.0, 0.03)
        };
        let round = [
            (0.104, 0.24),
            (0.28, 0.41),
            (0.442, 0.53),
            (1.088, 1.18),
            (1.208, 1.26),
            (1.74, 1.79),
            (1.822, 1.89),
            (1.932, 2.11),
            (2.638, 2.71),
            (2.758, 2.93),
            (2.972, 3.06),
            (3.086, 3.17),
            (3.424, 3.57),
            (3.594, 3.67),
            (3.684, 3.76),
            (3.78, 3.87),
        ];
        let mut all: Vec<Stereo> = round
            .iter()
            .map(|&(from, to)| part("game-sounds/opengameart/bubbles-1.mp3", from, to))
            .collect();
        all.push(part("game-sounds/opengameart/splash-4.mp3", 0.09, 0.2));
        all.push(part("game-sounds/freesound/drip-1.mp3", 0.54, 0.7));
        all.push(part(DRIP, 0.0, 0.3));
        all
    }

    /// Feathers that open: small pieces of paper, cloth and silk.
    pub(super) fn silk(&self, rng: &mut Rng) -> Vec<Vec<f32>> {
        let mut feathers: Vec<Vec<f32>> = Vec::new();
        for (name, count) in [
            ("game-sounds/opengameart/page_turn-1.mp3", 7),
            ("game-sounds/opengameart/page_turn-3.mp3", 7),
            ("game-sounds/opengameart/page_turn-4.mp3", 6),
            ("game-sounds/rpg-audio/bookFlip2.mp3", 6),
            ("game-sounds/rpg-audio/cloth1.mp3", 8),
            ("game-sounds/rpg-audio/cloth4.mp3", 8),
            ("earshot/whoosh-cloth.mp3", 7),
            ("earshot/flick-paper.mp3", 6),
            ("game-sounds/opengameart/leaves-1.mp3", 8),
        ] {
            feathers.extend(crumbs(&self.lib.hit(name).mid(), count, (0.035, 0.12), rng));
        }
        feathers
    }

    /// Drops that fall after something wet has moved.
    pub(super) fn drip(
        &self,
        stem: &mut Stem,
        span: (f32, f32),
        density: impl Fn(f32) -> f32,
        level: impl Fn(f32) -> f32,
        wide: f32,
        rng: &mut Rng,
    ) {
        let drops = self.drops();
        scatter(rng, span, density, |rng, t| {
            let drop = drops[rng.below(drops.len())]
                .clone()
                .repitch(rng.log_range(0.8, 2.1))
                .filter(&[Biquad::highpass(300.0, 0.7)]);
            let far = rng.unit();
            let spot = at(t)
                .db(level(t) - 11.0 * far)
                .pan(wide * (2.0 * rng.unit() - 1.0))
                .plain(-4.0 + 6.0 * far);
            stem.put(&drop, spot);
        });
    }

    /// A bird shakes its feathers: a rustle that twists with the body, nine times per second,
    /// and the wings that hang a little out of the coat.
    fn ruffle(&self, stem: &mut Stem, (from, to): (f32, f32), level: f32, rng: &mut Rng) {
        let long = to - from;
        let mut feathers: Vec<f32> = Vec::new();
        for name in [
            "game-sounds/opengameart/leaves-1.mp3",
            "game-sounds/rpg-audio/cloth1.mp3",
            "earshot/whoosh-cloth.mp3",
            "game-sounds/opengameart/leaves-3.mp3",
        ] {
            feathers.extend(self.lib.hit(name).mid());
        }
        let shape = |t: f32| {
            curve(
                &[
                    (0.0, -30.0),
                    (0.08, -6.0),
                    (0.3, 0.0),
                    (0.58, -3.0),
                    (1.0, -32.0),
                ],
                t / long,
            )
        };
        for side in [-1.0_f32, 1.0] {
            let mut rustle = texture(&feathers, long, 0.03, rng);
            filter(
                &mut rustle,
                &[Biquad::highpass(420.0, 0.7), Biquad::soft_low(4200.0)],
            );
            for (i, v) in rustle.iter_mut().enumerate() {
                let t = i as f32 / crate::dsp::SR;
                // Left and right take turns: it is the whole body that twists.
                let twist = 0.7 + 0.3 * (TAU * 9.5 * t + side * 1.2).sin();
                *v *= twist * db(shape(t) + level);
            }
            crate::dsp::fade(&mut rustle, 0.02, 0.12);
            // Behind the strokes. In front of them it would be a volley of shots.
            stem.put_mono(&rustle, at(from).db(-10.0).pan(0.45 * side).plain(-14.0));
        }
        let force = |t: f32| {
            curve(
                &[
                    (0.0, 0.4),
                    (0.15, 0.8),
                    (0.45, 0.8),
                    (0.72, 0.45),
                    (0.82, 0.0),
                ],
                (t - from) / long,
            )
        };
        let bird = Flyer {
            size: 1.0,
            rate: 9.5,
            db: level + 7.0,
        };
        let path = |t: f32| [0.3 * (TAU * 9.5 * t).sin(), 0.0, 1.0];
        self.wings.fly(
            stem,
            bird,
            (from + 0.02, from + 0.82 * long),
            Motion {
                rate: |_| 1.0,
                force,
                path,
            },
            at(0.0).plain(-16.0),
            rng,
        );
    }
}

/// The cursor warms up, lets go and falls: electricity, a rush of wind, then from far away
/// one falling star.
pub fn fall(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(20);
    let mut stem = Stem::between(4.8, 11.5);
    // The hum climbs until the light can not stay in its cell.
    let hum = bed(
        &lib.get("asset-library/Soundscape/Details/Detail-Neon-Hum.ogg"),
        2.0,
        3.0,
    )
    .mid();
    let warm = FALL - REQUEST_ENTER - 0.05;
    let hum = bend(&hum, |t| 0.9 + 1.5 * (t / warm).powi(3));
    let hum: Vec<f32> = hum
        .iter()
        .take(crate::dsp::samples(warm + 0.03))
        .copied()
        .collect();
    let mut hum = highpassed(hum, 110.0);
    let shiver = |t: f32| 1.0 - 0.5 * smooth(0.1, 0.5, t) * (0.5 + 0.5 * (TAU * 31.0 * t).sin());
    for (i, v) in hum.iter_mut().enumerate() {
        let t = i as f32 / crate::dsp::SR;
        *v *= db(curve(&[(0.0, -56.0), (0.3, -40.0), (warm, -25.0)], t)) * shiver(t);
    }
    crate::dsp::fade(&mut hum, 0.02, 0.025);
    stem.put_mono(&hum, at(REQUEST_ENTER + 0.05).room(-14.0));
    let zaps = crumbs(
        &lib.hit("asset-library/Effects/Interior/Spark-Zap-Short.ogg")
            .mid(),
        14,
        (0.006, 0.03),
        &mut rng,
    );
    scatter(
        &mut rng,
        (REQUEST_ENTER + 0.12, FALL),
        |t| 5.0 + 70.0 * smooth(REQUEST_ENTER + 0.1, FALL, t).powi(2),
        |rng, t| {
            let level = mix(-36.0, -21.0, smooth(REQUEST_ENTER, FALL, t)) + wobble(rng, 3.0);
            let zap = repitch(&zaps[rng.below(zaps.len())], rng.range(0.9, 1.5));
            stem.put_mono(&zap, at(t).db(level).pan(wobble(rng, 0.18)).room(-10.0));
        },
    );
    // It tears itself off the line.
    let rip = lib
        .get("earshot/velcro-rip.mp3")
        .cut(0.27, 0.56)
        .peak_at(0.0)
        .repitch(2.1)
        .filter(&[Biquad::highpass(700.0, 0.7)])
        .fade(0.05, 0.004);
    stem.put(&rip, at(FALL - 0.138).db(-19.0).room(-10.0));
    let pop = piece(lib, "game-sounds/opengameart/pop-1.mp3", 0.8, 0.18);
    stem.put(&pop, at(FALL).db(-9.0).room(-8.0));
    let snap = piece(
        lib,
        "asset-library/Effects/Interior/Spark-Zap-Short.ogg",
        0.9,
        0.3,
    );
    stem.put(&snap, at(FALL).db(-15.0).room(-8.0));

    // The wind of the fall: thin, then loud, then dull inside of the cloud, then gone.
    let level = [
        (5.7, -70.0),
        (6.0, -44.0),
        (6.5, -31.0),
        (6.95, -25.0),
        (7.2, -23.0),
        (7.42, -20.0),
        (7.5, -23.0),
        (7.56, -46.0),
        (7.9, -60.0),
    ];
    let colour = [
        (5.7, 420.0),
        (6.2, 700.0),
        (6.6, 1000.0),
        (6.9, 520.0),
        (7.25, 430.0),
        (7.45, 1500.0),
        (7.6, 1800.0),
    ];
    let gale = f.wind(GALE, (5.7, 7.95), 0.6, &level, &colour, 1.4);
    stem.put(&gale, at(5.7).width(1.2).sky(-19.0));
    let open = f.wind(
        GALE,
        (5.9, 7.9),
        0.3,
        &[
            (5.9, -60.0),
            (6.9, -36.0),
            (7.3, -29.0),
            (7.48, -26.0),
            (7.56, -50.0),
            (7.9, -70.0),
        ],
        &[(5.9, 1500.0), (7.4, 3000.0)],
        2.5,
    );
    stem.put(&open, at(5.9).width(1.4).sky(-18.0));
    // Wisps of cloud fly past, faster and faster, left and right.
    let wisps = [
        ("earshot/whoosh-soft.mp3", 0.20, 6.36, 0.80, -24.0, -0.5),
        ("earshot/whoosh-low.mp3", 0.28, 6.64, 0.85, -19.0, 0.6),
        ("earshot/whoosh-heavy.mp3", 0.45, 6.87, 1.10, -17.0, -0.7),
        ("earshot/whoosh-soft.mp3", 0.20, 7.05, 1.00, -16.0, 0.75),
        ("earshot/whoosh-low.mp3", 0.28, 7.19, 1.15, -14.0, -0.55),
        ("earshot/whoosh-heavy.mp3", 0.45, 7.31, 1.45, -13.0, 0.5),
        ("earshot/whoosh-deep.mp3", 0.43, 7.44, 1.20, -12.0, 0.0),
    ];
    for (name, peak, time, speed, level, side) in wisps {
        let puff = lib
            .get(name)
            .peak_at(0.0)
            .repitch(speed)
            .filter(&[
                Biquad::highpass(110.0, 0.7),
                Biquad::high_shelf(5000.0, -4.0),
            ])
            .fade(0.05, 0.1)
            .lead(peak / speed);
        let puff = puff.shape(|t| {
            if time - peak / speed + t < CLOUDS {
                1.0
            } else {
                db(-26.0 * ((time - peak / speed + t - CLOUDS) / 0.06).min(1.0))
            }
        });
        stem.put(&puff, at(time).db(level).pan(side).width(1.2).sky(-18.0));
    }
    // The body of the cloud rolls past.
    let cloud = bed(
        &lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"),
        1.7,
        4.0,
    )
    .filter(&[Biquad::lowpass(190.0, 0.7)])
    .shape(|t| {
        db(curve(
            &[
                (0.0, -60.0),
                (0.6, -28.0),
                (1.1, -21.0),
                (1.42, -24.0),
                (1.5, -50.0),
                (1.7, -80.0),
            ],
            t,
        ))
    });
    stem.put(&cloud, at(6.05).sky(-20.0));

    // Out of the cloud: the plain is wide and quiet, and the light is far away.
    let star = |t: f32| {
        let k = ((t - (CLOUDS - 0.15)) / (SPLASH - CLOUDS + 0.15))
            .clamp(0.0, 1.0)
            .powf(1.06);
        [mix(-13.0, -1.0, k), mix(62.0, 0.0, k), mix(30.0, 5.0, k)]
    };
    // It burns: a long breath of fire, very far away and then not so far.
    let burning = texture(
        &lib.hit("earshot/fire-whoosh.mp3").mid(),
        2.45,
        0.16,
        &mut rng,
    );
    let mut burning = burning;
    sweep(&mut burning, 1, 0.8, |t| {
        curve(&[(0.0, 2400.0), (1.6, 1500.0), (2.4, 800.0)], t)
    });
    for (i, v) in burning.iter_mut().enumerate() {
        *v *= db(curve(
            &[
                (0.0, -40.0),
                (0.35, -24.0),
                (1.7, -15.0),
                (2.3, -8.0),
                (2.42, -46.0),
            ],
            i as f32 / crate::dsp::SR,
        ));
    }
    stem.fly(&burning, at(CLOUDS).plain(-10.0), star);
    let hiss = f.wind(
        GALE,
        (CLOUDS, SPLASH),
        1.0,
        &[
            (7.5, -40.0),
            (8.0, -26.0),
            (9.6, -17.0),
            (9.95, -12.0),
            (10.0, -46.0),
        ],
        &[(7.5, 3200.0), (10.0, 1500.0)],
        1.5,
    );
    stem.fly(&hiss.mid(), at(CLOUDS).plain(-12.0), star);
    // And it twinkles: single notes of rubbed glass that come and go, none of them glides.
    for (midi, start, long, level) in [
        (98.0, 7.56, 1.1, -31.0),
        (102.0, 8.02, 0.9, -34.0),
        (93.0, 8.35, 1.2, -31.0),
        (100.0, 8.8, 1.0, -32.0),
        (90.0, 9.1, 0.9, -29.0),
        (86.0, 9.42, 0.58, -28.0),
    ] {
        let tone = glass(lib, midi, long, 0.35 * long, 0.6 * long);
        let side = curve(&[(7.5, -0.6), (10.0, -0.12)], start + 0.4);
        stem.put_mono(&tone, at(start).db(level).pan(side).plain(-3.0).sky(-8.0));
    }
    // Embers stay behind it.
    let chips: Vec<Vec<f32>> = [93.0, 98.0, 100.0, 102.0, 105.0]
        .iter()
        .map(|midi| chip(lib, *midi, 0.5))
        .collect();
    scatter(
        &mut rng,
        (FALL + 0.1, SPLASH - 0.12),
        |t| {
            if t < CLOUDS {
                16.0
            } else {
                26.0 - 6.0 * (t - CLOUDS)
            }
        },
        |rng, t| {
            let chip = repitch(
                &chips[rng.below(chips.len())],
                [1.0, 1.0, 2.0][rng.below(3)] * rng.range(0.995, 1.005),
            );
            let [x, y, z] = star(t);
            if t < CLOUDS {
                stem.put_mono(
                    &chip,
                    at(t)
                        .db(-35.0 + wobble(rng, 4.0))
                        .pan(wobble(rng, 0.45))
                        .sky(-6.0),
                );
            } else {
                let side = x / (x * x + y * y * 0.2 + z * z).sqrt();
                stem.put_mono(
                    &chip,
                    at(t)
                        .db(mix(-38.0, -31.0, smooth(CLOUDS, SPLASH, t)) + wobble(rng, 4.0))
                        .pan(side + wobble(rng, 0.2))
                        .plain(-2.0),
                );
            }
        },
    );
    stem
}

/// One drop. The water answers with a low bloom, a ring of glass runs outwards, and the
/// stones of the plain say it again.
pub fn splash(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(21);
    let mut stem = Stem::between(9.5, 18.0);
    // The drop itself. It touches (a D), the water closes over it (the round sound that rises),
    // and a small crown stands up.
    let touch = piece(lib, DRIP, hertz(86.0) / 1098.6, 0.38);
    stem.put(&touch, at(SPLASH).db(-10.0).plain(-12.0).sky(-18.0));
    let ploop = lib
        .get(PLOOP)
        .cut(0.088, 0.25)
        .peak_at(0.0)
        .repitch(0.92)
        .filter(&[Biquad::highpass(230.0, 0.7)])
        .fade(0.004, 0.03);
    stem.put(&ploop, at(SPLASH + 0.012).db(-4.5).plain(-12.0).sky(-18.0));
    let second = lib
        .get("game-sounds/opengameart/bubbles-2.mp3")
        .cut(0.05, 0.14)
        .peak_at(0.0)
        .repitch(1.12)
        .filter(&[Biquad::highpass(300.0, 0.7)])
        .fade(0.004, 0.02);
    stem.put(&second, at(SPLASH + 0.215).db(-16.0).pan(0.1).plain(-6.0));
    let crown = lib
        .get("earshot/splash-plunge.mp3")
        .cut(0.108, 0.66)
        .peak_at(0.0)
        .filter(&[Biquad::highpass(350.0, 0.7)])
        .fade(0.001, 0.2);
    stem.put(&crown, at(SPLASH + 0.03).db(-24.0).width(1.3).plain(-9.0));
    let long = piece(lib, DROP, hertz(74.0) / 876.0, 1.1).filter(&[
        Biquad::highpass(330.0, 0.7),
        Biquad::peak(hertz(74.0), 5.0, 5.0),
    ]);
    stem.put(&long.peak_at(0.0), at(SPLASH + 0.002).db(-15.0).plain(-5.0));
    // The bloom under it, on the G of the harmony.
    stem.put_mono(
        &sub(hertz(31.0), 0.35, 0.035, 0.85),
        at(SPLASH + 0.012).db(-12.0).plain(-14.0),
    );
    stem.put_mono(
        &sub(hertz(43.0), 0.2, 0.03, 0.5),
        at(SPLASH + 0.012).db(-19.0).plain(-14.0),
    );
    // The ring of light: the higher the tone, the farther out and the later it is.
    let ring = [
        (81.0, 0.12),
        (86.0, 0.17),
        (88.0, 0.24),
        (93.0, 0.32),
        (90.0, 0.41),
        (98.0, 0.52),
        (100.0, 0.66),
    ];
    for (i, (midi, late)) in ring.into_iter().enumerate() {
        for side in [-1.0_f32, 1.0] {
            let length = 3.2 - 0.2 * i as f32;
            let mut tone = glass(lib, midi + side * 0.04, length, 0.16, 0.4);
            for (k, v) in tone.iter_mut().enumerate() {
                let t = k as f32 / crate::dsp::SR;
                *v *= (-t / (0.85 - 0.06 * i as f32)).exp();
            }
            let sound = panned(&tone, |t| side * (0.12 + 1.15 * (t + late * 0.8)).min(1.0));
            stem.put(
                &sound,
                at(SPLASH + 0.012 + late + 0.012 * side)
                    .db(-33.0 - 1.0 * i as f32)
                    .plain(-5.0)
                    .sky(-9.0),
            );
        }
    }
    // The wave that carries the light: water that fans out and is gone.
    let fan = bed(&lib.get("earshot/waves-sand.mp3"), 1.9, 1.0)
        .each(|x| {
            sweep(x, 2, 0.7, |t| {
                curve(&[(0.0, 700.0), (0.5, 1800.0), (1.9, 6500.0)], t)
            });
        })
        .shape(|t| {
            db(curve(
                &[(0.0, -56.0), (0.25, -36.0), (0.6, -37.0), (1.9, -64.0)],
                t,
            ))
        })
        .fade(0.02, 0.3);
    stem.put(&fan, at(SPLASH + 0.02).width(1.6).plain(-8.0));
    // The crown falls back.
    let fallen = |t: f32| t - SPLASH;
    f.drip(
        &mut stem,
        (SPLASH + 0.36, SPLASH + 1.8),
        |t| {
            curve(
                &[(0.36, 6.0), (0.55, 9.0), (0.9, 6.0), (1.3, 3.0), (1.8, 1.0)],
                fallen(t),
            )
        },
        |t| curve(&[(0.36, -22.0), (0.7, -25.0), (1.8, -36.0)], fallen(t)),
        0.75,
        &mut rng,
    );
    stem
}

/// The light unfolds: hundreds of feathers, a shake, and the first sound it ever makes.
pub fn unfold(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(22);
    let mut stem = Stem::between(11.0, 21.0);
    let feathers = f.silk(&mut rng);
    let spread = |t: f32| mix(0.12, 0.5, smooth(UNFOLD, 13.6, t));
    scatter(
        &mut rng,
        (UNFOLD, 14.2),
        |t| {
            curve(
                &[
                    (11.25, 9.0),
                    (12.0, 26.0),
                    (12.5, 40.0),
                    (13.2, 85.0),
                    (13.8, 120.0),
                    (14.1, 40.0),
                    (14.2, 5.0),
                ],
                t,
            )
        },
        |rng, t| {
            let mut feather = repitch(
                &feathers[rng.below(feathers.len())],
                rng.log_range(1.0, 2.3),
            );
            crate::dsp::fade(&mut feather, rng.range(0.002, 0.008), 0.02);
            let feather = highpassed(feather, rng.log_range(500.0, 1700.0));
            let level =
                curve(&[(11.25, -31.0), (13.6, -32.0), (14.2, -36.0)], t) + wobble(rng, 3.0);
            stem.put_mono(
                &feather,
                at(t).db(level).pan(rng.gauss() * spread(t)).plain(-15.0),
            );
        },
    );
    // Now and then a whole row of them opens.
    let rows = [
        ("earshot/slide-paper.mp3", 11.3, 0.9, -0.1),
        ("game-sounds/rpg-audio/cloth2.mp3", 11.95, 1.2, 0.2),
        ("earshot/whoosh-cloth.mp3", 12.5, 1.3, -0.35),
        ("game-sounds/opengameart/page_turn-5.mp3", 12.95, 1.0, 0.3),
        ("earshot/curtain-draw.mp3", 13.3, 1.5, 0.1),
        ("earshot/whoosh-cloth.mp3", 13.62, 1.0, 0.4),
    ];
    for (name, time, speed, pan) in rows {
        let row = piece(lib, name, speed, 0.55)
            .filter(&[
                Biquad::highpass(420.0, 0.7),
                Biquad::high_shelf(6000.0, -4.0),
            ])
            .fade(0.03, 0.25);
        stem.put(&row, at(time).db(-27.0).pan(pan).plain(-12.0));
    }
    // It stands up, and there are feet in the water.
    for (i, time) in STEPS.into_iter().enumerate() {
        let step = piece(lib, "earshot/step-puddle.mp3", 1.7 + 0.12 * i as f32, 0.2)
            .filter(&[Biquad::highpass(500.0, 0.7)]);
        stem.put(
            &step,
            at(time)
                .db(-29.0 - 1.5 * i as f32)
                .pan([-0.08, 0.1][i % 2])
                .plain(-9.0),
        );
    }
    f.drip(&mut stem, (12.0, 14.0), |_| 1.3, |_| -34.0, 0.3, &mut rng);

    f.ruffle(&mut stem, (SHAKE, SHAKE + 0.95), -27.0, &mut rng);
    // Water flies off and lands around it.
    f.drip(
        &mut stem,
        (SHAKE + 0.06, SHAKE + 1.0),
        |t| curve(&[(14.4, 18.0), (14.8, 16.0), (15.3, 3.0)], t),
        |t| curve(&[(14.4, -28.0), (15.3, -36.0)], t),
        0.85,
        &mut rng,
    );
    let last = piece(lib, "earshot/cloth-rustle.mp3", 1.4, 0.35)
        .filter(&[Biquad::highpass(600.0, 0.7)])
        .fade(0.05, 0.15);
    stem.put(&last, at(15.08).db(-32.0).plain(-10.0));

    // `?`
    let mut voice = Rng::new(23);
    let [first, second] = f.birds.question(110.0, 0.26, &mut voice);
    stem.put_mono(
        &first,
        at(CHIRP).db(-15.0).pan(-0.05).plain(-7.0).sky(-20.0),
    );
    stem.put_mono(
        &second,
        at(CHIRP_AGAIN - 0.012)
            .db(-14.0)
            .pan(-0.05)
            .plain(-7.0)
            .sky(-20.0),
    );
    stem
}

/// The broken moon: wind, far thunder, and stones so high that they creak.
pub fn reveal(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(24);
    let mut stem = Stem::between(17.0, 35.5);
    let level = [
        (17.0, -90.0),
        (17.42, -80.0),
        (17.6, -36.0),
        (18.6, -31.0),
        (20.0, -35.0),
        (21.2, -31.0),
        (22.6, -37.0),
        (24.0, -45.0),
        (27.5, -46.0),
        (29.5, -40.0),
        (32.3, -36.0),
        (32.5, -90.0),
    ];
    let colour = [
        (17.5, 260.0),
        (18.6, 420.0),
        (20.0, 300.0),
        (21.2, 480.0),
        (24.0, 330.0),
        (32.0, 420.0),
    ];
    stem.put(
        &f.wind(GUSTS, (17.0, 32.6), 2.5, &level, &colour, 0.5),
        at(17.0).width(1.4).plain(-14.0),
    );
    let thin = [
        (17.4, -90.0),
        (17.6, -50.0),
        (19.0, -43.0),
        (20.2, -50.0),
        (21.4, -44.0),
        (23.0, -56.0),
        (32.5, -90.0),
    ];
    stem.put(
        &f.wind(
            GALE,
            (17.4, 32.6),
            1.0,
            &thin,
            &[
                (17.4, 1300.0),
                (19.0, 1900.0),
                (20.2, 1400.0),
                (21.4, 2100.0),
                (24.0, 1500.0),
            ],
            2.2,
        ),
        at(17.4).width(1.5).plain(-10.0),
    );
    // Far away the sky is still falling.
    let thunder = lib
        .get("game-sounds/opengameart/thunder-1.mp3")
        .filter(&[Biquad::lowpass(700.0, 0.6), Biquad::highpass(35.0, 0.7)]);
    stem.put(
        &thunder
            .cut(0.6, 4.0)
            .peak_at(0.0)
            .repitch(0.72)
            .fade(0.25, 2.0),
        at(REVEAL + 0.1).db(-19.0).pan(-0.3).plain(-5.0).width(1.4),
    );
    let rumble = lib
        .get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg")
        .filter(&[Biquad::lowpass(500.0, 0.6)]);
    stem.put(
        &rumble.cut(8.0, 13.0).peak_at(0.0).fade(0.8, 2.5),
        at(20.4).db(-23.0).pan(0.4).plain(-8.0),
    );
    let boom = piece(
        lib,
        "asset-library/Effects/Moments/Boom-Low-Distant.ogg",
        0.75,
        3.0,
    )
    .filter(&[Biquad::lowpass(300.0, 0.6)])
    .peak_at(0.0);
    stem.put(&boom, at(REVEAL).db(-15.0).plain(-10.0));
    // The broken moon glows once per bar: more a pressure than a tone.
    for (i, midi) in [40.0, 43.0, 42.0, 40.0].into_iter().enumerate() {
        let hum = sub(hertz(midi), 0.0, 0.34, 0.5);
        stem.put_mono(
            &hum,
            at(REVEAL + BAR * (i + 1) as f32 - 0.3)
                .db(-29.0 - 1.5 * i as f32)
                .plain(-16.0),
        );
    }
    // Weight that has not come to rest.
    for (name, time, speed, level, pan) in [
        ("earshot/door-creak.mp3", 18.9, 0.24, -35.0, -0.6),
        ("earshot/floor-creak.mp3", 21.1, 0.28, -37.0, 0.55),
        (
            "asset-library/Effects/Doors/Door-Creak-Short.ogg",
            22.0,
            0.22,
            -37.0,
            -0.25,
        ),
    ] {
        let creak = piece(lib, name, speed, 2.6)
            .filter(&[Biquad::lowpass(900.0, 0.6), Biquad::highpass(60.0, 0.7)])
            .fade(0.1, 1.2)
            .peak_at(0.0);
        stem.put(&creak, at(time).db(level).pan(pan).dry(-6.0).plain(4.0));
    }
    // Single drops from the edges of the stones, with all that room around them.
    f.drip(
        &mut stem,
        (18.2, 27.0),
        |t| if t < 22.0 { 1.1 } else { 0.5 },
        |_| -33.0,
        0.95,
        &mut rng,
    );
    // The bird breathes in: it is so small.
    let peep = f.birds.songs[2].sing(0.9, 0.2, &mut rng, |hz, _| hz * 0.72);
    stem.put_mono(&peep, at(21.72).db(-31.0).pan(0.05).plain(-3.0));
    stem
}

/// It flies: wings on, wings off, the water just below.
pub fn flight(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(25);
    let mut stem = Stem::between(TAKEOFF - 0.5, 31.0);
    // Up with quick strokes, then the long even ones over the water, which the picture has too.
    let near = |t: f32| {
        [
            0.5 * ((t - 22.5) * 1.1).sin(),
            0.1,
            1.15 + 0.3 * ((t - 22.5) * 0.7).sin(),
        ]
    };
    let start = |t: f32| curve(&[(TAKEOFF, 0.8), (22.75, 0.86), (LOW, 0.72)], t);
    let pace = |t: f32| curve(&[(TAKEOFF, 1.05), (LOW, 0.8)], t);
    f.wings.fly(
        &mut stem,
        Flyer { db: -11.0, ..FIRST },
        (TAKEOFF, LOW - 0.06),
        Motion {
            rate: pace,
            force: start,
            path: near,
        },
        at(0.0).plain(-19.0),
        &mut rng,
    );
    let long = |t: f32| {
        curve(
            &[
                (LOW, 0.62),
                (24.4, 0.58),
                (26.3, 0.6),
                (26.6, 0.64),
                (ARRIVES, 0.64),
            ],
            t,
        )
    };
    f.wings.fly(
        &mut stem,
        Flyer {
            size: 1.2,
            rate: LOW_PACE,
            db: -13.0,
        },
        (LOW_STROKE - 1.0 / LOW_PACE - 0.025, ARRIVES),
        Motion {
            rate: |_| 1.0,
            force: long,
            path: near,
        },
        at(0.0).plain(-18.0),
        &mut rng,
    );
    let tying = |t: f32| curve(&[(ARRIVES, 0.8), (TIE, 0.7), (28.1, 0.62), (PULL, 0.66)], t);
    f.wings.fly(
        &mut stem,
        Flyer { db: -12.0, ..FIRST },
        (ARRIVES, PULL - 0.02),
        Motion {
            rate: |_| 0.86,
            force: tying,
            path: near,
        },
        at(0.0).plain(-17.0),
        &mut rng,
    );
    // Off the water.
    let push =
        piece(lib, "earshot/step-puddle.mp3", 1.3, 0.4).filter(&[Biquad::highpass(350.0, 0.7)]);
    stem.put(&push, at(TAKEOFF).db(-23.0).plain(-8.0));
    f.drip(
        &mut stem,
        (TAKEOFF + 0.1, TAKEOFF + 0.9),
        |_| 9.0,
        |t| -29.0 - 8.0 * (t - TAKEOFF),
        0.4,
        &mut rng,
    );
    // The air of the glide, close to the ear.
    let level = [
        (22.5, -60.0),
        (23.4, -39.0),
        (24.4, -35.0),
        (25.2, -37.0),
        (26.4, -35.0),
        (27.2, -48.0),
        (27.6, -70.0),
    ];
    let colour = [
        (22.5, 500.0),
        (24.0, 900.0),
        (25.0, 1200.0),
        (26.0, 950.0),
        (26.5, 1300.0),
        (27.5, 500.0),
    ];
    stem.put(
        &f.wind(GALE, (22.5, 27.6), 0.0, &level, &colour, 0.7),
        at(22.5).width(1.3).plain(-16.0),
    );
    // A wing tip cuts the water: a short zip, a tuned drop, and what falls from the feathers.
    let drops = f.drops();
    let slice = lib
        .get("game-sounds/opengameart/swim-1.mp3")
        .cut(0.5, 0.95)
        .trimmed()
        .peak_at(0.0);
    for (i, &time) in TOUCHES.iter().enumerate() {
        let side = if i % 2 == 0 { -0.42 } else { 0.42 };
        let note = [76.0, 81.0, 85.0, 88.0, 90.0, 93.0][i];
        let zip = slice
            .clone()
            .repitch(rng.range(1.0, 1.35))
            .filter(&[Biquad::highpass(1100.0, 0.6)])
            .peak_at(0.0)
            .fade(0.004, 0.2);
        stem.put(&zip, at(time).db(-24.0).pan(side).plain(-7.0));
        let drop = piece(lib, DROP, hertz(note) / 876.0, 0.45)
            .filter(&[Biquad::highpass(500.0, 0.7)])
            .peak_at(0.0);
        stem.put(&drop, at(time).db(-23.0).pan(side).plain(-3.0));
        for _ in 0..3 {
            let bit = drops[rng.below(drops.len())]
                .clone()
                .repitch(rng.range(1.3, 2.4));
            stem.put(
                &bit,
                at(time + rng.range(0.07, 0.4))
                    .db(rng.range(-38.0, -30.0))
                    .pan(side + wobble(&mut rng, 0.25))
                    .plain(-3.0),
            );
        }
    }
    // A thread of light, tied to the stone: silk, then a tone that stays.
    let silk = lib
        .get("earshot/hands-rub.mp3")
        .cut(0.65, 1.4)
        .peak_at(0.0)
        .repitch(1.5)
        .filter(&[Biquad::highpass(900.0, 0.7)])
        .fade(0.05, 0.2);
    stem.put(&silk, at(TIE + 0.05).db(-24.0).pan(0.1).plain(-9.0));
    for (time, speed) in [(27.72, 1.5), (27.98, 1.7), (28.2, 1.35)] {
        // The knot: over, under, tight.
        let knot = piece(
            lib,
            "game-sounds/rpg-audio/handleSmallLeather2.mp3",
            speed,
            0.16,
        )
        .filter(&[Biquad::highpass(600.0, 0.7)]);
        stem.put(&knot, at(time).db(-28.0).pan(0.25).plain(-9.0));
        stem.put_mono(
            &chip(lib, 86.0 + 7.0 * speed, 0.4),
            at(time + 0.02).db(-36.0).pan(0.25).plain(-3.0),
        );
    }
    stem
}

/// It pulls. The thread sings, the stone groans, the heart races.
pub fn pull(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(26);
    let mut stem = Stem::between(TIE, SNAP + 0.02);
    let strain = |t: f32| smooth(PULL, SNAP, t);
    // The thread: a rubbed glass that is pulled up through a fifth and trembles more and more.
    for (midi, level, detune) in [
        (66.0, 0.0, 0.0),
        (73.0, -7.0, 0.06),
        (78.0, -9.0, -0.05),
        (66.0, -4.0, 0.14),
    ] {
        let length = SNAP - TIE - 0.6;
        let tone = glass(lib, midi + detune, length * 1.8, 0.4, 0.05);
        let bent = bend(&tone, |t| {
            let k = strain(TIE + 0.6 + t);
            semitones(8.0 * k.powf(1.7) + 0.35 * k * (TAU * (5.0 + 6.0 * k) * t).sin())
        });
        let mut bent = bent[..crate::dsp::samples(length).min(bent.len())].to_vec();
        for (i, v) in bent.iter_mut().enumerate() {
            let t = TIE + 0.6 + i as f32 / crate::dsp::SR;
            *v *= db(level
                + curve(
                    &[
                        (28.1, -44.0),
                        (28.75, -38.0),
                        (30.0, -31.0),
                        (31.4, -24.0),
                        (32.5, -17.5),
                    ],
                    t,
                ));
        }
        crate::dsp::fade(&mut bent, 0.3, 0.003);
        stem.put_mono(&bent, at(TIE + 0.6).pan(0.12 + detune).plain(-10.0));
    }
    // Fibres that give way inside of it.
    let fibres = crumbs(
        &lib.hit("asset-library/Effects/Doors/Door-Creak-Short.ogg")
            .mid(),
        16,
        (0.012, 0.05),
        &mut rng,
    );
    scatter(
        &mut rng,
        (PULL, SNAP - 0.03),
        |t| 3.0 + 60.0 * strain(t).powi(2),
        |rng, t| {
            let bit = highpassed(
                repitch(&fibres[rng.below(fibres.len())], rng.range(1.2, 2.2)),
                900.0,
            );
            stem.put_mono(
                &bit,
                at(t)
                    .db(mix(-38.0, -23.0, strain(t)) + wobble(rng, 3.0))
                    .pan(0.15 + wobble(rng, 0.2))
                    .plain(-9.0),
            );
        },
    );
    // The stone. Creaking wood, eight times slower, rings like something enormous.
    for (name, time, speed, level, pan) in [
        ("earshot/door-creak.mp3", 28.8, 0.2, -21.0, 0.35),
        ("earshot/bed-creak.mp3", 29.9, 0.17, -20.0, 0.5),
        ("earshot/swing-creak.mp3", 30.7, 0.2, -17.5, 0.3),
        ("earshot/door-creak.mp3", 31.35, 0.27, -14.5, 0.45),
    ] {
        let slow = piece(lib, name, speed, SNAP - time + 0.3).mid();
        let groan = resonate(
            &slow,
            &[
                (61.7, 0.7, 0.0),
                (92.5, 0.6, -2.0),
                (146.8, 0.4, -5.0),
                (233.0, 0.25, -8.0),
            ],
            0.1,
        );
        let mut both: Vec<f32> = groan
            .iter()
            .zip(slow.iter().chain(std::iter::repeat(&0.0)))
            .map(|(g, s)| g + 0.4 * s)
            .collect();
        filter(
            &mut both,
            &[Biquad::lowpass(1100.0, 0.6), Biquad::highpass(38.0, 0.7)],
        );
        let gain = 1.0 / peak(&both).max(1e-6);
        scale(&mut both, gain);
        both.truncate(crate::dsp::samples(SNAP - time));
        crate::dsp::fade(&mut both, 0.15, 0.004);
        stem.put_mono(&both, at(time).db(level).pan(pan).plain(-9.0));
    }
    // Ground that trembles, grit that trickles down and falls into the water.
    let shake = bed(
        &lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"),
        SNAP - PULL,
        9.0,
    )
    .filter(&[Biquad::lowpass(120.0, 0.7)])
    .shape(|t| db(mix(-44.0, -21.0, smooth(0.0, SNAP - PULL, t))))
    .fade(0.3, 0.004);
    stem.put(&shake, at(PULL));
    let grit = crumbs(
        &lib.hit("earshot/step-pebbles.mp3").mid(),
        14,
        (0.02, 0.07),
        &mut rng,
    );
    scatter(
        &mut rng,
        (30.2, SNAP - 0.05),
        |t| 4.0 + 22.0 * strain(t),
        |rng, t| {
            let bit = repitch(&grit[rng.below(grit.len())], rng.range(0.7, 1.4));
            stem.put_mono(
                &bit,
                at(t)
                    .db(-32.0 + wobble(rng, 3.0))
                    .pan(0.4 + wobble(rng, 0.2))
                    .plain(-8.0),
            );
        },
    );
    f.drip(
        &mut stem,
        (30.4, SNAP - 0.1),
        |t| 1.0 + 6.0 * strain(t),
        |_| -29.0,
        0.6,
        &mut rng,
    );
    // The bird gives everything it has.
    let force = |t: f32| {
        curve(
            &[
                (28.75, 0.72),
                (30.0, 0.8),
                (31.2, 0.92),
                (32.4, 1.06),
                (32.5, 1.1),
            ],
            t,
        )
    };
    f.wings.fly(
        &mut stem,
        Flyer {
            rate: PULL_PACE,
            db: -10.0,
            ..FIRST
        },
        (PULL, SNAP - 0.03),
        Motion {
            rate: |_| 1.0,
            force,
            path: |t: f32| [-0.35 + 0.05 * (t * 9.0).sin(), 0.1, 1.0],
        },
        at(0.0).plain(-16.0),
        &mut rng,
    );
    // The heart: closer and faster.
    let beat = lib
        .get("earshot/heart-beat.mp3")
        .cut(0.93, 1.42)
        .trimmed()
        .peak_at(0.0)
        .filter(&[Biquad::lowpass(320.0, 0.6)])
        .fade(0.0, 0.1);
    let mut t = 29.0;
    while t < SNAP - 0.2 {
        let k = strain(t);
        stem.put(
            &beat.clone().repitch(1.0 + 0.12 * k),
            at(t).db(mix(-22.0, -11.0, k)),
        );
        t += mix(0.86, 0.42, smooth(29.0, 32.3, t));
    }
    // Small sounds of effort.
    for (time, i, note, level) in [
        (29.55, 5, 93.0, -29.0),
        (30.75, 1, 95.0, -27.0),
        (31.65, 4, 97.0, -25.0),
        (32.12, 6, 99.0, -23.0),
    ] {
        let grunt = f.birds.songs[i].at_note(note, 0.5, 0.8, &mut rng);
        stem.put_mono(&grunt, at(time).db(level).pan(-0.3).plain(-6.0));
    }
    stem
}

/// The thread snaps. Then nothing. Then something small falls onto the water.
pub fn snap(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(27);
    let mut stem = Stem::between(SNAP - 0.5, CALL + 2.0);
    let layer = |name: &str, from: f32, to: f32, speed: f32| {
        lib.get(name)
            .cut(from, to)
            .trimmed()
            .peak_at(0.0)
            .repitch(speed)
            .fade(0.0, 0.05)
    };
    let crack = layer(
        "asset-library/Effects/Impacts/Wood-Crack.ogg",
        0.09,
        0.3,
        1.25,
    );
    stem.put(&crack, at(SNAP).db(-6.0).plain(-20.0));
    let whip = layer("earshot/whip-crack.mp3", 0.19, 0.6, 1.1);
    stem.put(&whip, at(SNAP).db(-7.0).plain(-18.0).width(1.3));
    let ice = layer("game-sounds/opengameart/ice-2.mp3", 0.4, 0.7, 1.35)
        .filter(&[Biquad::highpass(500.0, 0.7)]);
    stem.put(&ice, at(SNAP + 0.004).db(-14.0).plain(-24.0));
    let twig = layer("earshot/twigs-snap.mp3", 0.0, 0.1, 0.9);
    stem.put(&twig, at(SNAP).db(-8.0));
    stem.put_mono(&sub(58.0, 0.9, 0.003, 0.06), at(SNAP).db(-10.0));
    // A string that breaks loses its pitch at once.
    for (name, speed, level) in [
        ("tiny-orchestra/celliPizz/D3.mp3", 2.0, -9.0),
        ("tiny-orchestra/violinsPizz/A3.mp3", 2.2, -12.0),
    ] {
        let string = bend(&lib.hit(name).cut(0.0, 0.9).mid(), |t| {
            speed * semitones(-17.0 * (1.0 - (-t * 13.0).exp()))
        });
        let string: Vec<f32> = string
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-(i as f32) / crate::dsp::SR / 0.09).exp())
            .collect();
        stem.put_mono(&string, at(SNAP).db(level).pan(0.1).plain(-20.0));
    }
    // The two ends whip away from each other, and the tone goes out of them.
    for (side, midi) in [(-1.0_f32, 90.0), (1.0, 86.0)] {
        let tone = glass(lib, midi, 1.4, 0.002, 0.1);
        let tone = bend(&tone, |t| semitones(-22.0 * (1.0 - (-t * 9.0).exp())));
        let tone: Vec<f32> = tone
            .iter()
            .enumerate()
            .map(|(i, v)| v * (-(i as f32) / crate::dsp::SR / 0.075).exp())
            .collect();
        stem.put(
            &panned(&tone, |t| side * (0.1 + 3.0 * t).min(0.95)),
            at(SNAP + 0.006).db(-15.0).plain(-13.0),
        );
    }
    // It tumbles out of the picture. One only hears it fall onto the water, dull and below,
    // and then it is close, and alone, and nothing else is left.
    let tumble = TUMBLE;
    let dull = [
        Biquad::lowpass(1500.0, 0.6),
        Biquad::lowpass(2600.0, 0.6),
        Biquad::highpass(90.0, 0.7),
    ];
    for (late, speed, level, pan) in [(0.0, 1.0, -7.5, -0.12), (0.15, 1.35, -19.0, 0.0)] {
        let hit = lib
            .get("earshot/splash-plunge.mp3")
            .cut(0.1, 0.66)
            .trimmed()
            .repitch(0.95 * speed)
            .filter(&dull)
            .peak_at(0.0)
            .fade(0.0, 0.25);
        stem.put(&hit, at(tumble + late).db(level).pan(pan).plain(-14.0));
    }
    let soft = piece(lib, "earshot/thump-soft.mp3", 1.5, 0.2)
        .filter(&[Biquad::lowpass(500.0, 0.6), Biquad::highpass(90.0, 0.7)])
        .peak_at(0.0);
    stem.put(&soft, at(tumble).db(-19.0).pan(-0.1));
    // It shakes the water out of its feathers.
    f.ruffle(&mut stem, (tumble + 0.04, SHAKEN), -34.0, &mut rng);
    f.drip(
        &mut stem,
        (tumble + 0.25, CALL - 0.35),
        |t| {
            curve(
                &[(0.2, 8.0), (0.5, 4.0), (0.8, 1.4), (1.6, 0.7)],
                t - tumble,
            )
        },
        |t| curve(&[(0.2, -29.0), (0.7, -33.0), (1.6, -34.0)], t - tumble),
        0.5,
        &mut rng,
    );
    // It breathes in: there is an idea.
    let breath = lib
        .get("earshot/whoosh-cloth.mp3")
        .peak_at(0.0)
        .repitch(1.3)
        .filter(&[Biquad::highpass(700.0, 0.6)])
        .fade(0.1, 0.12);
    stem.put(&breath, at(IDEA).db(-31.0).plain(-14.0));
    stem
}
