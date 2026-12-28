//! The dark room at both ends of the film: a person, a keyboard and a cursor.

use super::Foley;
use crate::action::{BACK, GLIDES, HAPPY};
use crate::clock::{
    BLACK, DIVE, DOUBLE_TAKE, FALL, HOME, LANDED, NEXT, NEXT_ENTER, NEXT_KEYS, NEXT_PROMPT, PROMPT,
    REPLY, REPLY_KEYS, REQUEST, REQUEST_ENTER, REQUEST_KEYS,
};
use crate::dsp::{Biquad, Rng, curve, db, semitones, smooth};
use crate::foley::{bed, chip, crumbs, key, lowpassed, piece, scatter, sweep};
use crate::mixer::{Stem, at, wobble};
use crate::sample::Stereo;
use crate::wings::{FIRST, Flyer, Motion};

/// The keyboard of the person, and one with a deeper voice for the way it stands on the desk.
const BOARD: &str = "cherry-mx-brown-pbt";
const DEEP: &str = "topre-purple-hybrid-pbt";

const ROWS: [&str; 3] = ["qwertyuiop", "asdfghjkl;", "zxcvbnm,./"];

/// The name of a key in the sound packs and its place between the left and the right hand.
fn on_board(c: char) -> (String, f32) {
    let c = c.to_ascii_lowercase();
    let name = match c {
        ' ' => "Space".to_owned(),
        '.' => "Period".to_owned(),
        '\n' => "Enter".to_owned(),
        c => format!("Key{}", c.to_ascii_uppercase()),
    };
    let column = ROWS.iter().find_map(|row| row.find(c));
    let place = match c {
        '\n' => 1.0,
        _ => column.map_or(0.0, |i| i as f32 / 4.5 - 1.0),
    };
    (name, place)
}

