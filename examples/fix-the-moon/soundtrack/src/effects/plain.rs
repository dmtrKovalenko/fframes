//! The fall, the still water, and one bird alone with the stones.

use std::f32::consts::TAU;

use super::{Foley, seconds};
use crate::clock::{
    CALL, CHIRP, CLOUDS, FALL, PULL, REQUEST_ENTER, REVEAL, SHAKE, SNAP, SPLASH, TAKEOFF, TIE, TOUCHES, UNFOLD,
};
use crate::dsp::{Biquad, Rng, curve, db, filter, hertz, mix, peak, repitch, scale, semitones, smooth};
use crate::foley::{bed, bend, crumbs, glass, highpassed, lowpassed, panned, piece, resonate, scatter, sub, sweep, texture};
use crate::mixer::{Stem, at, wobble};
use crate::sample::Stereo;
use crate::wings::{FIRST, Flyer};

const DRIP: &str = "asset-library/Effects/Interior/Drip-Single.ogg";
const DROP: &str = "game-sounds/freesound/drip-2.mp3";
const PLONK: &str = "game-sounds/opengameart/splash-4.mp3";

impl Foley<'_> {
    /// Short recorded drops of many sizes.
    pub(super) fn drops(&self) -> Vec<Stereo> {
        let part = |name: &str, from: f32, to: f32| self.lib.get(name).cut(from, to).trimmed().peak_at(0.0).fade(0.0, 0.03);
        let few = "game-sounds/freesound/drip-1.mp3";
        vec![
            part(few, 0.0, 0.14),
            part(few, 0.54, 0.7),
            part(few, 1.1, 1.24),
            part("game-sounds/freesound/drip-4.mp3", 0.03, 0.17),
            part("earshot/water-drop.mp3", 0.0, 0.068),
            part("earshot/bubble-rise.mp3", 0.31, 0.37),
            part("earshot/bubble-rise.mp3", 0.47, 0.58),
            part(DRIP, 0.0, 0.2),
        ]
    }

    /// Drops that fall after something wet has moved.
    pub(super) fn drip(&self, stem: &mut Stem, span: (f32, f32), density: impl Fn(f32) -> f32, level: impl Fn(f32) -> f32, wide: f32, rng: &mut Rng) {
        let drops = self.drops();
        scatter(rng, span, density, |rng, t| {
            let drop = drops[rng.below(drops.len())].clone().repitch(rng.log_range(0.55, 1.35)).filter(&[Biquad::highpass(300.0, 0.7)]);
            let far = rng.unit();
            let spot = at(t).db(level(t) - 11.0 * far).pan(wide * (2.0 * rng.unit() - 1.0)).plain(-4.0 + 6.0 * far);
            stem.put(&drop, spot);
        });
    }
}

