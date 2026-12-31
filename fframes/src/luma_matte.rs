use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Svgr, svgr};

/// Use a grayscale drawing, still or video frame to reveal another layer.
///
/// For a gray value `L` and matte alpha `A` in 0..=1, light areas select
/// `A * L`. The inverted matte selects `A * (1 - L)`. Transparent pixels and
/// areas outside the drawing stay unselected in both cases. For a color
/// drawing, the renderer's SVG luminance mask computes luma from sRGB.
/// Rounding can differ by a couple of 8-bit levels between renderers.
///
/// To preview a grayscale image or export a coverage PNG, run
/// `cargo run -p fframes_skia_renderer --features cli --example luma_matte -- --help`.
///
/// ```rust,standalone_crate
/// # use fframes::{Svgr, lazy_static, usvgr};
/// # fn main() {
/// use fframes::{LumaMatte, svgr};
///
/// let pass = svgr!(
///     <rect width="300" height="100" fill="white"/>
///     <circle cx="150" cy="50" r="42" fill="black"/>
/// );
/// let matte = LumaMatte::new(pass);
/// let inside = matte.inverted().reveal(300, 100,
///     svgr!(<rect width="300" height="100" fill="tomato"/>));
/// let frame = svgr!(
///     <svg xmlns="http://www.w3.org/2000/svg" width="320" height="120">
///         <rect width="320" height="120" fill="navy"/>
///         <g transform="translate(10 10)">{inside}</g>
///     </svg>
/// );
/// # }
/// ```
#[derive(Clone, Debug)]
#[must_use]
pub struct LumaMatte<'a> {
    drawing: Svgr<'a>,
    inverted: bool,
}

impl<'a> LumaMatte<'a> {
    /// Select light areas. For an image, place its `<image>` element in
    /// the same local coordinate system as the layer to reveal. For native
    /// images created in memory or returned by [`crate::Clip::image`], enable
    /// `compile-time-svgtree` so the image data travels with the SVG tree.
    pub fn new(drawing: Svgr<'a>) -> Self {
        Self {
            drawing,
            inverted: false,
        }
    }

    /// Swap light and dark after rendering the matte drawing as a group.
    /// This inverts RGB only, leaving the matte's original coverage intact.
    pub fn inverted(mut self) -> Self {
        self.inverted = !self.inverted;
        self
    }

    /// A white drawing with the selection in its alpha channel, ready for
    /// use wherever an alpha mask is expected. To limit a correction on a
    /// translucent source, use this to mix the effect on that layer. Overlaying
    /// another copy of the layer would increase its opacity.
    pub fn coverage(self, width: u32, height: u32) -> Svgr<'a> {
        self.reveal(
            width,
            height,
            svgr!(<rect width={width} height={height} fill="white"/>),
        )
    }

    /// Multiply the composited layer's alpha by the matte in a local rectangle
    /// from (0, 0) to (width, height). Zero dimensions reveal nothing.
    /// Keep bounds tight, especially for dark selections which add an SVG filter.
    /// Reuse a result across frames only if the drawing, the layer and their
    /// references (including gradient stops) are all static.
    pub fn reveal(self, width: u32, height: u32, layer: Svgr<'a>) -> Svgr<'a> {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);

        if width == 0 || height == 0 {
            return Svgr::empty();
        }
        let id = format!("fframes-luma-{}", NEXT_ID.fetch_add(1, Ordering::Relaxed));
        let (filter, drawing) = if self.inverted {
            // Invert the drawing's straight channels before taking its luma.
            // Inverting the mask alpha instead would reveal unpainted regions.
            let filter_id = format!("{id}-invert");
            (
                svgr!(
                    <filter id={filter_id.clone()} filterUnits="userSpaceOnUse" x="0" y="0"
                        width={width} height={height} color-interpolation-filters="sRGB">
                        <feComponentTransfer>
                            <feFuncR type="linear" slope="-1" intercept="1"/>
                            <feFuncG type="linear" slope="-1" intercept="1"/>
                            <feFuncB type="linear" slope="-1" intercept="1"/>
                        </feComponentTransfer>
                    </filter>
                ),
                svgr!(<g filter={format!("url(#{filter_id})")}>{self.drawing}</g>),
            )
        } else {
            (Svgr::empty(), self.drawing)
        };

        svgr!(
            <defs>
                {filter}
                <mask id={id.clone()} mask-type="luminance" color-interpolation="sRGB"
                    maskUnits="userSpaceOnUse" maskContentUnits="userSpaceOnUse"
                    x="0" y="0" width={width} height={height}>{drawing}</mask>
            </defs>
            <g mask={format!("url(#{id})")}>{layer}</g>
        )
    }
}