impl Foley<'_> {
    /// One key press of the person, with its way back up.
    fn press(&self, stem: &mut Stem, time: f32, c: char, level: f32, until: f32, rng: &mut Rng) {
        let (name, place) = on_board(c);
        let enter = c == '\n';
        let Some(sound) = key(self.lib, BOARD, &name, 0) else {
            self.lib.report(format!("no key {name}"));
            return;
        };
        let speed = 1.0 + wobble(rng, 0.012);
        let level = level + wobble(rng, 1.3) + if c == ' ' { -1.0 } else { 0.0 };
        let spot = at(time).db(level).pan(0.3 * place).room(-13.0);
        // A little body, a little less hiss: the ear is close, but not inside the switch.
        let voice = [
            Biquad::low_shelf(260.0, 4.0),
            Biquad::high_shelf(7000.0, -3.0),
        ];
        stem.put(&sound.down.repitch(speed).peak_at(0.0).filter(&voice), spot);
        let hold = if enter {
            0.135
        } else {
            rng.range(0.078, 0.105).min((until - time) * 0.75)
        };
        let up = sound.up.repitch(speed * 1.03).peak_at(-6.0).filter(&voice);
        stem.put(&up, spot.starting(time + hold));
        // The desk under the keyboard.
        let desk = piece(
            self.lib,
            "earshot/knock-table.mp3",
            0.85 + wobble(rng, 0.04),
            0.25,
        );
        let desk = desk
            .each(|x| *x = lowpassed(std::mem::take(x), 210.0))
            .peak_at(0.0);
        stem.put(&desk, spot.db(if enter { -7.0 } else { -14.0 }));
        if enter {
            for (pack, down) in [(DEEP, -5.0), ("novelkeys-cream", -9.0)] {
                if let Some(low) = key(self.lib, pack, "Enter", 0) {
                    stem.put(&low.down.repitch(0.86).peak_at(0.0), spot.db(down));
                    stem.put(
                        &low.up.repitch(0.92).peak_at(0.0),
                        spot.starting(time + hold + 0.004).db(down - 9.0),
                    );
                }
            }
            let thump = piece(self.lib, "earshot/knock-table.mp3", 0.52, 0.5);
            stem.put(
                &thump
                    .each(|x| *x = lowpassed(std::mem::take(x), 300.0))
                    .peak_at(0.0),
                spot.db(-9.0),
            );
        }
    }

    fn type_line(&self, stem: &mut Stem, text: &str, times: &[f32], level: f32, rng: &mut Rng) {
        for (i, (c, &time)) in text.chars().zip(times).enumerate() {
            let next = times.get(i + 1).copied().unwrap_or(time + 0.5);
            // The first letter of a word is hit with more intent.
            let accent = if i == 0 || text[..i].ends_with(' ') {
                1.5
            } else {
                0.0
            };
            self.press(stem, time, c, level + accent, next, rng);
        }
    }

    /// The empty room, and the hum of the light in the cursor while it is on.
    fn quiet(
        &self,
        stem: &mut Stem,
        (from, to): (f32, f32),
        level: impl Fn(f32) -> f32,
        on: impl Fn(f32) -> bool,
    ) {
        // Without the rumble of the house: it would be a car in front of the window.
        let tone = bed(
            &self
                .lib
                .get("asset-library/Soundscape/Bed/Bed-Room-Tone.ogg"),
            to - from,
            2.0,
        )
        .filter(&[Biquad::highpass(220.0, 0.6), Biquad::highpass(160.0, 0.7)]);
        stem.put(&tone.shape(|t| db(-52.0) * level(from + t)), at(from));
        let hum = bed(
            &self
                .lib
                .get("asset-library/Soundscape/Details/Detail-Neon-Hum.ogg"),
            to - from,
            1.0,
        );
        let hum = hum.filter(&[
            Biquad::highpass(90.0, 0.7),
            Biquad::soft_low(700.0),
            Biquad::lowpass(3500.0, 0.6),
        ]);
        let (mut glow, mut step) = (0.0_f32, 0);
        let glows: Vec<f32> = (0..hum.len())
            .map(|_| {
                let goal = if on(from + step as f32 / crate::dsp::SR) {
                    1.0
                } else {
                    0.0
                };
                step += 1;
                glow += (goal - glow) * 0.0009;
                glow
            })
            .collect();
        let hum = hum.each(|x| {
            for (v, g) in x.iter_mut().zip(&glows) {
                *v *= g * db(-58.0);
            }
        });
        stem.put(&hum.shape(|t| level(from + t)), at(from).width(0.4));
        // The tube ticks when it comes on.
        let tick = piece(self.lib, "earshot/tick-soft.mp3", 1.3, 0.04);
        let mut before = false;
        for i in 0..((to - from) * 200.0) as usize {
            let t = from + i as f32 / 200.0;
            if on(t) && !before {
                stem.put(
                    &tick,
                    at(t)
                        .db(-43.0 + crate::dsp::to_db(level(t).max(0.01)))
                        .room(-8.0),
                );
            }
            before = on(t);
        }
    }
}

/// The cursor blinks like in the picture: it stays lit after a key, then blinks.
fn blinking(since: f32) -> bool {
    since.max(0.0) % 1.06 < 0.62
}

pub fn prompt(f: &Foley) -> Stem {
    let mut rng = Rng::new(1);
    let mut stem = Stem::between(0.0, 7.0);
    let on = |t: f32| {
        let typed = REQUEST_KEYS.partition_point(|key| *key <= t);
        let since = REQUEST_KEYS[..typed]
            .last()
            .map_or(t - PROMPT, |key| t - key - 0.1);
        t > PROMPT && t < FALL && (blinking(since) || t > REQUEST_ENTER - 0.3)
    };
    f.quiet(
        &mut stem,
        (0.0, FALL + 0.3),
        |t| smooth(0.0, 0.5, t) * smooth(FALL + 0.2, FALL - 0.1, t),
        on,
    );
    // A sleeve on the desk: somebody is here.
    let sleeve = piece(f.lib, "game-sounds/rpg-audio/cloth3.mp3", 0.8, 0.6)
        .filter(&[Biquad::lowpass(3500.0, 0.6)]);
    stem.put(&sleeve, at(1.12).db(-33.0).pan(0.2).room(-10.0));
    f.type_line(&mut stem, REQUEST, &REQUEST_KEYS, -13.0, &mut rng);
    f.press(
        &mut stem,
        REQUEST_ENTER,
        '\n',
        -7.5,
        REQUEST_ENTER + 1.0,
        &mut rng,
    );
    stem
}

