use std::sync::Arc;

use fframes::media::{ImageData, ImageMetadata};
use fframes::{Color, Frame, Shader, ShaderUniforms, Svgr, usvgr};
use fframes_skia_renderer::render::{RenderCache, compile_shader, render_tree};
use skia_safe::{AlphaType, ColorType, ImageInfo, Surface};

const SIZE: i32 = 100;

struct Canvas {
    surface: Surface,
    info: ImageInfo,
    cache: RenderCache,
}

impl Canvas {
    fn new() -> Self {
        let info = ImageInfo::new(
            (SIZE, SIZE),
            ColorType::RGBA8888,
            AlphaType::Premul,
            skia_safe::ColorSpace::new_srgb(),
        );
        let surface = skia_safe::surfaces::raster(&info, None, None).expect("raster surface");
        Self {
            surface,
            info,
            cache: RenderCache::new(),
        }
    }

    fn render(&mut self, svgr: Svgr) {
        let tree = svgr
            .into_svg_tree(
                &usvgr::Options::default(),
                &mut usvgr::Cache::default(),
                &usvgr::fontdb::Database::new(),
            )
            .expect("valid svgr");

        self.surface.canvas().clear(skia_safe::Color::WHITE);
        render_tree(&tree, self.surface.canvas(), &mut self.cache);
    }

    fn pixel(&mut self, x: i32, y: i32) -> [u8; 4] {
        let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
        assert!(
            self.surface
                .read_pixels(&self.info, &mut pixels, (SIZE * 4) as usize, (0, 0))
        );
        let i = ((y * SIZE + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }
}

fn assert_near(actual: [u8; 4], expected: [u8; 4]) {
    let close = actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (i32::from(*a) - i32::from(e)).abs() <= 4);
    assert!(close, "expected ~{expected:?}, got {actual:?}");
}

#[test]
fn channel_resolution_is_the_size_of_the_bound_images() {
    let shader = Shader::shadertoy(
        "uniform vec3 iChannelResolution[4];
         uniform shader iChannel2, iChannel0;
         void mainImage(out vec4 color, in vec2 p) {
             if (p.x < 30.) color = vec4(iChannelResolution[0] / vec3(8., 4., 1.), 1.);
             else if (p.x < 60.) color = vec4(iChannelResolution[1], 1.);
             else color = vec4(iChannelResolution[2] / vec3(4., 8., 1.), 1.);
         }",
    );
    let wide = fframes::rendered_image(6, 2, vec![255; 6 * 2 * 4]);
    let tall = fframes::rendered_image(1, 6, vec![255; 6 * 4]);
    let uniforms = ShaderUniforms::new()
        .image("iChannel0", &wide)
        .image("iChannel2", &tall);
    let frame = Frame::new(0, 0, 30);
    let layer = shader.draw(&frame, uniforms.clone());
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg width="100" height="100">
            <image href={layer.href()} width="100" height="100" />
        </svg>
    ));
    assert_near(canvas.pixel(15, 50), [191, 128, 255, 255]);
    assert_near(canvas.pixel(45, 50), [0, 0, 0, 255]);
    assert_near(canvas.pixel(75, 50), [64, 191, 255, 255]);

    // an explicit value wins
    let layer = shader.draw(&frame, uniforms.float3("iChannelResolution", 8., 0., 0.));
    canvas.render(fframes::svgr!(
        <svg width="100" height="100">
            <image href={layer.href()} width="100" height="100" />
        </svg>
    ));
    assert_near(canvas.pixel(15, 50), [255, 0, 0, 255]);
    assert_near(canvas.pixel(75, 50), [0, 0, 0, 255]);
}

#[test]
fn sksl_gradient_uses_element_resolution() {
    let shader = Shader::sksl(
        "uniform float3 iResolution;
         half4 main(float2 coord) {
             return half4(coord.x / iResolution.x, 0.0, 0.0, 1.0);
         }",
    );
    let layer = shader.draw(&Frame::new(0, 0, 30), ShaderUniforms::new());

    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
            <image href={layer.href()} x="0" y="0" width="100" height="100" />
        </svg>
    ));

    assert!(canvas.pixel(1, 50)[0] < 8);
    assert!(canvas.pixel(98, 50)[0] > 245);
    assert_eq!(canvas.pixel(50, 50)[3], 255);
}

