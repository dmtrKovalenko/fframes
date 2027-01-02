use super::{HEIGHT, WIDTH};
use fframes::{Frame, Svgr, svgr};

/// Highlight a point in normalized canvas coordinates for one second.
pub fn ring(frame: &Frame, id: &'static str, center: (f32, f32), start: f32) -> Svgr<'static> {
    let t = frame.seconds() - start;
    if !(0.0..1.0).contains(&t) {
        return Svgr::empty();
    }
    let unit = WIDTH.min(HEIGHT) as f32;
    svgr!(
        <circle id={id} cx={center.0 * WIDTH as f32} cy={center.1 * HEIGHT as f32}
            r={unit * (0.015 + 0.045 * t)} stroke-width={unit * 0.005}
            stroke="#cf4317" fill="none" opacity={1.0 - t} />
    )
}
