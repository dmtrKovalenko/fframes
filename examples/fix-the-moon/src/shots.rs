//! The direction: who does what at every second, and where the camera looks.

mod alone;
mod many;
mod prompt;
mod stubborn;
mod work;

use crate::stage::Moment;

/// The picture at one moment as opaque RGBA bytes.
pub fn picture(t: f32, frame: u32, size: [usize; 2]) -> Vec<u8> {
    let now = Moment { t, frame, size };
    use crate::clock::*;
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
        t if t < BURST => many::growing(now),
        t if t < work::VISION => work::burst(now),
        t if t < STREAM => work::vision(now),
        t if t < work::TOGETHER => work::stream(now),
        t if t < LIFT => work::together(now),
        t if t < work::AWAY => work::heave(now),
        t if t < ALL_RISE => work::aloft(now),
        _ => work::wide(now),
    }
}