#[test]
fn float_arrays_fill_only_their_declared_elements() {
    let shader = Shader::sksl(
        "uniform float left, bands[3], right;
         uniform half gains[2];
         half4 main(float2 p) {
             if (p.x < 30) return half4(bands[0], bands[1], bands[2], 1);
             if (p.x < 60) return half4(left, right, 0, 1);
             return half4(gains[0], gains[1], 0, 1);
         }",
    );
    let uniforms = ShaderUniforms::new()
        .float("left", 0.25)
        .float("right", 0.75)
        .float_array("bands", [1., 1., 1., 1.])
        .float_array("bands", [0.5, 0.25])
        .float("bands[1]", 1.)
        .float("bands[3]", 1.)
        .float_array("gains", [0.5, 1.]);
    let layer = shader.draw(&Frame::new(0, 0, 30), uniforms);
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg width="100" height="100">
            <image href={layer.href()} width="100" height="100" />
        </svg>
    ));
    assert_near(canvas.pixel(15, 50), [128, 255, 0, 255]);
    assert_near(canvas.pixel(45, 50), [64, 191, 0, 255]);
    assert_near(canvas.pixel(75, 50), [128, 255, 0, 255]);
}

#[test]
fn user_uniforms_transforms_and_opacity_apply() {
    let shader = Shader::sksl(
        "uniform float4 uTint;
         half4 main(float2 coord) { return half4(uTint); }",
    );
    let layer = shader.draw(
        &Frame::new(0, 0, 30),
        ShaderUniforms::new().color("uTint", Color::hex("#0000ff")),
    );

    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
            <g transform="translate(50 0)" opacity="0.5">
                <image href={layer.href()} x="0" y="0" width="50" height="100" />
            </g>
        </svg>
    ));

    // Left half is untouched, right half is blue at half opacity over white.
    assert_near(canvas.pixel(25, 50), [255, 255, 255, 255]);
    assert_near(canvas.pixel(75, 50), [128, 128, 255, 255]);
}

#[test]
fn shadertoy_builtins_defines_and_bottom_left_origin() {
    let shader = Shader::shadertoy(
        "#define GREEN 1.0
         void mainImage(out vec4 fragColor, in vec2 fragCoord) {
             vec2 uv = fragCoord / iResolution.xy;
             fragColor = vec4(fract(iTime), uv.y * GREEN, 0.0, 0.25);
         }",
    );
    compile_shader(&shader).expect("shadertoy shader compiles");

    // frame 15 at 30 fps: iTime = 0.5
    let layer = shader.draw(&Frame::new(15, 15, 30), ShaderUniforms::new());

    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
            <image href={layer.href()} x="0" y="0" width="100" height="100" />
        </svg>
    ));

    let top = canvas.pixel(50, 1);
    let bottom = canvas.pixel(50, 98);
    // Shadertoy's y axis points up, and its alpha is ignored.
    assert!(
        top[1] > 245 && bottom[1] < 8,
        "top {top:?}, bottom {bottom:?}"
    );
    assert!(
        (i32::from(top[0]) - 128).abs() <= 2,
        "iTime = 0.5, got {top:?}"
    );
    assert_eq!(top[3], 255);
}

#[test]
fn image_children_are_sampled() {
    let red = Arc::new(usvgr::PreloadedImageData::new(
        "red.png".into(),
        2,
        2,
        &[255, 0, 0, 255].repeat(4),
    ));
    let image = ImageData::new_from_raw_data(
        red,
        "red.png".into(),
        ImageMetadata {
            width: 2,
            height: 2,
        },
    );

    let shader = Shader::sksl(
        "uniform shader iChannel0;
         half4 main(float2 coord) { return iChannel0.eval(float2(1.0)).bgra; }",
    );
    let layer = shader.draw(
        &Frame::new(0, 0, 30),
        ShaderUniforms::new().image("iChannel0", &image),
    );

    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
            <image href={layer.href()} x="0" y="0" width="100" height="100" />
        </svg>
    ));

    // Swizzled to blue, proving the pixels went through the program.
    assert_near(canvas.pixel(50, 50), [0, 0, 255, 255]);
}

