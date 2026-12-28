//! The dark room at both ends of the film: a person, a keyboard and a cursor.

use super::Foley;
use crate::clock::{
    BLACK, DIVE, DOUBLE_TAKE, FALL, HOME, LANDED, NEXT, NEXT_ENTER, NEXT_KEYS, NEXT_PROMPT, PROMPT, REPLY, REPLY_KEYS,
    REQUEST, REQUEST_ENTER, REQUEST_KEYS,
};
use crate::dsp::{Biquad, Rng, curve, db, semitones, smooth};
use crate::foley::{bed, crumbs, key, lowpassed, piece, scatter, sweep};
use crate::mixer::{Stem, at, wobble};
use crate::sample::Stereo;
use crate::wings::{FIRST, Flyer};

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
        let voice = [Biquad::low_shelf(260.0, 4.0), Biquad::high_shelf(7000.0, -3.0)];
        stem.put(&sound.down.repitch(speed).peak_at(0.0).filter(&voice), spot);
        let hold = if enter { 0.135 } else { rng.range(0.078, 0.105).min((until - time) * 0.75) };
        let up = sound.up.repitch(speed * 1.03).peak_at(-6.0).filter(&voice);
        stem.put(&up, spot.starting(time + hold));
        // The desk under the keyboard.
        let desk = piece(self.lib, "earshot/tap-soft.mp3", 0.62 + wobble(rng, 0.03), 0.25);
        let desk = desk.each(|x| *x = lowpassed(std::mem::take(x), 210.0)).peak_at(0.0);
        stem.put(&desk, spot.db(if enter { -7.0 } else { -14.0 }));
        if enter {
            for (pack, down) in [(DEEP, -5.0), ("novelkeys-cream", -9.0)] {
                if let Some(low) = key(self.lib, pack, "Enter", 0) {
                    stem.put(&low.down.repitch(0.86).peak_at(0.0), spot.db(down));
                    stem.put(&low.up.repitch(0.92).peak_at(0.0), spot.starting(time + hold + 0.004).db(down - 9.0));
                }
            }
            let thump = piece(self.lib, "earshot/knock-desk.mp3", 0.55, 0.4);
            stem.put(&thump.each(|x| *x = lowpassed(std::mem::take(x), 300.0)).peak_at(0.0), spot.db(-9.0));
        }
    }

    fn type_line(&self, stem: &mut Stem, text: &str, times: &[f32], level: f32, rng: &mut Rng) {
        for (i, (c, &time)) in text.chars().zip(times).enumerate() {
            let next = times.get(i + 1).copied().unwrap_or(time + 0.5);
            // The first letter of a word is hit with more intent.
            let accent = if i == 0 || text[..i].ends_with(' ') { 1.5 } else { 0.0 };
            self.press(stem, time, c, level + accent, next, rng);
        }
    }

    /// The empty room, and the hum of the light in the cursor while it is on.
    fn quiet(&self, stem: &mut Stem, (from, to): (f32, f32), level: impl Fn(f32) -> f32, on: impl Fn(f32) -> bool) {
        let tone = bed(&self.lib.get("asset-library/Soundscape/Bed/Bed-Room-Tone.ogg"), to - from, 2.0);
        stem.put(&tone.shape(|t| db(-55.0) * level(from + t)), at(from));
        let hum = bed(&self.lib.get("asset-library/Soundscape/Details/Detail-Neon-Hum.ogg"), to - from, 1.0);
        let hum = hum.filter(&[Biquad::highpass(90.0, 0.7), Biquad::lowpass(2600.0, 0.6)]);
        let (mut glow, mut step) = (0.0_f32, 0);
        let glows: Vec<f32> = (0..hum.len())
            .map(|_| {
                let goal = if on(from + step as f32 / crate::dsp::SR) { 1.0 } else { 0.0 };
                step += 1;
                glow += (goal - glow) * 0.0009;
                glow
            })
            .collect();
        let hum = hum.each(|x| {
            for (v, g) in x.iter_mut().zip(&glows) {
                *v *= g * db(-53.0);
            }
        });
        stem.put(&hum.shape(|t| level(from + t)), at(from).width(0.4));
        // The tube ticks when it comes on.
        let tick = piece(self.lib, "earshot/hover_tick-air.mp3", 1.6, 0.05);
        let mut before = false;
        for i in 0..((to - from) * 200.0) as usize {
            let t = from + i as f32 / 200.0;
            if on(t) && !before {
                stem.put(&tick, at(t).db(-41.0 + crate::dsp::to_db(level(t).max(0.01))).room(-8.0));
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
        let since = REQUEST_KEYS[..typed].last().map_or(t - PROMPT, |key| t - key - 0.1);
        t > PROMPT && t < FALL && (blinking(since) || t > REQUEST_ENTER - 0.3)
    };
    f.quiet(&mut stem, (0.0, FALL + 0.3), |t| smooth(0.0, 0.5, t) * smooth(FALL + 0.2, FALL - 0.1, t), on);
    // A sleeve on the desk: somebody is here.
    let sleeve = piece(f.lib, "game-sounds/rpg-audio/cloth3.mp3", 0.8, 0.6).filter(&[Biquad::lowpass(3500.0, 0.6)]);
    stem.put(&sleeve, at(1.12).db(-33.0).pan(0.2).room(-10.0));
    f.type_line(&mut stem, REQUEST, &REQUEST_KEYS, -13.0, &mut rng);
    f.press(&mut stem, REQUEST_ENTER, '\n', -7.5, REQUEST_ENTER + 1.0, &mut rng);
    stem
}

/// The first bird comes home: wings from far away, two feet on a line of text.
pub fn home(f: &Foley) -> Stem {
    let mut rng = Rng::new(2);
    let mut stem = Stem::between(HOME - 0.5, NEXT_PROMPT + 1.5);
    let path = |t: f32| {
        let left = ((LANDED - t) / 2.6).clamp(0.0, 1.0).powf(1.25);
        [4.5 * left * (0.4 + (t * 1.3).sin()), 0.2 + 7.0 * left, 1.1 + 11.0 * left]
    };
    // It glides, beats, glides, and brakes with quick small beats.
    let force = |t: f32| {
        curve(&[(105.0, 0.55), (105.7, 0.6), (105.75, 0.0), (106.15, 0.0), (106.2, 0.6), (106.9, 0.72), (107.35, 0.86), (107.46, 0.4), (107.5, 0.0)], t)
    };
    let rate = |t: f32| curve(&[(105.0, 0.92), (106.6, 1.0), (107.4, 1.5)], t);
    f.wings.fly(&mut stem, Flyer { size: 0.9, rate: 7.4, db: -8.0, feathers: FIRST }, (HOME, LANDED), rate, force, path, at(0.0).sky(-16.0).room(-20.0), &mut rng);
    // Two feet, one after the other, and the feathers settle.
    let foot = |speed: f32| piece(f.lib, "earshot/tap-fingertip.mp3", speed, 0.12).filter(&[Biquad::highpass(180.0, 0.7)]).peak_at(0.0);
    stem.put(&foot(1.35), at(LANDED).db(-19.0).pan(-0.04).room(-9.0));
    stem.put(&foot(1.6), at(LANDED + 0.062).db(-23.0).pan(0.05).room(-9.0));
    let fluff = piece(f.lib, "earshot/cloth-rustle.mp3", 1.7, 0.28).filter(&[Biquad::highpass(500.0, 0.6)]).fade(0.05, 0.15);
    stem.put(&fluff, at(LANDED + 0.12).db(-29.0).room(-12.0));
    f.quiet(
        &mut stem,
        (HOME + 1.0, NEXT_PROMPT + 1.4),
        |t| smooth(HOME + 1.2, LANDED, t) * smooth(NEXT_PROMPT + 1.4, NEXT_PROMPT + 0.4, t),
        |t| (LANDED..NEXT_PROMPT).contains(&t),
    );
    // `done.` The bird types it: the same keys, touched by something that weighs nothing.
    for (i, (c, &time)) in REPLY.chars().zip(&REPLY_KEYS).enumerate() {
        let (name, place) = on_board(c);
        let Some(sound) = key(f.lib, BOARD, &name, 0) else { continue };
        let soft = [Biquad::lowpass(3800.0, 0.6), Biquad::highpass(200.0, 0.7)];
        let last = i + 1 == REPLY.len();
        let spot = at(time).db(if last { -23.0 } else { -25.5 }).pan(0.2 * place).room(-9.0);
        stem.put(&sound.down.repitch(1.12).peak_at(0.0).filter(&soft), spot);
        stem.put(&sound.up.repitch(1.15).peak_at(-9.0).filter(&soft), spot.starting(time + 0.07));
        let glint = piece(f.lib, "earshot/tick-glass.mp3", [1.0, 1.122, 1.26, 1.498, 2.0][i] * semitones(2.3), 0.5);
        stem.put(&glint, at(time).db(if last { -34.0 } else { -40.0 }).pan(0.2 * place).room(-6.0));
    }
    stem
}

/// The person answers, the bird hops along, and does not believe it.
pub fn answer(f: &Foley) -> Stem {
    let mut rng = Rng::new(3);
    let mut stem = Stem::between(NEXT_PROMPT - 0.5, 120.0);
    let on = |t: f32| (NEXT_PROMPT..BLACK).contains(&t);
    f.quiet(&mut stem, (NEXT_PROMPT - 0.4, BLACK + 0.05), |t| smooth(NEXT_PROMPT - 0.4, NEXT_PROMPT + 0.6, t) * smooth(BLACK, BLACK - 0.03, t), on);
    f.type_line(&mut stem, NEXT, &NEXT_KEYS, -13.0, &mut rng);
    f.press(&mut stem, NEXT_ENTER, '\n', -8.5, NEXT_ENTER + 1.0, &mut rng);
    // It lands on the next cell a moment after every key.
    let taps = ["earshot/tap-fingertip.mp3", "earshot/fingers-drumming.mp3", "earshot/tap-soft.mp3"];
    let steps: Vec<Vec<f32>> = taps
        .iter()
        .flat_map(|name| crumbs(&f.lib.hit(name).mid(), 5, (0.03, 0.05), &mut Rng::new(31)))
        .collect();
    let column = |i: usize| -0.3 + 0.6 * i as f32 / NEXT_KEYS.len() as f32;
    for (i, &time) in NEXT_KEYS.iter().enumerate() {
        for (late, level) in [(0.066, -25.0), (0.081, -29.0)] {
            let step = Stereo::mono(steps[rng.below(steps.len())].clone()).repitch(rng.range(1.5, 1.9)).filter(&[Biquad::highpass(300.0, 0.7)]);
            stem.put(&step, at(time + late).db(level + wobble(&mut rng, 1.5)).pan(column(i)).room(-10.0));
        }
    }
    let mut sing = |time: f32, sound: Vec<f32>, level: f32, pan: f32| {
        stem.put_mono(&sound, at(time).db(level).pan(pan).room(-9.0).sky(-24.0));
    };
    // `nice.` pleases it; `now` makes it look up.
    let mut voice = Rng::new(32);
    sing(112.02, f.birds.songs[1].at_note(97.0, 0.6, 0.5, &mut voice), -21.0, column(5));
    sing(112.2, f.birds.falls[1].at_note(98.0, 0.9, 0.5, &mut voice), -22.0, column(5));
    sing(112.985, f.birds.falls[2].at_note(95.0, 0.9, 0.4, &mut voice), -25.0, column(9));
    sing(113.585, f.birds.songs[2].at_note(98.0, 0.65, 0.5, &mut voice), -24.0, column(13));
    // Enter lifts it off its feet.
    sing(NEXT_ENTER + 0.05, f.birds.falls[0].at_note(100.0, 0.7, 0.6, &mut voice), -23.0, 0.25);
    for (late, level) in [(0.19, -22.0), (0.225, -26.0)] {
        stem.put(&Stereo::mono(steps[rng.below(steps.len())].clone()).repitch(1.4), at(NEXT_ENTER + late).db(level).pan(0.25).room(-10.0));
    }
    // `the sun?`
    let mut voice = Rng::new(33);
    let ask = f.birds.songs[3].sing(1.15, 0.6, &mut voice, |hz, place| hz * 0.85 * semitones(6.0 * smooth(0.4, 1.0, place)));
    let peep = f.birds.falls[1].at_note(94.0, 0.8, 0.5, &mut voice);
    stem.put_mono(&peep, at(DOUBLE_TAKE).db(-20.0).pan(0.24).room(-9.0));
    stem.put_mono(&ask, at(DOUBLE_TAKE + 0.17).db(-17.0).pan(0.24).room(-9.0));
    // A sigh: a small sinking voice inside a breath.
    let sigh = f.birds.songs[0].sing(1.15, 0.3, &mut voice, |hz, place| hz * 0.62 * semitones(-8.0 * place));
    stem.put_mono(&sigh, at(DIVE - 0.02).db(-23.0).pan(0.2).room(-10.0));
    let breath = piece(f.lib, "game-sounds/opengameart/breath-2.mp3", 1.35, 0.3).filter(&[Biquad::highpass(500.0, 0.6)]);
    stem.put(&breath, at(DIVE).db(-30.0).pan(0.2).room(-12.0));
    // Wings pressed to the body, and out of the picture.
    let mut dive = bed(&f.lib.get("earshot/wind-gale.mp3"), BLACK - DIVE - 0.08, 1.0);
    dive = dive.each(|x| sweep(x, 1, 1.1, |t| curve(&[(0.0, 500.0), (0.3, 2600.0), (0.36, 900.0)], t)));
    let dive = dive.shape(|t| db(curve(&[(0.0, -50.0), (0.12, -30.0), (0.27, -14.0), (0.335, -26.0)], t))).fade(0.01, 0.012);
    stem.put(&dive, at(DIVE + 0.08).pan(0.35).sky(-12.0));
    f.wings.fly(&mut stem, Flyer { size: 0.8, rate: 12.0, db: -8.0, feathers: FIRST }, (DIVE + 0.06, DIVE + 0.24), |_| 1.0, |_| 0.9, |_| [0.4, 0.0, 1.0], at(0.0).room(-14.0), &mut rng);
    // Down feathers in the air: the last thing that moves.
    let down = crumbs(&f.lib.hit("game-sounds/rpg-audio/cloth1.mp3").mid(), 12, (0.04, 0.08), &mut rng);
    scatter(&mut rng, (DIVE + 0.1, BLACK - 0.05), |_| 40.0, |rng, t| {
        let bit = &down[rng.below(down.len())];
        stem.put_mono(bit, at(t).db(-36.0 + wobble(rng, 3.0)).pan(rng.range(0.0, 0.6)).room(-10.0));
    });
    stem
}
