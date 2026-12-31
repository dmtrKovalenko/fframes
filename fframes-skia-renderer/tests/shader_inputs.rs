//! Render the same frame's SVG at twice the final resolution, then sample it in `SkSL`.

use fframes::{
    AudioMap, Color, Duration, FFramesContext, Frame, Shader, ShaderUniforms, Svgr, Video,
};
use fframes_skia_renderer::{SkiaBackend, SkiaCpuCtx, SkiaFFramesRenderer, SkiaPipelineConfig};

struct TwoPass(Shader);

impl Video for TwoPass {
    const FPS: usize = 30;
    const WIDTH: usize = 64;
    const HEIGHT: usize = 64;
    const BACKGROUND_COLOR: Color = Color::WHITE;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(2)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let fill = if frame.index == 0 { "#f00" } else { "#0f0" };
        let screen = ctx.render_svgr(
            fframes::svgr!(
                <svg width="48" height="32">
                    <rect width="24" height="16" fill={fill} />
                    <rect x="24" y="16" width="24" height="16" fill="#804020" fill-opacity="0.5" />
                </svg>
            ),
            96,
            64,
        ).expect("offscreen SVG");
        #[cfg(any(feature = "wgpu", feature = "metal-wgpu"))]
        assert_eq!(
            fframes::resolve_wgpu_layer(&screen.href()).map(|layer| layer.gpu_id()),
            fframes::shared_gpu().map(|gpu| gpu.id()),
        );
        let output = self
            .0
            .draw(&frame, ShaderUniforms::new().image("iChannel0", &screen));
        fframes::svgr!(
            <svg width="64" height="64">
                <image href={output.href()} x="8" y="16" width="48" height="32" />
            </svg>
        )
    }
}

fn check(backend: &impl SkiaBackend) {
    let video = TwoPass(Shader::sksl(
        "uniform shader iChannel0;
         uniform float3 iResolution;
         half4 main(float2 coord) {
             return iChannel0.eval(coord * float2(96, 64) / iResolution.xy).bgra;
         }",
    ));
    for (index, expected) in [[0, 0, 255, 255], [0, 255, 0, 255]].into_iter().enumerate() {
        let renderer = SkiaFFramesRenderer::new(SkiaPipelineConfig::default(), backend);
        let pixels =
            fframes::render_frame(index, &video, renderer, &fframes::RenderOptions::default())
                .expect("render two passes");
        let pixel = |x: usize, y: usize| &pixels[(y * TwoPass::WIDTH + x) * 4..][..4];
        assert_eq!(pixel(20, 24), expected);
        assert_eq!(pixel(44, 24), [255; 4]); // transparent input
        assert_eq!(pixel(4, 4), [255; 4]); // outside the output
        // The half-transparent RGB (128, 64, 32) has its channels swapped over white.
        for (actual, expected) in pixel(44, 40).iter().zip([143, 159, 191, 255]) {
            assert!(actual.abs_diff(expected) <= 1, "pixel {:?}", pixel(44, 40));
        }
    }
}

#[test]
fn svg_pixels_feed_a_shader_in_the_same_frame() {
    check(&SkiaCpuCtx::new(TwoPass::WIDTH, TwoPass::HEIGHT));
}

#[cfg(any(feature = "wgpu", feature = "metal-wgpu"))]
#[test]
fn svg_textures_feed_a_shader_in_the_same_frame() {
    #[cfg(feature = "metal-wgpu")]
    use fframes_skia_renderer::metal::SkiaMetalCtx as GpuCtx;
    #[cfg(not(feature = "metal-wgpu"))]
    use fframes_skia_renderer::vulkan::SkiaVulkanCtx as GpuCtx;

    let Ok(ctx) = GpuCtx::new(TwoPass::WIDTH, TwoPass::HEIGHT) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    assert!(ctx.shared_gpu().is_some(), "wgpu opens the device");
    check(&ctx);
}
