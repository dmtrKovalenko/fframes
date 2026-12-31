use usvgr::svgtree::svgrtypes::{PathParser, PathSegment};

use crate::{Connector, ConnectorBounds as Bounds};

fn vertices(path: Option<String>) -> Vec<(f64, f64)> {
    let d = path.expect("visible connector");
    assert!(d.ends_with('Z'));
    PathParser::from(d.as_str())
        .filter_map(|command| match command.unwrap() {
            PathSegment::MoveTo { x, y, abs: true } | PathSegment::LineTo { x, y, abs: true } => {
                Some((x, y))
            }
            PathSegment::ClosePath { .. } => None,
            other => panic!("unexpected segment {other:?}"),
        })
        .collect()
}

#[test]
fn horizontal_line_leaves_a_gap_at_both_ends() {
    let left = Bounds::rect(-30., 0., 40., 20.);
    let right = Bounds::ellipse(80., 10., 20., 15.);
    let line = Connector::between(left, right).gap(3.).line(4.);
    assert_eq!(
        vertices(line),
        [(13., 8.), (57., 8.), (57., 12.), (13., 12.)]
    );
}

#[test]
fn vertical_arrow_points_up_and_the_shaft_stops_at_the_base() {
    let bottom = Bounds::ellipse(20., 90., 5., 20.);
    let top = Bounds::rect(10., 10., 20., 20.);
    let arrow = Connector::between(bottom, top).gap(4.).arrow(4., 12., 16.);
    assert_eq!(
        vertices(arrow),
        [
            (18., 66.),
            (18., 46.),
            (12., 46.),
            (20., 34.),
            (28., 46.),
            (22., 46.),
            (22., 66.),
        ]
    );
}

#[test]
fn short_arrow_shrinks_without_reversing_or_crossing_the_gap() {
    let source = Bounds::rect(0., 0., 10., 10.);
    let target = Bounds::rect(17., 0., 10., 10.);
    let arrow = Connector::between(source, target)
        .gap(2.)
        .arrow(4., 12., 8.);
    let points = vertices(arrow);
    assert_eq!(&points[2..=4], &[(12., 4.), (15., 5.), (12., 6.)]);
    assert!(points.iter().all(|&(x, _)| (12.0..=15.0).contains(&x)));
}

#[test]
fn a_short_diagonal_arrow_fits_by_shrinking_its_wings() {
    let source = Bounds::rect(-10., -100., 20., 200.);
    let target = Bounds::ellipse(18., 24., 5., 5.);
    let arrow = vertices(Connector::between(source, target).arrow(2., 12., 16.));
    // The left wing of a full-size head would cross the source's right edge.
    assert_eq!(arrow[3], (15., 20.));
    assert_eq!(arrow[4].0, 10.);
    assert!(arrow.iter().all(|&(x, _)| x >= 10.));
}

#[test]
fn no_path_when_the_nodes_or_their_gaps_consume_the_segment() {
    let source = Bounds::rect(0., 0., 20., 20.);
    for (x, gap) in [(10., 0.), (25., 0.), (30., 0.), (38., 4.)] {
        let edge = Connector::between(source, Bounds::ellipse(x, 10., 10., 5.)).gap(gap);
        assert!(edge.line(2.).is_none());
        assert!(edge.arrow(2., 10., 8.).is_none());
    }
    // A 6-8-10 triangle. Roundoff in the normalized direction must not
    // turn the single point shared by these circles into a visible path.
    let tangent = Connector::between(
        Bounds::ellipse(0., 0., 3., 3.),
        Bounds::ellipse(8., 6., 7., 7.),
    );
    assert!(tangent.line(2.).is_none());
    assert!(tangent.arrow(2., 12., 8.).is_none());
}

#[test]
fn invalid_inputs_do_not_produce_svg() {
    let source = Bounds::ellipse(0., 0., 5., 5.);
    let target = Bounds::rect(100., -5., 10., 10.);
    let edge = Connector::between(source, target);
    for bad in [-1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(edge.gap(bad).line(2.).is_none());
    }
    for bad in [0., -1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            Connector::between(Bounds::ellipse(0., 0., bad, 5.), target)
                .line(2.)
                .is_none()
        );
        assert!(
            Connector::between(source, Bounds::rect(100., 0., 5., bad))
                .line(2.)
                .is_none()
        );
        assert!(edge.line(bad).is_none());
        assert!(edge.arrow(2., bad, 10.).is_none());
        assert!(edge.arrow(2., 8., bad).is_none());
    }
    assert!(
        Connector::between(Bounds::ellipse(f32::NAN, 0., 5., 5.), target)
            .line(1.)
            .is_none()
    );
    assert!(edge.arrow(4., 8., 2.).is_none());
    // Finite inputs can still put a corner beyond the renderer's f32 range.
    let high = Bounds::ellipse(0., f32::MAX, 5., 5.);
    let higher = Bounds::ellipse(100., f32::MAX, 5., 5.);
    assert!(Connector::between(high, higher).line(f32::MAX).is_none());
}

#[cfg(all(feature = "cpu_renderer", not(target_arch = "wasm32")))]
#[test]
fn moving_arrow_keeps_the_shaft_and_wings_outside_transparent_nodes() {
    use crate::{
        AudioMap, CpuFrameRenderer, Duration, FFramesContext, Frame, Previewer, RenderOptions,
        Svgr, Video, svgr,
    };

    struct Diagram;
    impl Video for Diagram {
        const WIDTH: usize = 340;
        const HEIGHT: usize = 160;
        const FPS: usize = 30;

        fn duration(&self) -> Duration<'_> {
            Duration::Frames(3)
        }

        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }

        fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
            let (x, y) = [(250., 120.), (250., 40.), (90., 40.)][frame.index];
            let arrow = Connector::between(
                Bounds::rect(10., 28., 160., 24.),
                Bounds::ellipse(x, y, 70., 10.),
            )
            .arrow(12., 12., 32.)
            .map(|d| svgr!(<path d={d} fill="white"/>));
            svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="340" height="160">{arrow}</svg>)
        }
    }

    let mut preview = Previewer::new(&Diagram, &RenderOptions::default()).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    let mut render = |index| preview.render(index, &mut renderer).unwrap().into_image();
    let diagonal = render(0);
    // Clipping just the center line paints over these two interior pixels.
    assert_eq!(diagonal.get_pixel(120, 50)[0], 0);
    assert_eq!(diagonal.get_pixel(216, 115)[0], 0);
    assert_eq!(diagonal.get_pixel(175, 82)[0], 255);
    assert_eq!(diagonal.get_pixel(201, 108)[0], 255);
    let horizontal = render(1);
    assert_eq!(horizontal.get_pixel(175, 40)[0], 255);
    assert_eq!(horizontal.get_pixel(175, 82)[0], 0);
    assert!(render(2).pixels().all(|pixel| pixel[0] == 0));
    assert_eq!(render(0), diagonal);
}