#[test]
fn each_image_child_has_its_own_sampler() {
    use fframes::{ShaderFilter, ShaderSampler, ShaderTileMode};

    let red = [255, 0, 0, 255];
    let blue = [0, 0, 255, 255];
    let image = fframes::rendered_image(2, 1, [red, blue].concat());
    let shader = Shader::sksl(
        "uniform shader photo, pattern, cutout;
         half4 main(float2 p) {
             float2 uv = float2(2.9, 0.5);
             if (p.x < 30) return photo.eval(uv);
             if (p.x < 60) return pattern.eval(uv);
             return cutout.eval(uv);
         }",
    )
    .with_sampler(
        "pattern",
        ShaderSampler {
            filter: ShaderFilter::Nearest,
            tile_x: ShaderTileMode::Repeat,
            ..Default::default()
        },
    )
    .with_sampler(
        "cutout",
        ShaderSampler {
            tile_x: ShaderTileMode::Decal,
            ..Default::default()
        },
    );
    let layer = shader.draw(
        &Frame::new(0, 0, 30),
        ShaderUniforms::new()
            .image("photo", &image)
            .image("pattern", &image)
            .image("cutout", &image),
    );
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg width="100" height="100">
            <image href={layer.href()} width="100" height="100" />
        </svg>
    ));

    assert_near(canvas.pixel(15, 50), blue);
    // x = 2.9 repeats to 0.9, which the linear filter would mix with blue
    assert_near(canvas.pixel(45, 50), red);
    assert_near(canvas.pixel(75, 50), [255; 4]);
}

#[test]
fn backdrop_child_samples_what_is_painted_underneath() {
    // Reads the backdrop 50 units to the left, in the element's own coordinates.
    let shader = Shader::sksl(
        "uniform shader uBackdrop;
         half4 main(float2 coord) { return uBackdrop.eval(coord - float2(50.0, 0.0)); }",
    );
    let layer = shader.draw(&Frame::new(0, 0, 30), ShaderUniforms::new());

    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
            <rect x="0" y="0" width="50" height="100" fill="#ff0000" />
            <rect x="50" y="0" width="50" height="100" fill="#0000ff" />
            <image href={layer.href()} x="50" y="0" width="50" height="100" />
        </svg>
    ));

    // The left half is untouched; the right half now shows the red copied from the left.
    assert_near(canvas.pixel(25, 50), [255, 0, 0, 255]);
    assert_near(canvas.pixel(75, 50), [255, 0, 0, 255]);
}

#[test]
fn backdrop_child_in_a_clipped_group_sees_its_blended_sibling() {
    let shader = Shader::sksl(
        "uniform shader uBackdrop;
         half4 main(float2 coord) { return uBackdrop.eval(coord - float2(50.0, 0.0)); }",
    );
    let layer = shader.draw(&Frame::new(0, 0, 30), ShaderUniforms::new());
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <defs><clipPath id="c"><rect x="10" width="80" height="100" /></clipPath></defs>
            <rect width="100" height="100" fill="blue" />
            <g clip-path="url(#c)">
                <rect width="50" height="100" fill="red" style="mix-blend-mode:multiply" />
                <image href={layer.href()} x="50" width="50" height="100" />
            </g>
        </svg>
    ));

    assert_near(canvas.pixel(75, 50), [0, 0, 0, 255]);
}

#[test]
fn invalid_shaders_report_errors_and_are_skipped() {
    let shader = Shader::sksl("half4 main(float2 coord) { return nope; }");
    let error = compile_shader(&shader).expect_err("invalid sksl");
    assert!(error.contains("nope"), "{error}");

    let layer = shader.draw(&Frame::new(0, 0, 30), ShaderUniforms::new());
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100" width="100" height="100">
            <image href={layer.href()} x="0" y="0" width="100" height="100" />
        </svg>
    ));
    assert_near(canvas.pixel(50, 50), [255, 255, 255, 255]);
}

