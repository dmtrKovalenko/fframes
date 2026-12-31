// The mipmap levels of a material texture from an image on the GPU (an svgr image or a 3D
// render). Materials sample the finished texture through its sRGB view.

@group(0) @binding(0) var src: texture_2d<f32>;

// The vectors keep the tables packed at uniform-buffer alignment.
struct Colors {
    decode: array<vec4f, 64>,
    alpha: array<vec4f, 64>,
    encode: array<vec4f, 480>,
}
@group(0) @binding(1) var<uniform> colors: Colors;

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    let uv = vec2f(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4f(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn to_linear(c: u32) -> f32 {
    return colors.decode[c >> 2u][c & 3u];
}

fn to_srgb(c: f32) -> f32 {
    let bin = min(select(u32(c * 512.0) + 448u, u32(c * 4096.0), c < 0.125), 959u);
    let pair = colors.encode[bin >> 1u];
    let bounds = select(pair.xy, pair.zw, (bin & 1u) != 0u);
    return bounds.x + select(0.0, 1.0, c >= bounds.y);
}

// Level 0: the premultiplied sRGB texels of the image with straight alpha, rounded like
// on the CPU.
@fragment
fn fs_level0(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let c = textureLoad(src, vec2i(position.xy), 0);
    if c.a == 0.0 || c.a == 1.0 {
        return c;
    }
    let texel = vec4u(round(c * 255.0));
    let rgb = min(texel.rgb * 255u / texel.a, vec3u(255u));
    return vec4f(vec3f(rgb) / 255.0, c.a);
}

// Vulkan used the hardware sRGB transfers before Metal supported shared
// textures. Keep its rounding and avoid table lookups on this path.
@fragment
fn fs_down_srgb(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let last = vec2i(textureDimensions(src)) - 1;
    let base = vec2i(position.xy) * 2;
    var sum = vec4f(0.0);
    for (var i = 0; i < 4; i++) {
        sum += textureLoad(src, min(base + vec2i(i & 1, i >> 1), last), 0);
    }
    return sum / 4.0;
}

// Average four texels in linear light, then round like the CPU mip generator.
@fragment
fn fs_down(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let last = vec2i(textureDimensions(src)) - 1;
    let base = vec2i(position.xy) * 2;
    var sum = vec4f(0.0);
    for (var i = 0; i < 4; i++) {
        let value = textureLoad(src, min(base + vec2i(i & 1, i >> 1), last), 0);
        let c = vec4u(round(value * 255.0));
        sum += vec4f(to_linear(c.r), to_linear(c.g), to_linear(c.b),
                     colors.alpha[c.a >> 2u][c.a & 3u]);
    }
    let mean = sum / 4.0;
    return vec4f(to_srgb(mean.r), to_srgb(mean.g), to_srgb(mean.b),
                 floor(mean.a * 255.0 + 0.5)) / 255.0;
}
