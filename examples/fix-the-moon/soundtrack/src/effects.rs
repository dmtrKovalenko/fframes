//! The sound effects, scene by scene. Every moment comes from the clock of the film.

mod births;
mod light;
mod plain;
mod room;
mod stone;
mod swarm;

use rayon::prelude::*;

use crate::birds::{Birds, Syllable};
use crate::clock::SECONDS;
use crate::dsp::{Rng, curve, db, rms, scale, semitones};
use crate::foley::{bed, sweep};
use crate::mixer::Stem;
use crate::sample::{Library, Stereo};
use crate::wings::Wings;

/// Everything that the scenes share.
#[derive(Debug)]
pub struct Foley<'a> {
    lib: &'a Library,
    birds: Birds,
    wings: Wings,
}

type Scene = fn(&Foley) -> Stem;

const SCENES: [(&str, Scene); 25] = [
    ("prompt", room::prompt),
    ("fall", plain::fall),
    ("splash", plain::splash),
    ("unfold", plain::unfold),
    ("reveal", plain::reveal),
    ("flight", plain::flight),
    ("pull", plain::pull),
    ("snap", plain::snap),
    ("call", swarm::call),
    ("tree", swarm::tree),
    ("inhale", swarm::inhale),
    ("burst", swarm::burst),
    ("stream", swarm::stream),
    ("taut", swarm::taut),
    ("lift", stone::lift),
    ("falter", swarm::falter),
    ("assembly", stone::assembly),
    ("beam", stone::beam),
    ("hush", stone::hush),
    ("click", stone::click),
    ("gold", light::gold),
    ("ignition", light::ignition),
    ("stars", light::stars),
    ("home", room::home),
    ("answer", room::answer),
];

/// All effects, or only the scenes with these names.
pub fn play(lib: &Library, only: &[String]) -> Stem {
    let foley = Foley {
        lib,
        birds: Birds::load(lib),
        wings: Wings::load(lib),
    };
    let stems: Vec<Stem> = SCENES
        .par_iter()
        .filter(|(name, _)| only.is_empty() || only.iter().any(|o| o == name))
        .map(|(_, scene)| scene(&foley))
        .collect();
    let mut all = Stem::between(0.0, SECONDS);
    for stem in &stems {
        all.add(stem);
    }
    all
}

impl Foley<'_> {
    /// Air that moves: wind with its level (dB) and its colour (hertz) drawn over the time of
    /// the film. It comes in gusts: when it blows harder, it also sings higher.
    fn wind(
        &self,
        name: &str,
        (from, to): (f32, f32),
        offset: f32,
        level: &[(f32, f32)],
        colour: &[(f32, f32)],
        q: f32,
    ) -> Stereo {
        let mut rng = Rng::new(1 + (from * 100.0 + offset * 7.0) as u64);
        let gusts: Vec<f32> = (0..=((to - from) * 1.6) as usize + 2)
            .map(|_| rng.range(-0.5, 0.5))
            .collect();
        let gust = move |t: f32| {
            let at = t.max(0.0) * 1.6;
            let i = (at as usize).min(gusts.len() - 2);
            crate::dsp::mix(
                gusts[i],
                gusts[i + 1],
                crate::dsp::smooth(0.0, 1.0, at - i as f32),
            )
        };
        let air = bed(&self.lib.get(name), to - from, offset).each(|x| {
            sweep(x, 1, q, |t| {
                curve(colour, from + t) * semitones(9.0 * gust(t))
            });
            let gain = 0.35 / rms(x).max(1e-6);
            scale(x, gain);
        });
        air.shape(|t| db(curve(level, from + t) + 7.0 * gust(t)))
            .fade(0.02, 0.02)
    }

    /// A syllable from a list, never the same twice in a row.
    fn syllable<'s>(list: &'s [Syllable], last: &mut usize, rng: &mut Rng) -> &'s Syllable {
        let step = 1 + rng.below(list.len().saturating_sub(1).max(1));
        *last = (*last + step) % list.len();
        &list[*last]
    }
}