#[test]
fn isolated_backdrops_are_transparent_without_affecting_siblings() {
    // Yellow marks transparent input. A snapshot of the red frame turns blue.
    let shader = Shader::sksl(
        "uniform shader uBackdrop;
         half4 main(float2 p) {
             half4 c = uBackdrop.eval(p);
             return c.a == 0 ? half4(1, 1, 0, 1) : c.bgra;
         }",
    );
    let frame = Frame::new(0, 0, 30);
    let layer = shader.draw(&frame, ShaderUniforms::new());
    let green = fframes::rendered_image(1, 1, vec![0, 255, 0, 255]);
    let explicit = shader.draw(&frame, ShaderUniforms::new().image("uBackdrop", &green));
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg width="100" height="100">
            <defs>
                <filter id="blur"><feGaussianBlur stdDeviation="1" /></filter>
                <mask id="full"><rect width="100" height="100" fill="white" /></mask>
                <clipPath id="clip"><rect x="80" width="5" height="100" /></clipPath>
                <clipPath id="inner"><rect x="20" width="10" height="100" /></clipPath>
            </defs>
            <rect width="100" height="100" fill="red" />
            <g opacity="0.5"><image href={layer.href()} width="10" height="100" /></g>
            <g opacity="0.5">
                <g opacity="0.5"><image href={layer.href()} x="10" width="10" height="100" /></g>
                <g clip-path="url(#inner)">
                    <image href={layer.href()} x="20" width="10" height="100" />
                </g>
                <image href={explicit.href()} x="30" width="10" height="100" />
            </g>
            <g mask="url(#full)"><image href={layer.href()} x="40" width="10" height="100" /></g>
            <g filter="url(#blur)"><image href={layer.href()} x="50" width="10" height="50" /></g>
            <g filter="url(#blur)" mask="url(#full)">
                <image href={layer.href()} x="50" y="50" width="10" height="50" />
            </g>
            <g style="isolation:isolate"><image href={layer.href()} x="60" width="10" height="100" /></g>
            <g style="mix-blend-mode:multiply"><image href={layer.href()} x="70" width="10" height="100" /></g>
            <g clip-path="url(#clip)"><image href={layer.href()} x="80" width="10" height="100" /></g>
            <image href={layer.href()} x="90" width="10" height="100" />
        </svg>
    ));

    assert_near(canvas.pixel(5, 50), [255, 128, 0, 255]);
    assert_near(canvas.pixel(15, 50), [255, 64, 0, 255]);
    assert_near(canvas.pixel(25, 50), [255, 128, 0, 255]); // still in the outer layer
    assert_near(canvas.pixel(35, 50), [127, 128, 0, 255]); // explicit image
    for (x, y) in [(45, 50), (55, 25), (55, 75), (65, 50)] {
        assert_near(canvas.pixel(x, y), [255, 255, 0, 255]);
    }
    assert_near(canvas.pixel(75, 50), [255, 0, 0, 255]); // yellow multiplied by red
    assert_near(canvas.pixel(82, 50), [0, 0, 255, 255]); // clip alone keeps the backdrop
    assert_near(canvas.pixel(87, 50), [255, 0, 0, 255]);
    assert_near(canvas.pixel(95, 50), [0, 0, 255, 255]); // sibling on the surface
}

#[test]
fn shaders_in_mask_contents_receive_an_empty_backdrop() {
    let shader = Shader::sksl(
        "uniform shader uBackdrop;
         half4 main(float2 p) { return half4(1 - uBackdrop.eval(p).a); }",
    );
    let mask = shader.draw(&Frame::new(0, 0, 30), ShaderUniforms::new());
    let mut canvas = Canvas::new();
    canvas.render(fframes::svgr!(
        <svg width="100" height="100">
            <defs>
                <mask id="luma"><image href={mask.href()} width="100" height="100" /></mask>
                <mask id="alpha" mask-type="alpha">
                    <image href={mask.href()} width="100" height="100" />
                </mask>
            </defs>
            <rect width="100" height="100" fill="red" />
            <g mask="url(#luma)"><rect width="50" height="100" fill="blue" /></g>
            <g mask="url(#alpha)"><rect x="50" width="50" height="100" fill="blue" /></g>
        </svg>
    ));
    assert_near(canvas.pixel(25, 50), [0, 0, 255, 255]);
    assert_near(canvas.pixel(75, 50), [0, 0, 255, 255]);
}
