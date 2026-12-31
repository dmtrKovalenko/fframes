use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Svgr, svgr};

/// Mix an SVG color correction into one image or group while retaining its alpha.
///
/// Supply RGB-only filter primitives such as `<feColorMatrix>` or
/// `<feComponentTransfer>` that preserve alpha. They receive the isolated layer
/// as `SourceGraphic`. The mix interpolates its sRGB colors with the last result
/// before compositing onto the background. Keep overlays outside the adjustment
/// and avoid children that rely on blending with a backdrop. To compare the
/// exact same antialiased edges of a vector drawing, rasterize it once with
/// [`FFramesContext::render_svgr`](crate::FFramesContext::render_svgr) and pass
/// an `<image>`. Filters can change how vector edges are sampled.
///
/// ```rust,standalone_crate
/// # use fframes::{Svgr, lazy_static, usvgr};
/// # fn main() {
/// use fframes::{SvgAdjustment, svgr};
///
/// let tile = svgr!(<rect width="320" height="180" fill="tomato" fill-opacity="0.5"/>);
/// let mono = SvgAdjustment::new(svgr!(<feColorMatrix type="saturate" values="0"/>));
/// let left = mono.amount(0.75)
///     .mask(svgr!(<rect width="160" height="180"/>))
///     .apply(320, 180, tile);
/// let frame = svgr!(
///     <svg xmlns="http://www.w3.org/2000/svg" width="640" height="360">
///         <rect width="640" height="360" fill="navy"/>
///         <g transform="translate(40 90)">{left}</g>
///         <rect y="240" width="640" height="12" fill="gold"/>
///     </svg>
/// );
/// # }
/// ```
///
/// For an animated comparison or a local clip, run
/// `cargo run -p fframes_skia_renderer --features cli --example adjustment -- --help`.
#[derive(Clone, Debug)]
#[must_use]
pub struct SvgAdjustment<'a> {
    effect: Svgr<'a>,
    amount: f32,
    mask: Option<Svgr<'a>>,
}

impl<'a> SvgAdjustment<'a> {
    /// Start with a full-strength correction over the whole layer.
    pub fn new(effect: Svgr<'a>) -> Self {
        Self {
            effect,
            amount: 1.0,
            mask: None,
        }
    }

    /// Set the strength, clamped to 0..=1. Zero and non-finite values bypass
    /// the filter while keeping the layer isolated.
    pub fn amount(mut self, amount: f32) -> Self {
        self.amount = amount;
        self
    }

    /// Multiply the strength by the alpha of this local drawing. Opaque black
    /// selects just as much as opaque white. Pass a shape, group or image,
    /// and use `stop-opacity` for a feathered edge. This uses `<feImage>`, which
    /// takes the full SVG rendering path in the browser editor.
    pub fn mask(mut self, mask: Svgr<'a>) -> Self {
        self.mask = Some(mask);
        self
    }