impl Foley<'_> {
    /// Single steps of small feet: finger tips on wood, one by one.
    fn feet(&self) -> Vec<Stereo> {
        let taps = [
            (
                "earshot/tap-fingertip.mp3",
                [0.0925, 0.153, 0.2925].as_slice(),
            ),
            (
                "earshot/fingers-drumming.mp3",
                &[0.018, 0.073, 0.148, 0.218, 0.283],
            ),
            ("earshot/hover-fingertip.mp3", &[0.004, 0.0585]),
        ];
        let single = |name: &str, from: f32| {
            self.lib
                .get(name)
                .cut(from, from + 0.055)
                .trimmed()
                .filter(&[Biquad::highpass(180.0, 0.7)])
                .peak_at(0.0)
                .fade(0.0005, 0.02)
        };
        taps.iter()
            .flat_map(|(name, starts)| starts.iter().map(move |from| single(name, *from)))
            .collect()
    }
}

/// The first bird comes home: wings from far away, two feet on a line of text.
pub fn home(f: &Foley) -> Stem {
    let mut rng = Rng::new(2);
    let mut stem = Stem::between(HOME - 0.5, NEXT_PROMPT + 1.5);
    let path = |t: f32| {
        let left = ((LANDED - t) / 2.6).clamp(0.0, 1.0).powf(1.25);
        [
            4.5 * left * (0.4 + (t * 1.3).sin()),
            0.2 + 7.0 * left,
            1.1 + 11.0 * left,
        ]
    };
    // It glides, beats, glides, and brakes with quick small beats.
    let force = |t: f32| {
        if (GLIDES.0..GLIDES.1).contains(&t) {
            return 0.0;
        }
        curve(
            &[
                (105.0, 0.2),
                (105.4, 0.55),
                (106.2, 0.62),
                (106.9, 0.6),
                (107.3, 0.6),
                (107.46, 0.35),
                (107.5, 0.0),
            ],
            t,
        )
    };
    let rate = |t: f32| {
        curve(
            &[(105.0, 0.95), (106.4, 0.95), (106.8, 1.06), (107.45, 1.0)],
            t,
        )
    };
    f.wings.fly(
        &mut stem,
        Flyer {
            size: 0.8,
            rate: 7.4,
            db: -9.0,
        },
        (HOME, LANDED),
        Motion { rate, force, path },
        at(0.0).sky(-16.0).room(-20.0),
        &mut rng,
    );
    // Two feet, one after the other, and the feathers settle.
    let feet = f.feet();
    stem.put(
        &feet[1].clone().repitch(1.3),
        at(LANDED).db(-15.0).pan(-0.04).room(-9.0),
    );
    stem.put(
        &feet[2].clone().repitch(1.55),
        at(LANDED + 0.062).db(-18.0).pan(0.05).room(-9.0),
    );
    let fluff = piece(f.lib, "earshot/cloth-rustle.mp3", 1.7, 0.28)
        .filter(&[Biquad::highpass(500.0, 0.6)])
        .fade(0.05, 0.15);
    stem.put(&fluff, at(LANDED + 0.12).db(-29.0).room(-12.0));
    // It is pleased with its work: feathers up, eyes closed, a few low notes for itself.
    let fluff = piece(f.lib, "earshot/cloth-rustle.mp3", 1.25, 0.5)
        .filter(&[Biquad::highpass(400.0, 0.6)])
        .fade(0.12, 0.2);
    stem.put(&fluff, at(HAPPY).db(-30.0).pan(0.1).room(-12.0));
    for (late, note, long, level) in [(0.16, 93.0, 0.7, -26.0), (0.33, 98.0, 0.9, -27.0)] {
        let hum = f.birds.falls[1].at_note(note, long, 0.25, &mut rng);
        stem.put_mono(&hum, at(HAPPY + late).db(level).pan(0.1).room(-9.0));
    }
    // Then it sees that somebody wants to write, and hops out of the way.
    let up = |t: f32| curve(&[(BACK.0, 0.85), (BACK.1 - 0.02, 0.7), (BACK.1, 0.0)], t);
    f.wings.fly(
        &mut stem,
        Flyer { db: -16.0, ..FIRST },
        BACK,
        Motion {
            rate: |_| 1.15,
            force: up,
            path: |t: f32| [0.1 - 1.4 * (t - BACK.0), 0.1, 1.0],
        },
        at(0.0).room(-16.0),
        &mut rng,
    );
    stem.put(
        &feet[0].clone().repitch(1.45),
        at(BACK.1).db(-23.0).pan(-0.3).room(-9.0),
    );
    f.quiet(
        &mut stem,
        (HOME + 1.0, NEXT_PROMPT + 1.4),
        |t| smooth(HOME + 1.2, LANDED, t) * smooth(NEXT_PROMPT + 1.4, NEXT_PROMPT + 0.4, t),
        |t| (LANDED..NEXT_PROMPT).contains(&t),
    );
    // `done.` The bird types it: the same keys, touched by something that weighs nothing.
    for (i, (c, &time)) in REPLY.chars().zip(&REPLY_KEYS).enumerate() {
        let (name, place) = on_board(c);
        let Some(sound) = key(f.lib, BOARD, &name, 0) else {
            continue;
        };
        let soft = [
            Biquad::low_shelf(260.0, 3.0),
            Biquad::high_shelf(5000.0, -5.0),
        ];
        let last = i + 1 == REPLY.len();
        let spot = at(time)
            .db(if last { -14.5 } else { -17.0 })
            .pan(0.2 * place)
            .room(-10.0);
        stem.put(&sound.down.repitch(1.06).peak_at(0.0).filter(&soft), spot);
        stem.put(
            &sound.up.repitch(1.08).peak_at(-7.0).filter(&soft),
            spot.starting(time + 0.075),
        );
        // Where it touches the glass of the screen, there is a trace of light.
        let glint = chip(f.lib, [86.0, 88.0, 90.0, 93.0, 98.0][i], 0.45);
        stem.put_mono(
            &glint,
            at(time)
                .db(if last { -34.0 } else { -41.0 })
                .pan(0.2 * place)
                .room(-6.0),
        );
    }
    stem
}

