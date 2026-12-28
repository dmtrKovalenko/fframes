//! The sound effects, scene by scene. Every moment comes from the clock of the film.

mod light;
mod plain;
mod room;
mod stone;
mod swarm;

use rayon::prelude::*;

use crate::birds::{Birds, Syllable};
use crate::clock::SECONDS;
use crate::dsp::{Rng, SR, curve, db};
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

const SCENES: [(&str, Scene); 24] = [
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
    let foley = Foley { lib, birds: Birds::load(lib), wings: Wings::load(lib) };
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
    /// Air that moves: wind with its level (dB) and its colour (hertz) drawn over the time
    /// of the film.
    fn wind(&self, name: &str, (from, to): (f32, f32), offset: f32, level: &[(f32, f32)], colour: &[(f32, f32)], q: f32) -> Stereo {
        bed(&self.lib.get(name), to - from, offset)
            .each(|x| sweep(x, 1, q, |t| curve(colour, from + t)))
            .shape(|t| db(curve(level, from + t)))
            .fade(0.02, 0.02)
    }

    /// A syllable from a list, never the same twice in a row.
    fn syllable<'s>(list: &'s [Syllable], last: &mut usize, rng: &mut Rng) -> &'s Syllable {
        let step = 1 + rng.below(list.len().saturating_sub(1).max(1));
        *last = (*last + step) % list.len();
        &list[*last]
    }
}

/// Seconds of a mono sound.
fn seconds(x: &[f32]) -> f32 {
    x.len() as f32 / SR
}