    /// Apply the correction once, after compositing the children of `layer`.
    /// Each call creates fresh SVG definition IDs. For static content you can
    /// build the result once and reuse it across frames.
    ///
    /// The filter clips to the local rectangle from (0, 0) to (width, height).
    /// Include the whole layer, even outside the mask. Keep bounds tight as
    /// filters use intermediate images this size. Zero dimensions bypass the filter.
    /// For portable mask placement, position the result with an outer translation
    /// or positive axis-aligned scale. The built-in CPU renderer drops rotation,
    /// reflection and skew when sampling a referenced mask.
    pub fn apply(self, width: u32, height: u32, layer: Svgr<'a>) -> Svgr<'a> {
        // Keep instances independent. A fresh ID also prevents svgr
        // from reusing a previous frame when a gradient keeps its ID but
        // changes its stops, or two color matrix kinds have the same value.
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = format!(
            "fframes-adjustment-{}",
            NEXT_ID.fetch_add(1, Ordering::Relaxed)
        );
        if self.amount <= 0.0 || !self.amount.is_finite() || width == 0 || height == 0 {
            // A filter already isolates its input. Keep the same compositing
            // step on bypass, including rounding over a translucent background.
            return svgr!(<g id={id} isolation="isolate">{layer}</g>);
        }
        let amount = self.amount.min(1.0);
        let (definition, selection) = match self.mask {
            Some(mask) => (
                // The converted SVG writer takes the referenced group's ID
                // from its first child. Name both so the exported href resolves.
                svgr!(
                    <g id={format!("{id}-mask")}>
                        <g id={format!("{id}-drawing")}>{mask}</g>
                    </g>
                ),
                svgr!(
                    <feImage href={format!("#{id}-mask")} x="0" y="0" width={width} height={height}
                        result="fframes-coverage"/>
                    <feComposite in="fframes-color" in2="fframes-coverage" operator="in"/>
                ),
            ),
            None => (Svgr::empty(), Svgr::empty()),
        };

        // Put the mix weight in the corrected color's alpha. Source-atop then
        // interpolates RGB and keeps the destination's coverage, including at
        // translucent edges. Drawing a second copy source-over would add coverage.
        svgr!(
            <defs>
                {definition}
                <filter id={id.clone()} filterUnits="userSpaceOnUse" color-interpolation-filters="sRGB"
                        x="0" y="0" width={width} height={height}>
                    {self.effect}
                    <feComponentTransfer result="fframes-color">
                        <feFuncA type="linear" slope="0" intercept={amount}/>
                    </feComponentTransfer>
                    {selection}
                    <feComposite in2="SourceGraphic" operator="atop"/>
                </filter>
            </defs>
            <g filter={format!("url(#{id})")}>{layer}</g>
        )
    }
}

#[cfg(all(test, feature = "cpu_renderer", not(target_arch = "wasm32")))]
#[test]
fn group_is_corrected_before_the_background_and_overlay_are_composited() {
    use crate::{
        AudioMap, Color, CpuFrameRenderer, Duration, FFramesContext, Frame, Previewer,
        RenderOptions, Video,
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
            let group = svgr!(
                <rect width="32" height="16" fill="red" fill-opacity="0.5"/>
                <rect y="8" width="32" height="8" fill="red"/>
            );
            let opacity = frame.index;
            let mono = SvgAdjustment::new(svgr!(<feColorMatrix type="saturate" values="0"/>));
            let bypass = mono.clone().amount(0.).apply(
                8,
                8,
                svgr!(<rect width="8" height="8" fill="url(#selection)"/>),
            );
            let mixed = mono
                .mask(svgr!(<rect width="24" height="16" fill="url(#selection)"/>))
                .apply(32, 16, group);
            svgr!(
                <svg xmlns="http://www.w3.org/2000/svg" width="48" height="32">
                    <defs>
                        <linearGradient id="selection">
                            <stop offset="0" stop-opacity={opacity} stop-color="red"/>
                            <stop offset="1" stop-opacity={opacity} stop-color="red"/>
                        </linearGradient>
                    </defs>
                    <rect width="48" height="32" fill="blue"/>
                    <g transform="translate(40 0)">{bypass}</g>
                    <g transform="translate(8 8)">{mixed}</g>
                    <rect x="10" y="10" width="4" height="4" fill="lime"/>
                </svg>
            )
        }
    }

    let mut preview = Previewer::new(&Scene, &RenderOptions::default()).unwrap();
    let mut cpu = CpuFrameRenderer::default();
    let first = preview.render(0, &mut cpu).unwrap().pixels;
    let second = preview.render(1, &mut cpu).unwrap().pixels;
    let pixel = |x, y| 4 * (y * Scene::WIDTH + x)..4 * (y * Scene::WIDTH + x + 1);
    assert_eq!(&first[pixel(44, 4)], &[0, 0, 255, 255]);
    assert_eq!(&second[pixel(44, 4)], &[255, 0, 0, 255]);
    assert_eq!(&first[pixel(20, 20)], &[255, 0, 0, 255]);
    assert_eq!(&second[pixel(20, 20)], &[54, 54, 54, 255]);
    assert_eq!(&second[pixel(20, 12)], &[27, 27, 154, 255]);
    assert_eq!(&second[pixel(12, 12)], &[0, 255, 0, 255]);
    assert_eq!(&second[pixel(36, 20)], &[255, 0, 0, 255]);
    assert_eq!(&second[pixel(4, 4)], &[0, 0, 255, 255]);
    assert!(preview.render(0, &mut cpu).unwrap().pixels == first);

    // The CLI's converted SVG must keep a resolvable reference to the mask.
    let export = preview.svg(1).unwrap();
    let tree = crate::usvgr::Tree::from_str(
        &export,
        &crate::usvgr::Options::default(),
        &crate::usvgr::fontdb::Database::new(),
    )
    .unwrap();
    let round_trip = crate::FrameRenderer::render_tree(
        &mut CpuFrameRenderer::default(),
        &tree,
        Color::TRANSPARENT,
        48,
        32,
    )
    .unwrap();
    assert!(round_trip.pixels == second);
}