#[cfg(all(test, feature = "cpu_renderer", not(target_arch = "wasm32")))]
#[test]
fn dark_matte_excludes_unpainted_areas_and_tracks_changing_stops() {
    use crate::{
        AudioMap, Color, CpuFrameRenderer, Duration, FFramesContext, Frame, FrameRenderer,
        Previewer, RenderOptions, Video,
    };

    struct Scene;
    impl Video for Scene {
        const WIDTH: usize = 48;
        const HEIGHT: usize = 32;
        const FPS: usize = 1;
        const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

        fn duration(&self) -> Duration<'_> {
            Duration::Frames(2)
        }

        fn audio(&self) -> AudioMap<'_> {
            AudioMap::none()
        }

        fn render_frame(&self, frame: Frame, _: &FFramesContext) -> Svgr<'_> {
            let color = if frame.index == 0 { "black" } else { "white" };
            let drawing = svgr!(
                <rect width="8" height="16" fill="url(#tone)"/>
                <rect x="8" width="4" height="16" fill="black" fill-opacity="0.5"/>
                <rect x="16" width="6" height="16" fill="gray"/>
            );
            let layer = svgr!(<rect width="24" height="16" fill="red"/>);
            let matte = LumaMatte::new(drawing);
            let light = matte.clone().reveal(16, 16, layer.clone());
            let dark = matte.inverted().reveal(16, 16, layer);
            let primaries = LumaMatte::new(svgr!(
                <rect width="4" height="4" fill="red"/>
                <rect x="4" width="4" height="4" fill="lime"/>
                <rect x="8" width="4" height="4" fill="blue"/>
            ));
            let bright_rgb = primaries.clone().coverage(12, 4);
            let dark_rgb = primaries.inverted().coverage(12, 4);
            let none = LumaMatte::new(Svgr::empty()).inverted().coverage(6, 6);
            let zero =
                LumaMatte::new(svgr!(<rect width="6" height="6" fill="white"/>)).coverage(0, 6);
            svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" width="48" height="32">
                    <defs><linearGradient id="tone">
                        <stop offset="0" stop-color={color}/>
                        <stop offset="1" stop-color={color}/>
                    </linearGradient></defs>
                    <rect width="48" height="32" fill="blue"/>
                    {none}{zero}
                    <g transform="translate(4 26)">{bright_rgb}</g>
                    <g transform="translate(28 26)">{dark_rgb}</g>
                    <g transform="translate(4 8)">{light}</g>
                    <g transform="translate(28 8)">{dark}</g>
                    <rect x="28" y="8" width="4" height="4" fill="lime"/>
                </svg>
            )
        }
    }

    let mut renderer = CpuFrameRenderer::default();
    let mut preview = Previewer::new(&Scene, &RenderOptions::default()).unwrap();
    let first = preview.render(0, &mut renderer).unwrap().pixels;
    let next = preview.render(1, &mut renderer).unwrap().pixels;
    let pixel = |x, y| 4 * (y * Scene::WIDTH + x)..4 * (y * Scene::WIDTH + x + 1);
    assert_eq!(&first[pixel(6, 16)], &[0, 0, 255, 255]);
    assert_eq!(&next[pixel(6, 16)], &[255, 0, 0, 255]);
    assert_eq!(&first[pixel(30, 16)], &[255, 0, 0, 255]);
    assert_eq!(&next[pixel(30, 16)], &[0, 0, 255, 255]);
    for frame in [&first, &next] {
        assert_eq!(&frame[pixel(2, 2)], &[0, 0, 255, 255]);
        assert_eq!(&frame[pixel(30, 10)], &[0, 255, 0, 255]);
        assert_eq!(&frame[pixel(38, 16)], &[128, 0, 127, 255]);
        // A white mask over blue puts the coverage into the red channel.
        for (x, luma) in [(6, 54), (10, 182), (14, 18)] {
            assert!(frame[pixel(x, 28)][0].abs_diff(luma) <= 1);
            assert!(frame[pixel(x + 24, 28)][0].abs_diff(255 - luma) <= 1);
        }
        for x in [17, 22, 41, 46] {
            assert_eq!(&frame[pixel(x, 16)], &[0, 0, 255, 255]);
        }
    }
    assert!(first == preview.render(0, &mut renderer).unwrap().pixels);

    let export = preview.svg(1).unwrap();
    let tree = crate::usvgr::Tree::from_str(
        &export,
        &crate::usvgr::Options::default(),
        &crate::usvgr::fontdb::Database::new(),
    )
    .unwrap();
    let round_trip = CpuFrameRenderer::default()
        .render_tree(&tree, Color::TRANSPARENT, 48, 32)
        .unwrap();
    assert!(round_trip.pixels == next);
}
