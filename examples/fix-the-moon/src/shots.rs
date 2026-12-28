//! The direction: who does what at every second, and where the camera looks.

mod alone;
mod assembly;
mod healed;
mod home;
mod last;
mod many;
mod prompt;
pub mod rescue;
mod stubborn;
mod work;

use crate::stage::Moment;

/// The picture at one moment as opaque RGBA bytes.
pub fn picture(t: f32, frame: u32, size: [usize; 2]) -> Vec<u8> {
    use crate::clock::*;
    let now = Moment { t, frame, size };
    match t {
        t if t < CLOUDS => prompt::typed(now),
        t if t < alone::CLOSER => alone::falling_star(now),
        t if t < REVEAL => alone::unfolding(now),
        t if t < stubborn::LOW => alone::reveal(now),
        t if t < stubborn::ARRIVE => stubborn::skimming(now),
        t if t < stubborn::AWAY => stubborn::tie_and_pull(now),
        t if t < stubborn::STRAIN => stubborn::from_afar(now),
        t if t < stubborn::DAZED => stubborn::snapping(now),
        t if t < CALL => stubborn::dazed(now),
        t if t < many::RISE => many::calling(now),
        t if t < LEVELS[1] => many::growing(now),
        t if t < LEVELS[2] => many::inside(now),
        t if t < LEVELS[3] => many::growing(now),
        t if t < LEVELS[4] => many::above(now),
        t if t < BURST => many::growing(now),
        t if t < work::VISION => work::burst(now),
        t if t < STREAM => work::vision(now),
        t if t < work::TOGETHER => work::stream(now),
        t if t < LIFT => work::together(now),
        t if t < work::AWAY => work::heave(now),
        t if t < ALL_RISE => work::aloft(now),
        t if t < FALTER => work::wide(now),
        t if t < ASSEMBLY => rescue::caught(now),
        t if t < assembly::NEAR => assembly::under(now),
        t if t < assembly::GAP => assembly::slam(now),
        t if t < HUSH => assembly::gap(now),
        t if t < last::CLOSE => last::waiting(now),
        t if t < last::EDGE => last::carrying(now),
        t if t < IGNITION => last::click(now),
        t if t < healed::CLOSE => healed::ignition(now),
        t if t < healed::UPWARD => healed::before_it(now),
        t if t < healed::VAST => healed::upward(now),
        t if t < HOME => healed::vast(now),
        t if t < BLACK => home::written(now),
        _ => home::card(now),
    }
}