/// The person answers, the bird hops along, and does not believe it.
pub fn answer(f: &Foley) -> Stem {
    let mut rng = Rng::new(3);
    let mut stem = Stem::between(NEXT_PROMPT - 0.5, 120.0);
    let on = |t: f32| (NEXT_PROMPT..BLACK).contains(&t);
    f.quiet(
        &mut stem,
        (NEXT_PROMPT - 0.4, BLACK + 0.05),
        |t| smooth(NEXT_PROMPT - 0.4, NEXT_PROMPT + 0.6, t) * smooth(BLACK, BLACK - 0.03, t),
        on,
    );
    f.type_line(&mut stem, NEXT, &NEXT_KEYS, -13.0, &mut rng);
    f.press(
        &mut stem,
        NEXT_ENTER,
        '\n',
        -12.0,
        NEXT_ENTER + 1.0,
        &mut rng,
    );
    // It lands on the next cell a moment after every key.
    let feet = f.feet();
    let column = |i: usize| -0.3 + 0.6 * i as f32 / NEXT_KEYS.len() as f32;
    for (i, &time) in NEXT_KEYS.iter().enumerate() {
        for (late, level) in [(0.072, -24.0), (0.086, -28.0)] {
            let step = feet[rng.below(feet.len())]
                .clone()
                .repitch(rng.range(1.5, 1.9))
                .filter(&[Biquad::highpass(300.0, 0.7)]);
            stem.put(
                &step,
                at(time + late)
                    .db(level + wobble(&mut rng, 1.5))
                    .pan(column(i))
                    .room(-10.0),
            );
        }
    }
    let mut sing = |time: f32, sound: Vec<f32>, level: f32, pan: f32| {
        stem.put_mono(&sound, at(time).db(level).pan(pan).room(-9.0).sky(-24.0));
    };
    // `nice.` pleases it; `now` makes it look up.
    let mut voice = Rng::new(32);
    sing(
        112.02,
        f.birds.songs[1].at_note(97.0, 0.6, 0.5, &mut voice),
        -21.0,
        column(5),
    );
    sing(
        112.2,
        f.birds.falls[1].at_note(98.0, 0.9, 0.5, &mut voice),
        -22.0,
        column(5),
    );
    sing(
        112.985,
        f.birds.falls[2].at_note(95.0, 0.9, 0.4, &mut voice),
        -25.0,
        column(9),
    );
    sing(
        113.585,
        f.birds.songs[2].at_note(98.0, 0.65, 0.5, &mut voice),
        -24.0,
        column(13),
    );
    // Enter lifts it off its feet.
    sing(
        NEXT_ENTER + 0.05,
        f.birds.falls[0].at_note(100.0, 0.7, 0.6, &mut voice),
        -21.0,
        0.25,
    );
    let scared = |t: f32| curve(&[(NEXT_ENTER, 0.95), (NEXT_ENTER + 0.3, 0.6)], t);
    f.wings.fly(
        &mut stem,
        Flyer { db: -15.0, ..FIRST },
        (NEXT_ENTER + 0.03, NEXT_ENTER + 0.3),
        Motion {
            rate: |_| 1.1,
            force: scared,
            path: |_| [0.35, 0.1, 1.0],
        },
        at(0.0).room(-14.0),
        &mut rng,
    );
    for (late, level) in [(0.19, -20.0), (0.225, -25.0)] {
        stem.put(
            &feet[rng.below(feet.len())].clone().repitch(1.4),
            at(NEXT_ENTER + late).db(level).pan(0.25).room(-10.0),
        );
    }
    // `the sun?` The question from the plain, and now it goes all the way up.
    let mut voice = Rng::new(33);
    let [peep, ask] = f.birds.question(116.0, 0.34, &mut voice);
    stem.put_mono(&peep, at(DOUBLE_TAKE).db(-19.0).pan(0.24).room(-9.0));
    stem.put_mono(&ask, at(DOUBLE_TAKE + 0.175).db(-14.0).pan(0.24).room(-9.0));
    // A sigh: a small sinking voice inside a breath.
    let sigh = f.birds.songs[0].sing(1.15, 0.3, &mut voice, |hz, place| {
        hz * 0.62 * semitones(-8.0 * place)
    });
    stem.put_mono(&sigh, at(DIVE - 0.02).db(-23.0).pan(0.2).room(-10.0));
    let breath = piece(f.lib, "game-sounds/opengameart/breath-2.mp3", 1.35, 0.3)
        .filter(&[Biquad::highpass(500.0, 0.6)]);
    stem.put(&breath, at(DIVE).db(-30.0).pan(0.2).room(-12.0));
    // Wings pressed to the body, and out of the picture.
    let mut dive = bed(
        &f.lib.get("earshot/wind-gale.mp3"),
        BLACK - DIVE - 0.08,
        1.0,
    );
    dive = dive.each(|x| sweep(x, 1, 1.1, |t| curve(&[(0.0, 500.0), (0.32, 2600.0)], t)));
    let dive = dive
        .shape(|t| {
            db(curve(
                &[(0.0, -50.0), (0.12, -32.0), (0.26, -19.0), (0.32, -13.0)],
                t,
            ))
        })
        .fade(0.01, 0.012);
    stem.put(&dive, at(DIVE + 0.08).pan(0.35).sky(-12.0));
    f.wings.fly(
        &mut stem,
        Flyer {
            rate: 10.0,
            db: -10.0,
            ..FIRST
        },
        (DIVE + 0.06, DIVE + 0.24),
        Motion {
            rate: |_| 1.0,
            force: |_| 0.9,
            path: |_| [0.4, 0.0, 1.0],
        },
        at(0.0).room(-14.0),
        &mut rng,
    );
    // Down feathers in the air: the last thing that moves.
    let down = crumbs(
        &f.lib.hit("game-sounds/rpg-audio/cloth1.mp3").mid(),
        12,
        (0.04, 0.08),
        &mut rng,
    );
    scatter(
        &mut rng,
        (DIVE + 0.1, BLACK - 0.05),
        |_| 40.0,
        |rng, t| {
            let bit = &down[rng.below(down.len())];
            stem.put_mono(
                bit,
                at(t)
                    .db(-36.0 + wobble(rng, 3.0))
                    .pan(rng.range(0.0, 0.6))
                    .room(-10.0),
            );
        },
    );
    stem
}
