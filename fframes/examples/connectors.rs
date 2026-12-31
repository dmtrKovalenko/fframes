//! Two transparent nodes trade places. The arrow disappears while their edges overlap.
//! `cargo run -p fframes --features cli --example connectors -- strip -n 12`

use std::f32::consts::TAU;

// Inside the fframes package, svgr! also resolves its helpers through the crate root.
use fframes::*;

struct Diagram;

impl Video for Diagram {
    const FPS: usize = 30;
    const WIDTH: usize = 960;
    const HEIGHT: usize = 540;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(4.)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let (sin, cos) = (TAU * frame.seconds() / 4.).sin_cos();
        let (dx, dy) = (290. * cos, 72. * sin * (1. + sin));
        let (width, height) = (172., 112.);
        let (rx, ry) = (64., 42.);
        let (x, y) = (480. - dx - width / 2., 270. - dy - height / 2.);
        let (cx, cy) = (480. + dx, 270. + dy);

        let arrow = Connector::between(
            ConnectorBounds::rect(x, y, width, height),
            ConnectorBounds::ellipse(cx, cy, rx, ry),
        )
        .gap(10.)
        .arrow(5., 24., 22.)
        .map(|d| svgr!(<path d={d} fill="#ffbf6a"/>));

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={Self::WIDTH} height={Self::HEIGHT}>
                <defs>
                    <pattern id="dots" width="24" height="24" patternUnits="userSpaceOnUse">
                        <circle cx="12" cy="12" r="1.5" fill="#364754"/>
                    </pattern>
                </defs>
                <rect width="960" height="540" fill="#101c29"/>
                <rect width="960" height="540" fill="url(#dots)"/>
                <g fill="none" stroke-width="4">
                    <rect x={x} y={y} width={width} height={height} stroke="#f1f6ed"/>
                    <ellipse cx={cx} cy={cy} rx={rx} ry={ry} stroke="#65e0ca"/>
                </g>
                {arrow}
            </svg>
        )
    }
}

fn main() -> std::process::ExitCode {
    cli::new(&Diagram, RenderOptions::default()).run()
}