/// The cursor warms up, lets go and falls: electricity, a rush of wind, then from far away
/// one falling star.
pub fn fall(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(20);
    let mut stem = Stem::between(4.8, 11.5);
    // The hum climbs until the light can not stay in its cell.
    let hum = bed(&lib.get("asset-library/Soundscape/Details/Detail-Neon-Hum.ogg"), 2.0, 3.0).mid();
    let warm = FALL - REQUEST_ENTER - 0.05;
    let hum = bend(&hum, |t| 0.9 + 1.5 * (t / warm).powi(3));
    let hum: Vec<f32> = hum.iter().take(crate::dsp::samples(warm + 0.03)).copied().collect();
    let mut hum = highpassed(hum, 110.0);
    let shiver = |t: f32| 1.0 - 0.5 * smooth(0.1, 0.5, t) * (0.5 + 0.5 * (TAU * 31.0 * t).sin());
    for (i, v) in hum.iter_mut().enumerate() {
        let t = i as f32 / crate::dsp::SR;
        *v *= db(curve(&[(0.0, -56.0), (0.3, -40.0), (warm, -25.0)], t)) * shiver(t);
    }
    crate::dsp::fade(&mut hum, 0.02, 0.025);
    stem.put_mono(&hum, at(REQUEST_ENTER + 0.05).room(-14.0));
    let zaps = crumbs(&lib.hit("asset-library/Effects/Interior/Spark-Zap-Short.ogg").mid(), 14, (0.006, 0.03), &mut rng);
    scatter(&mut rng, (REQUEST_ENTER + 0.12, FALL), |t| 5.0 + 70.0 * smooth(REQUEST_ENTER + 0.1, FALL, t).powi(2), |rng, t| {
        let level = mix(-36.0, -21.0, smooth(REQUEST_ENTER, FALL, t)) + wobble(rng, 3.0);
        let zap = repitch(&zaps[rng.below(zaps.len())], rng.range(0.9, 1.5));
        stem.put_mono(&zap, at(t).db(level).pan(wobble(rng, 0.18)).room(-10.0));
    });
    // It tears itself off the line.
    let rip = piece(lib, "earshot/tape-peel.mp3", 1.5, 0.12).filter(&[Biquad::highpass(500.0, 0.7)]).fade(0.001, 0.05);
    stem.put(&rip, at(FALL - 0.03).db(-20.0).room(-10.0));
    let pop = piece(lib, "earshot/cork-pop.mp3", 1.25, 0.16);
    stem.put(&pop, at(FALL).db(-13.0).room(-8.0));
    let snap = piece(lib, "asset-library/Effects/Interior/Spark-Zap-Short.ogg", 0.9, 0.3);
    stem.put(&snap, at(FALL).db(-19.0).room(-8.0));

    // The wind of the fall: thin, then loud, then dull inside of the cloud, then gone.
    let level = [(5.7, -70.0), (6.0, -42.0), (6.5, -27.0), (6.95, -20.5), (7.2, -19.0), (7.42, -18.0), (7.5, -21.0), (7.56, -44.0), (7.9, -60.0)];
    let colour = [(5.7, 420.0), (6.2, 700.0), (6.6, 1000.0), (6.9, 520.0), (7.25, 430.0), (7.45, 1500.0), (7.6, 1800.0)];
    let gale = f.wind("earshot/wind-gale.mp3", (5.7, 7.95), 0.6, &level, &colour, 0.75);
    stem.put(&gale, at(5.7).width(1.2).sky(-12.0));
    let open = f.wind("earshot/wind-open.mp3", (5.9, 7.9), 0.3, &[(5.9, -60.0), (6.9, -30.0), (7.3, -24.0), (7.48, -22.0), (7.56, -46.0), (7.9, -70.0)], &[(5.9, 1500.0), (7.4, 3200.0)], 0.9);
    stem.put(&open, at(5.9).width(1.4).sky(-10.0));
    // The body of the cloud rolls past.
    let cloud = bed(&lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"), 1.7, 4.0)
        .filter(&[Biquad::lowpass(190.0, 0.7)])
        .shape(|t| db(curve(&[(0.0, -60.0), (0.6, -28.0), (1.1, -21.0), (1.42, -24.0), (1.5, -50.0), (1.7, -80.0)], t)));
    stem.put(&cloud, at(6.05).sky(-14.0));

    // Out of the cloud: the plain is wide and quiet, and the light is far away.
    let star = |t: f32| {
        let k = ((t - (CLOUDS - 0.15)) / (SPLASH - CLOUDS + 0.15)).clamp(0.0, 1.0).powf(1.06);
        [mix(-13.0, -1.0, k), mix(62.0, 0.0, k), mix(30.0, 5.0, k)]
    };
    let rush = bed(&lib.get("earshot/wind-gale.mp3"), 2.45, 2.0)
        .shape(|t| db(curve(&[(0.0, -30.0), (0.4, -13.0), (1.8, -5.0), (2.28, 0.0), (2.4, -40.0)], t)))
        .each(|x| sweep(x, 1, 1.3, |t| curve(&[(0.0, 2100.0), (2.4, 900.0)], t)))
        .fade(0.1, 0.02);
    stem.fly(&rush.mid(), at(CLOUDS).db(1.0).plain(-10.0), star);
    // It sings while it falls: thin glass that sinks by less than a tone.
    for (midi, level) in [(98.0, -24.0), (93.0, -26.0), (86.0, -27.0), (102.0, -33.0)] {
        let tone = glass(lib, midi, 2.6, 0.5, 0.05);
        let tone = bend(&tone, |t| semitones(0.9 - 1.4 * (t / 2.4)));
        let n = crate::dsp::samples(2.4).min(tone.len());
        let mut tone = tone[..n].to_vec();
        crate::dsp::fade(&mut tone, 0.4, 0.06);
        let phase = rng.unit() * TAU;
        for (i, v) in tone.iter_mut().enumerate() {
            let t = i as f32 / crate::dsp::SR;
            *v *= db(curve(&[(0.0, -14.0), (1.6, -5.0), (2.3, 0.0)], t)) * (0.75 + 0.25 * (TAU * 7.3 * t + phase).sin());
        }
        stem.fly(&tone, at(CLOUDS + 0.02).db(level + 24.0).plain(-8.0), star);
    }
    // Embers stay behind it.
    let mut chips: Vec<Vec<f32>> = Vec::new();
    for i in 0..5 {
        chips.push(f.lib.hit(&format!("game-sounds/impact-sounds/impactGlass_light_00{i}.mp3")).mid());
    }
    chips.push(lib.hit("earshot/tick-glass.mp3").mid());
    scatter(&mut rng, (FALL + 0.1, SPLASH - 0.12), |t| if t < CLOUDS { 16.0 } else { 26.0 - 6.0 * (t - CLOUDS) }, |rng, t| {
        let mut chip = repitch(&chips[rng.below(chips.len())], rng.log_range(1.7, 3.6));
        chip.truncate(crate::dsp::samples(0.22));
        crate::dsp::fade(&mut chip, 0.0, 0.16);
        let chip = highpassed(chip, 1500.0);
        let [x, y, z] = star(t);
        if t < CLOUDS {
            stem.put_mono(&chip, at(t).db(-37.0 + wobble(rng, 4.0)).pan(wobble(rng, 0.45)).sky(-6.0));
        } else {
            let side = x / (x * x + y * y * 0.2 + z * z).sqrt();
            stem.put_mono(&chip, at(t).db(-41.0 + wobble(rng, 4.0)).pan(side + wobble(rng, 0.2)).plain(0.0));
        }
    });
    stem
}

/// One drop. The water answers with a low bloom, a ring of glass runs outwards, and the
/// stones of the plain say it again.
pub fn splash(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(21);
    let mut stem = Stem::between(9.5, 18.0);
    // The drop itself: two recordings, tuned to D and to A.
    let near = piece(lib, DRIP, hertz(86.0) / 1098.6, 0.38);
    stem.put(&near, at(SPLASH).db(-10.0).plain(-7.0).sky(-17.0));
    let round = piece(lib, DROP, hertz(74.0) / 876.0, 1.1).filter(&[Biquad::highpass(330.0, 0.7), Biquad::peak(hertz(74.0), 5.0, 5.0)]);
    stem.put(&round.peak_at(0.0), at(SPLASH).db(-9.0).plain(-6.0));
    let plonk = lib.get(PLONK).cut(0.085, 0.2).trimmed().peak_at(0.0).repitch(hertz(62.0) / 850.0).fade(0.0, 0.1);
    stem.put(&plonk, at(SPLASH + 0.028).db(-10.0).plain(-12.0));
    let body = piece(lib, "earshot/splash-small.mp3", 0.8, 0.7);
    stem.put(&body, at(SPLASH + 0.004).db(-24.0).plain(-10.0));
    // The bloom under it, on the G of the harmony.
    stem.put_mono(&sub(hertz(31.0), 0.35, 0.035, 0.85), at(SPLASH + 0.01).db(-11.0).plain(-14.0));
    stem.put_mono(&sub(hertz(43.0), 0.2, 0.03, 0.5), at(SPLASH + 0.01).db(-18.0).plain(-14.0));
    // The ring of light: the higher the tone, the farther out and the later it is.
    let ring = [(74.0, 0.0), (81.0, 0.05), (86.0, 0.10), (88.0, 0.16), (93.0, 0.23), (90.0, 0.31), (98.0, 0.40), (100.0, 0.52)];
    for (i, (midi, late)) in ring.into_iter().enumerate() {
        for side in [-1.0_f32, 1.0] {
            let length = 3.4 - 0.2 * i as f32;
            let mut tone = glass(lib, midi + side * 0.04, length, 0.09, 0.4);
            for (k, v) in tone.iter_mut().enumerate() {
                let t = k as f32 / crate::dsp::SR;
                *v *= (-t / (0.95 - 0.07 * i as f32)).exp();
            }
            let sound = panned(&tone, |t| side * (0.12 + 1.15 * (t + late * 0.8)).min(1.0));
            stem.put(&sound, at(SPLASH + 0.012 + late + 0.012 * side).db(-25.0 - 1.5 * i as f32).plain(-5.0).sky(-12.0));
        }
    }
    // The wave that carries the light: water that fans out and is gone.
    let fan = bed(&lib.get("earshot/waves-sand.mp3"), 1.9, 1.0)
        .each(|x| sweep(x, 2, 0.7, |t| curve(&[(0.0, 700.0), (0.5, 1800.0), (1.9, 6500.0)], t)))
        .shape(|t| db(curve(&[(0.0, -50.0), (0.07, -31.0), (0.5, -36.0), (1.9, -64.0)], t)))
        .fade(0.02, 0.3);
    stem.put(&fan, at(SPLASH + 0.02).width(1.6).plain(-8.0));
    // The crown falls back.
    let fallen = |t: f32| t - SPLASH;
    f.drip(
        &mut stem,
        (SPLASH + 0.16, SPLASH + 1.7),
        |t| curve(&[(0.15, 14.0), (0.5, 24.0), (0.9, 13.0), (1.3, 5.0), (1.7, 1.0)], fallen(t)),
        |t| curve(&[(0.15, -22.0), (0.5, -23.0), (1.7, -36.0)], fallen(t)),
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
    let mut feathers: Vec<Vec<f32>> = Vec::new();
    for (name, count) in [
        ("game-sounds/opengameart/page_turn-1.mp3", 7),
        ("game-sounds/opengameart/page_turn-3.mp3", 7),
        ("game-sounds/opengameart/page_turn-4.mp3", 6),
        ("game-sounds/rpg-audio/bookFlip2.mp3", 6),
        ("game-sounds/rpg-audio/cloth1.mp3", 8),
        ("game-sounds/rpg-audio/cloth4.mp3", 8),
        ("earshot/swipe-cloth.mp3", 6),
        ("earshot/flick-paper.mp3", 6),
        ("game-sounds/opengameart/leaves-1.mp3", 8),
    ] {
        feathers.extend(crumbs(&lib.hit(name).mid(), count, (0.035, 0.12), &mut rng));
    }
    let spread = |t: f32| mix(0.12, 0.5, smooth(UNFOLD, 13.6, t));
    scatter(&mut rng, (UNFOLD, 14.2), |t| curve(&[(11.25, 9.0), (12.0, 26.0), (12.5, 40.0), (13.2, 85.0), (13.8, 120.0), (14.1, 40.0), (14.2, 5.0)], t), |rng, t| {
        let mut feather = repitch(&feathers[rng.below(feathers.len())], rng.log_range(1.0, 2.3));
        crate::dsp::fade(&mut feather, rng.range(0.002, 0.008), 0.02);
        let feather = highpassed(feather, rng.log_range(500.0, 1700.0));
        let level = curve(&[(11.25, -31.0), (13.6, -32.0), (14.2, -36.0)], t) + wobble(rng, 3.0);
        stem.put_mono(&feather, at(t).db(level).pan(rng.gauss() * spread(t)).plain(-15.0));
    });
    // Now and then a whole row of them opens.
    let rows = [
        ("earshot/swipe-cloth.mp3", 11.3, 1.1, -0.1),
        ("game-sounds/rpg-audio/cloth2.mp3", 11.95, 1.2, 0.2),
        ("earshot/whoosh-cloth.mp3", 12.5, 1.3, -0.35),
        ("game-sounds/opengameart/page_turn-5.mp3", 12.95, 1.0, 0.3),
        ("earshot/curtain-draw.mp3", 13.3, 1.5, 0.1),
        ("earshot/whoosh-cloth.mp3", 13.62, 1.0, 0.4),
    ];
    for (name, time, speed, pan) in rows {
        let row = piece(lib, name, speed, 0.55).filter(&[Biquad::highpass(420.0, 0.7), Biquad::high_shelf(6000.0, -4.0)]).fade(0.03, 0.25);
        stem.put(&row, at(time).db(-27.0).pan(pan).plain(-12.0));
    }
    // It stands up, and there are feet in the water.
    for (time, pan) in [(13.66, -0.08), (13.93, 0.1)] {
        let step = piece(lib, "earshot/step-puddle.mp3", 1.7, 0.2).filter(&[Biquad::highpass(500.0, 0.7)]);
        stem.put(&step, at(time).db(-29.0).pan(pan).plain(-9.0));
    }
    f.drip(&mut stem, (12.0, 14.0), |_| 1.3, |_| -34.0, 0.3, &mut rng);

    // The shake.
    let force = |t: f32| curve(&[(14.36, 0.3), (14.42, 0.85), (14.72, 0.95), (14.9, 0.5), (15.0, 0.0)], t);
    f.wings.fly(&mut stem, Flyer { size: 0.6, rate: 17.0, db: -9.0, feathers: FIRST }, (SHAKE - 0.01, 15.0), |_| 1.0, force, |t| [0.35 * (t * 107.0).sin(), 0.0, 1.0], at(0.0).plain(-12.0), &mut rng);
    let fluff = texture(&lib.hit("game-sounds/rpg-audio/cloth1.mp3").mid(), 0.75, 0.03, &mut rng);
    let mut fluff = highpassed(fluff, 700.0);
    for (i, v) in fluff.iter_mut().enumerate() {
        let t = i as f32 / crate::dsp::SR;
        let beat = 0.5 + 0.5 * (TAU * 17.0 * t).sin();
        *v *= beat * db(curve(&[(0.0, -40.0), (0.08, -27.0), (0.4, -26.0), (0.75, -46.0)], t));
    }
    crate::dsp::fade(&mut fluff, 0.01, 0.1);
    stem.put_mono(&fluff, at(SHAKE).plain(-10.0));
    // Water flies off and lands around it.
    f.drip(&mut stem, (SHAKE + 0.06, SHAKE + 1.0), |t| curve(&[(14.4, 34.0), (14.8, 30.0), (15.3, 4.0)], t), |t| curve(&[(14.4, -27.0), (15.3, -37.0)], t), 0.85, &mut rng);
    let last = piece(lib, "earshot/swipe-cloth.mp3", 1.6, 0.3).filter(&[Biquad::highpass(700.0, 0.7)]).fade(0.04, 0.15);
    stem.put(&last, at(15.08).db(-32.0).plain(-10.0));

    // `?`
    let mut voice = Rng::new(23);
    let ask = f.birds.songs[3].sing(1.1, 0.6, &mut voice, |hz, place| hz * 0.85 * semitones(5.0 * smooth(0.4, 1.0, place)));
    stem.put_mono(&ask, at(CHIRP).db(-17.0).pan(-0.05).plain(-6.0).sky(-20.0));
    stem
}

/// The broken moon: wind, far thunder, and stones so high that they creak.
pub fn reveal(f: &Foley) -> Stem {
    let lib = f.lib;
    let mut rng = Rng::new(24);
    let mut stem = Stem::between(17.0, 35.5);
    let level = [(17.0, -90.0), (17.42, -80.0), (17.6, -36.0), (18.6, -31.0), (20.0, -35.0), (21.2, -31.0), (22.6, -37.0), (24.0, -45.0), (27.5, -46.0), (29.5, -40.0), (32.3, -36.0), (32.5, -90.0)];
    let colour = [(17.5, 260.0), (18.6, 420.0), (20.0, 300.0), (21.2, 480.0), (24.0, 330.0), (32.0, 420.0)];
    stem.put(&f.wind("asset-library/Effects/Weather/Wind-Gust-Corridor.ogg", (17.0, 32.6), 2.5, &level, &colour, 0.5), at(17.0).width(1.4).plain(-14.0));
    let thin = [(17.4, -90.0), (17.6, -50.0), (19.0, -43.0), (20.2, -50.0), (21.4, -44.0), (23.0, -56.0), (32.5, -90.0)];
    stem.put(&f.wind("earshot/wind-open.mp3", (17.4, 32.6), 1.0, &thin, &[(17.4, 1300.0), (19.0, 1900.0), (20.2, 1400.0), (21.4, 2100.0), (24.0, 1500.0)], 2.2), at(17.4).width(1.5).plain(-10.0));
    // Far away the sky is still falling.
    let thunder = lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg").filter(&[Biquad::lowpass(420.0, 0.6)]);
    let first = thunder.cut(1.0, 6.5).peak_at(0.0).fade(0.4, 2.5);
    stem.put(&first, at(17.55).db(-19.0).plain(-12.0).width(1.3));
    let second = thunder.cut(8.0, 13.0).peak_at(0.0).fade(0.8, 2.5).repitch(0.85);
    stem.put(&second, at(20.4).db(-23.0).pan(0.4).plain(-10.0));
    let boom = piece(lib, "asset-library/Effects/Moments/Boom-Low-Distant.ogg", 0.75, 3.0).filter(&[Biquad::lowpass(300.0, 0.6)]).peak_at(0.0);
    stem.put(&boom, at(REVEAL).db(-14.0).plain(-10.0));
    // Weight that has not come to rest.
    for (name, time, speed, level, pan) in [
        ("earshot/door-creak.mp3", 18.9, 0.24, -35.0, -0.6),
        ("earshot/floor-creak.mp3", 21.1, 0.28, -37.0, 0.55),
        ("asset-library/Effects/Doors/Door-Creak-Short.ogg", 22.0, 0.22, -37.0, -0.25),
    ] {
        let creak = piece(lib, name, speed, 2.6).filter(&[Biquad::lowpass(900.0, 0.6), Biquad::highpass(60.0, 0.7)]).fade(0.1, 1.2).peak_at(0.0);
        stem.put(&creak, at(time).db(level).pan(pan).dry(-6.0).plain(4.0));
    }
    // Single drops from the edges of the stones, with all that room around them.
    f.drip(&mut stem, (18.2, 27.0), |t| if t < 22.0 { 1.1 } else { 0.5 }, |_| -33.0, 0.95, &mut rng);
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
    let force = |t: f32| {
        curve(
            &[
                (22.45, 0.9), (22.6, 1.0), (23.2, 0.86), (23.55, 0.68), (23.62, 0.0), (24.5, 0.0), (24.52, 0.6), (24.9, 0.64), (24.94, 0.0),
                (25.75, 0.0), (25.77, 0.62), (26.1, 0.62), (26.12, 0.0), (26.66, 0.0), (26.68, 0.7), (27.4, 0.8), (28.1, 0.62), (28.75, 0.62),
            ],
            t,
        )
    };
    let rate = |t: f32| curve(&[(22.5, 1.25), (23.4, 0.95), (26.6, 0.95), (27.4, 1.2), (28.7, 1.05)], t);
    let path = |t: f32| [0.5 * ((t - 22.5) * 1.1).sin(), 0.1, 1.15 + 0.3 * ((t - 22.5) * 0.7).sin()];
    f.wings.fly(&mut stem, Flyer { size: 0.9, rate: 7.2, db: -10.0, feathers: FIRST }, (TAKEOFF, PULL), rate, force, path, at(0.0).plain(-17.0), &mut rng);
    // Off the water.
    let push = piece(lib, "earshot/step-puddle.mp3", 1.3, 0.4).filter(&[Biquad::highpass(350.0, 0.7)]);
    stem.put(&push, at(TAKEOFF).db(-23.0).plain(-8.0));
    f.drip(&mut stem, (TAKEOFF + 0.1, TAKEOFF + 0.9), |_| 9.0, |t| -29.0 - 8.0 * (t - TAKEOFF), 0.4, &mut rng);
    // The air of the glide, close to the ear.
    let level = [(22.5, -60.0), (23.4, -39.0), (24.4, -35.0), (25.2, -37.0), (26.4, -35.0), (27.2, -48.0), (27.6, -70.0)];
    let colour = [(22.5, 500.0), (24.0, 900.0), (25.0, 1200.0), (26.0, 950.0), (26.5, 1300.0), (27.5, 500.0)];
    stem.put(&f.wind("earshot/wind-open.mp3", (22.5, 27.6), 0.0, &level, &colour, 0.7), at(22.5).width(1.3).plain(-16.0));
    // A wing tip cuts the water: a short zip, a tuned drop, and what falls from the feathers.
    let drops = f.drops();
    let slice = lib.get("game-sounds/opengameart/swim-1.mp3").cut(0.5, 0.95).trimmed().peak_at(0.0);
    for (i, &time) in TOUCHES.iter().enumerate() {
        let side = if i % 2 == 0 { -0.42 } else { 0.42 };
        let note = [76.0, 81.0, 85.0, 88.0, 90.0, 93.0][i];
        let zip = slice.clone().repitch(rng.range(1.0, 1.35)).filter(&[Biquad::highpass(1100.0, 0.6)]).peak_at(0.0).fade(0.004, 0.2);
        stem.put(&zip, at(time).db(-24.0).pan(side).plain(-7.0));
        let drop = piece(lib, DROP, hertz(note) / 876.0, 0.45).filter(&[Biquad::highpass(500.0, 0.7)]).peak_at(0.0);
        stem.put(&drop, at(time).db(-23.0).pan(side).plain(-3.0));
        for _ in 0..3 {
            let bit = drops[rng.below(drops.len())].clone().repitch(rng.range(1.0, 1.7));
            stem.put(&bit, at(time + rng.range(0.07, 0.4)).db(rng.range(-38.0, -30.0)).pan(side + wobble(&mut rng, 0.25)).plain(-3.0));
        }
    }
    // A thread of light, tied to the stone: silk, then a tone that stays.
    let silk = piece(lib, "earshot/swipe-velvet.mp3", 1.4, 0.5).filter(&[Biquad::highpass(900.0, 0.7)]).fade(0.02, 0.2);
    stem.put(&silk, at(TIE + 0.05).db(-24.0).pan(0.1).plain(-9.0));
    for (time, speed) in [(27.72, 1.5), (27.98, 1.7), (28.2, 1.35)] {
        // The knot: over, under, tight.
        let knot = piece(lib, "game-sounds/rpg-audio/handleSmallLeather2.mp3", speed, 0.16).filter(&[Biquad::highpass(600.0, 0.7)]);
        stem.put(&knot, at(time).db(-28.0).pan(0.25).plain(-9.0));
        stem.put(&piece(lib, "earshot/tick-glass.mp3", speed * 1.19, 0.4), at(time + 0.02).db(-37.0).pan(0.25).plain(-3.0));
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
    for (midi, level, detune) in [(66.0, 0.0, 0.0), (73.0, -7.0, 0.06), (78.0, -9.0, -0.05), (66.0, -4.0, 0.14)] {
        let length = SNAP - TIE - 0.6;
        let tone = glass(lib, midi + detune, length * 1.8, 0.4, 0.05);
        let bent = bend(&tone, |t| {
            let k = strain(TIE + 0.6 + t);
            semitones(8.0 * k.powf(1.7) + 0.35 * k * (TAU * (5.0 + 6.0 * k) * t).sin())
        });
        let mut bent = bent[..crate::dsp::samples(length).min(bent.len())].to_vec();
        for (i, v) in bent.iter_mut().enumerate() {
            let t = TIE + 0.6 + i as f32 / crate::dsp::SR;
            *v *= db(level + curve(&[(28.1, -44.0), (28.75, -38.0), (30.0, -31.0), (31.4, -24.0), (32.5, -17.5)], t));
        }
        crate::dsp::fade(&mut bent, 0.3, 0.003);
        stem.put_mono(&bent, at(TIE + 0.6).pan(0.12 + detune).plain(-10.0));
    }
    // Fibres that give way inside of it.
    let fibres = crumbs(&lib.hit("asset-library/Effects/Doors/Door-Creak-Short.ogg").mid(), 16, (0.012, 0.05), &mut rng);
    scatter(&mut rng, (PULL, SNAP - 0.03), |t| 3.0 + 60.0 * strain(t).powi(2), |rng, t| {
        let bit = highpassed(repitch(&fibres[rng.below(fibres.len())], rng.range(1.2, 2.2)), 900.0);
        stem.put_mono(&bit, at(t).db(mix(-38.0, -23.0, strain(t)) + wobble(rng, 3.0)).pan(0.15 + wobble(rng, 0.2)).plain(-9.0));
    });
    // The stone. Creaking wood, eight times slower, rings like something enormous.
    for (name, time, speed, level, pan) in [
        ("earshot/door-creak.mp3", 28.8, 0.2, -21.0, 0.35),
        ("earshot/bed-creak.mp3", 29.9, 0.17, -20.0, 0.5),
        ("earshot/swing-creak.mp3", 30.7, 0.2, -17.5, 0.3),
        ("earshot/door-creak.mp3", 31.35, 0.27, -14.5, 0.45),
    ] {
        let slow = piece(lib, name, speed, SNAP - time + 0.3).mid();
        let groan = resonate(&slow, &[(61.7, 0.7, 0.0), (92.5, 0.6, -2.0), (146.8, 0.4, -5.0), (233.0, 0.25, -8.0)], 0.1);
        let mut both: Vec<f32> = groan.iter().zip(slow.iter().chain(std::iter::repeat(&0.0))).map(|(g, s)| g + 0.4 * s).collect();
        filter(&mut both, &[Biquad::lowpass(1100.0, 0.6), Biquad::highpass(38.0, 0.7)]);
        let gain = 1.0 / peak(&both).max(1e-6);
        scale(&mut both, gain);
        both.truncate(crate::dsp::samples(SNAP - time));
        crate::dsp::fade(&mut both, 0.15, 0.004);
        stem.put_mono(&both, at(time).db(level).pan(pan).plain(-9.0));
    }
    // Ground that trembles, grit that trickles down and falls into the water.
    let shake = bed(&lib.get("asset-library/Effects/Weather/Thunder-Distant-Rumble.ogg"), SNAP - PULL, 9.0)
        .filter(&[Biquad::lowpass(120.0, 0.7)])
        .shape(|t| db(mix(-44.0, -21.0, smooth(0.0, SNAP - PULL, t))))
        .fade(0.3, 0.004);
    stem.put(&shake, at(PULL));
    let grit = crumbs(&lib.hit("earshot/step-gravel.mp3").mid(), 14, (0.02, 0.07), &mut rng);
    scatter(&mut rng, (30.2, SNAP - 0.05), |t| 4.0 + 22.0 * strain(t), |rng, t| {
        let bit = repitch(&grit[rng.below(grit.len())], rng.range(0.7, 1.4));
        stem.put_mono(&bit, at(t).db(-32.0 + wobble(rng, 3.0)).pan(0.4 + wobble(rng, 0.2)).plain(-8.0));
    });
    f.drip(&mut stem, (30.4, SNAP - 0.1), |t| 1.0 + 6.0 * strain(t), |_| -29.0, 0.6, &mut rng);
    // The bird gives everything it has.
    let force = |t: f32| curve(&[(28.75, 0.72), (30.0, 0.8), (31.2, 0.92), (32.4, 1.06), (32.5, 1.1)], t);
    let rate = |t: f32| curve(&[(28.75, 1.05), (30.5, 1.25), (32.45, 1.65)], t);
    f.wings.fly(&mut stem, Flyer { size: 0.9, rate: 7.2, db: -9.0, feathers: FIRST }, (PULL, SNAP - 0.03), rate, force, |t| [-0.35 + 0.05 * (t * 9.0).sin(), 0.1, 1.0], at(0.0).plain(-15.0), &mut rng);
    // The heart: closer and faster.
    let beat = lib.get("earshot/heart-beat.mp3").cut(0.93, 1.42).trimmed().peak_at(0.0).filter(&[Biquad::lowpass(320.0, 0.6)]).fade(0.0, 0.1);
    let mut t = 29.0;
    while t < SNAP - 0.2 {
        let k = strain(t);
        stem.put(&beat.clone().repitch(1.0 + 0.12 * k), at(t).db(mix(-22.0, -11.0, k)));
        t += mix(0.86, 0.42, smooth(29.0, 32.3, t));
    }
    // Small sounds of effort.
    for (time, i, note, level) in [(29.55, 5, 93.0, -29.0), (30.75, 1, 95.0, -27.0), (31.65, 4, 97.0, -25.0), (32.12, 6, 99.0, -23.0)] {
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
    let layer = |name: &str, from: f32, to: f32, speed: f32| lib.get(name).cut(from, to).trimmed().peak_at(0.0).repitch(speed).fade(0.0, 0.05);
    let crack = layer("asset-library/Effects/Impacts/Wood-Crack.ogg", 0.09, 0.3, 1.25);
    stem.put(&crack, at(SNAP).db(-3.0).plain(-9.0));
    let whip = layer("earshot/whip-crack.mp3", 0.19, 0.6, 1.1);
    stem.put(&whip, at(SNAP).db(-5.0).plain(-8.0).width(1.3));
    let ice = layer("game-sounds/opengameart/ice-2.mp3", 0.4, 0.7, 1.35).filter(&[Biquad::highpass(500.0, 0.7)]);
    stem.put(&ice, at(SNAP + 0.004).db(-11.0).plain(-12.0));
    let twig = layer("earshot/twigs-snap.mp3", 0.0, 0.1, 0.9);
    stem.put(&twig, at(SNAP).db(-6.0));
    stem.put_mono(&sub(58.0, 0.9, 0.003, 0.07), at(SNAP).db(-7.0));
    // The two ends whip away from each other, and the tone goes out of them.
    for (side, midi) in [(-1.0_f32, 90.0), (1.0, 86.0)] {
        let tone = glass(lib, midi, 1.4, 0.002, 0.1);
        let tone = bend(&tone, |t| semitones(-22.0 * (1.0 - (-t * 9.0).exp())));
        let tone: Vec<f32> = tone.iter().enumerate().map(|(i, v)| v * (-(i as f32) / crate::dsp::SR / 0.075).exp()).collect();
        stem.put(&panned(&tone, |t| side * (0.1 + 3.0 * t).min(0.95)), at(SNAP + 0.006).db(-17.0).plain(-8.0));
    }
    // It tumbles: once, again, and lies still.
    let tumble = SNAP + 0.62;
    for (late, speed, level, pan) in [(0.0, 1.05, -15.0, -0.18), (0.17, 1.3, -21.0, -0.05), (0.29, 1.6, -26.0, 0.05)] {
        let hit = piece(lib, "earshot/splash-small.mp3", speed, 0.6);
        stem.put(&hit, at(tumble + late).db(level).pan(pan).plain(-6.0));
        let soft = piece(lib, "earshot/thump-soft.mp3", speed * 1.4, 0.2);
        stem.put(&soft.each(|x| *x = lowpassed(std::mem::take(x), 500.0)), at(tumble + late).db(level - 3.0).pan(pan));
    }
    let flutter = |t: f32| curve(&[(tumble - 0.2, 0.55), (tumble + 0.25, 0.5), (tumble + 0.4, 0.0)], t);
    f.wings.fly(&mut stem, Flyer { size: 0.8, rate: 10.0, db: -12.0, feathers: FIRST }, (tumble - 0.16, tumble + 0.4), |_| 1.0, flutter, |_| [-0.1, 0.0, 1.0], at(0.0).plain(-12.0), &mut rng);
    f.drip(
        &mut stem,
        (tumble + 0.25, CALL - 0.35),
        |t| curve(&[(0.2, 13.0), (0.7, 6.0), (1.1, 2.2), (1.9, 1.2)], t - tumble),
        |t| curve(&[(0.2, -25.0), (1.0, -29.0), (1.9, -34.0)], t - tumble),
        0.5,
        &mut rng,
    );
    // One small sound, going down.
    let hurt = f.birds.songs[5].sing(1.2, 0.25, &mut rng, |hz, place| hz * 0.6 * semitones(-4.0 * place));
    stem.put_mono(&hurt, at(34.05).db(-27.0).pan(-0.05).plain(-2.0));
    debug_assert!(seconds(&hurt) < 1.0);
    stem
}
