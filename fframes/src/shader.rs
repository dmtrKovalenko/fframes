use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::media::ImageData;
use crate::{Color, Frame};

static NEXT_SHADER_ID: AtomicU64 = AtomicU64::new(1);

/// The language the shader source was written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaderLanguage {
    /// Plain `SkSL` with a `half4 main(float2 coord)` entry point.
    Sksl,
    /// Shadertoy GLSL with a `void mainImage(out vec4, in vec2)` entry point,
    /// translated to `SkSL` by [`Shader::shadertoy`].
    Shadertoy,
}

/// How an image bound with [`ShaderUniforms::image`] is sampled between pixel centers.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize))]
pub enum ShaderFilter {
    /// Interpolate the four neighboring pixels.
    #[default]
    Linear,
    /// Use the closest pixel, for example for pixel art or a lookup table.
    Nearest,
}

/// How a shader samples beyond an image's edge, independently on each axis.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize))]
pub enum ShaderTileMode {
    /// Extend the edge pixel.
    #[default]
    Clamp,
    /// Repeat the image.
    Repeat,
    /// Repeat the image, flipping every other tile.
    Mirror,
    /// Return transparent black beyond the edge.
    Decal,
}

/// Sampling for one image input of a [`Shader`]. Defaults to linear filtering and clamped edges.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize))]
pub struct ShaderSampler {
    pub filter: ShaderFilter,
    pub tile_x: ShaderTileMode,
    pub tile_y: ShaderTileMode,
}

/// A compiled-once GPU shader definition. Cheap to clone.
///
/// Create it once (in the video constructor or a `OnceLock`) and call
/// [`Shader::draw`] from `render_frame`. The renderer compiles and caches the
/// program the first time it is drawn. Native Skia logs compilation errors and
/// skips the layer. The web SDK's optional `skiaShaders` backend reports an
/// error to the caller. Use `fframes_skia_renderer::compile_shader` in a test
/// to validate a shader ahead of rendering.
#[derive(Clone)]
pub struct Shader {
    inner: Arc<ShaderInner>,
}

#[derive(Clone)]
struct ShaderInner {
    id: u64,
    language: ShaderLanguage,
    sksl: String,
    samplers: Vec<(Cow<'static, str>, ShaderSampler)>,
}

impl std::fmt::Debug for Shader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shader")
            .field("id", &self.inner.id)
            .field("language", &self.inner.language)
            .finish()
    }
}

impl Shader {
    /// A shader written in `SkSL`, Skia's shading language (GLSL ES 2 with
    /// `float2`/`half4` style types; `vec2`/`vec4`/`mat3` are accepted too).
    ///
    /// ```glsl
    /// uniform float3 iResolution;
    /// uniform float iTime;
    ///
    /// half4 main(float2 coord) {
    ///     float2 uv = coord / iResolution.xy;
    ///     return half4(uv, 0.5 + 0.5 * sin(iTime), 1.0);
    /// }
    /// ```
    ///
    /// The returned color is premultiplied alpha.
    pub fn sksl(source: impl Into<String>) -> Self {
        Self::new(ShaderLanguage::Sksl, source.into())
    }

    /// A shader pasted from Shadertoy: `void mainImage(out vec4 fragColor, in vec2 fragCoord)`.
    ///
    /// `iResolution`, `iTime`, `iTimeDelta`, `iFrame`, `iMouse` and `iDate` are
    /// declared for you, `fragCoord` has its origin at the bottom-left like on
    /// Shadertoy, and the output is opaque (Shadertoy ignores alpha).
    ///
    /// Translation is textual, so the shader must stay within what `SkSL`
    /// supports: object-like `#define NAME value` macros are expanded,
    /// `precision` statements are dropped, but function-like macros,
    /// `while` loops, non-constant loop bounds and `texture()` are not
    /// available. To sample an image declare `uniform shader iChannel0;` and
    /// pass the image with [`ShaderUniforms::image`]. To scale normalized UVs to
    /// the source size, declare `uniform float3 iChannelResolution[4];` and use
    /// `iChannel0.eval(uv * iChannelResolution[0].xy)`.
    ///
    /// The array is filled in both languages with `(width, height, 1)` in source pixels
    /// for the images bound to `iChannel0` to `iChannel3`, and zero for the others. A
    /// [`ShaderUniforms::float3`] of that name sets the first entry instead.
    pub fn shadertoy(source: impl AsRef<str>) -> Self {
        Self::new(
            ShaderLanguage::Shadertoy,
            shadertoy_to_sksl(source.as_ref()),
        )
    }

    fn new(language: ShaderLanguage, sksl: String) -> Self {
        Self {
            inner: Arc::new(ShaderInner {
                id: NEXT_SHADER_ID.fetch_add(1, Ordering::Relaxed),
                language,
                sksl,
                samplers: Vec::new(),
            }),
        }
    }

    /// Unique id of this shader, stable for its lifetime. Renderers key their
    /// compiled program caches by it.
    pub fn id(&self) -> u64 {
        self.inner.id
    }

    pub fn language(&self) -> ShaderLanguage {
        self.inner.language
    }

    /// The final `SkSL` source handed to Skia (after the Shadertoy translation).
    pub fn sksl_source(&self) -> &str {
        &self.inner.sksl
    }

    /// Set the sampling of the image input `name` ([`ShaderUniforms::image`]), on native
    /// Skia and in the web SDK's `skiaShaders` backend. An automatic backdrop ignores it.
    ///
    /// ```rust
    /// use fframes::{Shader, ShaderFilter, ShaderSampler, ShaderTileMode};
    ///
    /// let shader = Shader::sksl("uniform shader noise;
    ///     half4 main(float2 p) { return noise.eval(p); }")
    ///     .with_sampler("noise", ShaderSampler {
    ///         filter: ShaderFilter::Nearest,
    ///         tile_x: ShaderTileMode::Repeat,
    ///         tile_y: ShaderTileMode::Repeat,
    ///     });
    /// ```
    pub fn with_sampler(
        mut self,
        name: impl Into<Cow<'static, str>>,
        sampler: ShaderSampler,
    ) -> Self {
        let samplers = &mut Arc::make_mut(&mut self.inner).samplers;
        samplers.push((name.into(), sampler));
        self
    }

    /// The sampling settings for the named image, including the defaults for an unset input.
    pub fn sampler(&self, name: &str) -> ShaderSampler {
        self.inner
            .samplers
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map_or_default(|(_, sampler)| *sampler)
    }

    /// Queue this shader for the current frame and get an image to place with
    /// `<image href={layer.href()} x y width height />`.
    ///
    /// The element's `width`/`height` define the area the shader covers and
    /// the value of `iResolution`; `preserveAspectRatio` is ignored.
    pub fn draw(&self, frame: &Frame, uniforms: ShaderUniforms) -> ImageData<'static> {
        let draw = ShaderDraw {
            shader: self.clone(),
            uniforms: uniforms.values,
            time: frame.seconds(),
            time_delta: 1.0 / frame.fps.max(1) as f32,
            frame: frame.index,
        };

        registry::create_marker(draw)
    }
}

/// A single value bound to a named `uniform` of a [`Shader`].
#[derive(Debug, Clone)]
#[cfg_attr(target_arch = "wasm32", derive(serde::Serialize), serde(untagged))]
pub enum ShaderUniformValue {
    Float(f32),
    Float2([f32; 2]),
    Float3([f32; 3]),
    Float4([f32; 4]),
    Int(i32),
    /// A child `uniform shader` sampled with `.eval(coord)` in image pixels.
    #[cfg(not(target_arch = "wasm32"))]
    Image(Arc<usvgr::PreloadedImageData>),
    /// URL of an embedded image or a decoded browser video frame.
    #[cfg(target_arch = "wasm32")]
    Image(String),
}

/// Named uniform values for one [`Shader::draw`] call.
///
/// Values whose name is not declared by the shader, or whose type does not
/// match the declaration, are ignored (and logged once by the renderer).
#[derive(Debug, Clone, Default)]
pub struct ShaderUniforms {
    values: Vec<(Cow<'static, str>, ShaderUniformValue)>,
}

impl ShaderUniforms {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set(mut self, name: impl Into<Cow<'static, str>>, value: ShaderUniformValue) -> Self {
        self.values.push((name.into(), value));
        self
    }

    /// `uniform float name;`
    pub fn float(self, name: impl Into<Cow<'static, str>>, value: f32) -> Self {
        self.set(name, ShaderUniformValue::Float(value))
    }

    /// Set a scalar array such as `uniform float gains[3];` or `uniform half gains[3];`.
    /// It replaces the values set for the array before. Missing elements are zero and
    /// elements past the declared length are ignored.
    ///
    /// One element can be set with `.float("gains[1]", 0.8)`.
    pub fn float_array(
        mut self,
        name: impl Into<Cow<'static, str>>,
        values: impl AsRef<[f32]>,
    ) -> Self {
        let name = name.into();
        self.values
            .retain(|(key, _)| array_index(&name, key).is_none());
        for (index, &value) in values.as_ref().iter().enumerate() {
            // The browser reports an array of one element as a scalar.
            let key = if index == 0 {
                name.clone()
            } else {
                Cow::Owned(format!("{name}[{index}]"))
            };
            self.values.push((key, ShaderUniformValue::Float(value)));
        }
        self
    }

    /// `uniform float2 name;`
    pub fn float2(self, name: impl Into<Cow<'static, str>>, x: f32, y: f32) -> Self {
        self.set(name, ShaderUniformValue::Float2([x, y]))
    }

    /// `uniform float3 name;`
    pub fn float3(self, name: impl Into<Cow<'static, str>>, x: f32, y: f32, z: f32) -> Self {
        self.set(name, ShaderUniformValue::Float3([x, y, z]))
    }

    /// `uniform float4 name;`
    pub fn float4(
        self,
        name: impl Into<Cow<'static, str>>,
        x: f32,
        y: f32,
        z: f32,
        w: f32,
    ) -> Self {
        self.set(name, ShaderUniformValue::Float4([x, y, z, w]))
    }

    /// `uniform int name;`
    pub fn int(self, name: impl Into<Cow<'static, str>>, value: i32) -> Self {
        self.set(name, ShaderUniformValue::Int(value))
    }

    /// `uniform float4 name;` (or `half4`) as unpremultiplied RGBA in `0..1`.
    /// Pair it with animated colors: `.color("uTint", frame.animate(&tint))`.
    pub fn color(self, name: impl Into<Cow<'static, str>>, color: Color) -> Self {
        self.float4(
            name,
            f32::from(color.r) / 255.0,
            f32::from(color.g) / 255.0,
            f32::from(color.b) / 255.0,
            f32::from(color.a) / 255.0,
        )
    }

    /// `uniform shader name;` bound to an image, e.g. `ctx.get_image(..)` or a
    /// synced video frame. Sample it with `name.eval(coord)` where `coord` is
    /// in the image's pixels. The default is linear filtering with clamped
    /// edges. Use [`Shader::with_sampler`] to change it for this input.
    ///
    /// An SVG of the same frame rendered with
    /// [`FFramesContext::render_svgr`](crate::FFramesContext::render_svgr) works too, also
    /// at a higher resolution than the video. Its colors are premultiplied by alpha.
    ///
    /// On native Skia, a child named `uBackdrop` that has no image bound receives what is already
    /// painted under the element instead, in the element's own coordinates, so the
    /// shader can refract or otherwise process the content beneath it. The automatic
    /// input is transparent inside a recorded picture or a group isolated by opacity,
    /// a mask, a filter, a blend mode or `isolation: isolate`. A clip alone keeps the
    /// backdrop visible. An explicitly bound image works in all these groups.
    /// In the browser, bind an explicit image to every child.
    pub fn image(self, name: impl Into<Cow<'static, str>>, image: &ImageData<'_>) -> Self {
        let image = image.href();
        #[cfg(target_arch = "wasm32")]
        let image = image.to_owned();
        self.set(name, ShaderUniformValue::Image(image))
    }

    pub fn values(&self) -> &[(Cow<'static, str>, ShaderUniformValue)] {
        &self.values
    }
}

/// Everything a renderer needs to execute one queued [`Shader::draw`].
#[derive(Debug, Clone)]
pub struct ShaderDraw {
    pub shader: Shader,
    pub uniforms: Vec<(Cow<'static, str>, ShaderUniformValue)>,
    /// Seconds since the start of the video or scene (`iTime`).
    pub time: f32,
    /// Duration of one frame in seconds (`iTimeDelta`).
    pub time_delta: f32,
    /// Frame index (`iFrame`).
    pub frame: usize,
}

/// The element of the array `name` that the uniform `key` sets: `name` or `name[index]`.
fn array_index(name: &str, key: &str) -> Option<usize> {
    let suffix = key.strip_prefix(name)?;
    if suffix.is_empty() {
        return Some(0);
    }
    suffix.strip_prefix('[')?.strip_suffix(']')?.parse().ok()
}

impl ShaderDraw {
    /// The values set for the elements of the array `name`, in the order they were set.
    /// An index can be past the declared length.
    pub fn array_elements<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = (usize, &'a ShaderUniformValue)> {
        self.uniforms
            .iter()
            .filter_map(move |(key, value)| array_index(name, key).map(|index| (index, value)))
    }
}

/// Returns the shader draw request if `image` is a placeholder created by
/// [`Shader::draw`]. Called by rendering backends for every raster image.
#[cfg(not(target_arch = "wasm32"))]
pub fn resolve_shader_draw(image: &Arc<usvgr::PreloadedImageData>) -> Option<Arc<ShaderDraw>> {
    registry::resolve(image)
}

#[cfg(not(target_arch = "wasm32"))]
mod registry {
    use super::ShaderDraw;
    use crate::media::ImageData;
    use crate::media::markers::Markers;

    static MARKERS: Markers<ShaderDraw> = Markers::new("fframes-shader:");

    pub(super) fn create_marker(draw: ShaderDraw) -> ImageData<'static> {
        MARKERS.create(draw, 1, 1)
    }

    pub(super) fn resolve(
        image: &std::sync::Arc<usvgr::PreloadedImageData>,
    ) -> Option<std::sync::Arc<ShaderDraw>> {
        MARKERS.resolve(image)
    }
}

#[cfg(target_arch = "wasm32")]
#[doc(hidden)]
pub use registry::collect_shader_draws;

#[cfg(target_arch = "wasm32")]
mod registry {
    use std::cell::RefCell;

    use super::ShaderDraw;
    use crate::media::{ImageData, ImageMetadata, OwnedSharedString};

    thread_local! {
        static DRAWS: RefCell<Option<Vec<ShaderDraw>>> = const { RefCell::new(None) };
    }

    // Samplers go beside the uniforms: every string uniform is an image URL.
    impl serde::Serialize for ShaderDraw {
        fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeStruct;

            let mut draw = serializer.serialize_struct("ShaderDraw", 6)?;
            draw.serialize_field("shader", self.shader.sksl_source())?;
            draw.serialize_field("samplers", &self.shader.inner.samplers)?;
            draw.serialize_field("uniforms", &self.uniforms)?;
            draw.serialize_field("time", &self.time)?;
            draw.serialize_field("time_delta", &self.time_delta)?;
            draw.serialize_field("frame", &self.frame)?;
            draw.end()
        }
    }

    /// Keep each frame's draws with its SVG. A later draw of the same shader
    /// can have different uniforms, even within a single frame.
    pub fn collect_shader_draws<T>(render: impl FnOnce() -> T) -> (T, Vec<ShaderDraw>) {
        let previous = DRAWS.replace(Some(Vec::new()));
        let frame = render();
        (frame, DRAWS.replace(previous).unwrap_or_default())
    }

    pub(super) fn create_marker(draw: ShaderDraw) -> ImageData<'static> {
        let index = DRAWS.with_borrow_mut(|draws| {
            let Some(draws) = draws else { return 0 };
            let index = draws.len();
            draws.push(draw);
            index
        });
        let marker = format!("fframes:shader-{index}");
        ImageData::new_from_web_source(
            OwnedSharedString::new_owned(marker.as_str()),
            marker.clone(),
            marker,
            ImageMetadata {
                width: 1,
                height: 1,
            },
        )
    }
}

/// Declarations prepended to every Shadertoy shader.
const SHADERTOY_PRELUDE: &str = "\
uniform float3 iResolution;
uniform float iTime;
uniform float iTimeDelta;
uniform int iFrame;
uniform float4 iMouse;
uniform float4 iDate;
";

/// Entry point appended to every Shadertoy shader. `SkSL` coordinates start at
/// the top-left, Shadertoy's `fragCoord` at the bottom-left.
const SHADERTOY_MAIN: &str = "
half4 main(float2 fframesCoord) {
    float4 fframesColor = float4(0.0, 0.0, 0.0, 1.0);
    mainImage(fframesColor, float2(fframesCoord.x, iResolution.y - fframesCoord.y));
    return half4(half3(clamp(fframesColor.rgb, 0.0, 1.0)), 1.0);
}
";

/// Translates Shadertoy GLSL to `SkSL` as text. `SkSL` has no preprocessor, so
/// this drops `precision` statements and expands object-like `#define`s.
fn shadertoy_to_sksl(source: &str) -> String {
    let mut defines: Vec<(String, String)> = Vec::new();
    let mut body = String::with_capacity(source.len());

    for line in source.lines() {
        let trimmed = line.trim_start();

        if let Some(define) = trimmed.strip_prefix("#define") {
            let define = define.trim();
            let name_end = define
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(define.len());
            let (name, value) = define.split_at(name_end);
            // Function-like macros are left in place so SkSL reports them
            // with a line number instead of being silently mistranslated.
            if !name.is_empty() && !value.starts_with('(') {
                let value = value.split("//").next().unwrap_or("").trim();
                defines.push((name.to_owned(), expand_defines(value, &defines)));
                body.push('\n');
                continue;
            }
        }

        if trimmed.starts_with("precision ") {
            body.push('\n');
            continue;
        }

        body.push_str(&expand_defines(line, &defines));
        body.push('\n');
    }

    format!("{SHADERTOY_PRELUDE}{body}{SHADERTOY_MAIN}")
}

/// Replaces whole identifiers matching a define name with its value.
fn expand_defines(line: &str, defines: &[(String, String)]) -> String {
    if defines.is_empty() {
        return line.to_owned();
    }

    let mut out = String::with_capacity(line.len());
    let mut chars = line.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if c.is_ascii_alphabetic() || c == '_' {
            let mut end = start + c.len_utf8();
            while let Some(&(i, next)) = chars.peek() {
                if next.is_ascii_alphanumeric() || next == '_' {
                    end = i + next.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            let ident = &line[start..end];
            match defines.iter().rev().find(|(name, _)| name == ident) {
                Some((_, value)) => out.push_str(value),
                None => out.push_str(ident),
            }
        } else if c.is_ascii_digit() {
            // Numbers like `1e5` or `0x1F` must not have their suffix expanded.
            out.push(c);
            while let Some(&(_, next)) = chars.peek() {
                if next.is_ascii_alphanumeric() || next == '_' || next == '.' {
                    out.push(next);
                    chars.next();
                } else {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shadertoy_expands_object_like_defines() {
        let sksl = shadertoy_to_sksl(
            "#define PI 3.14159\n#define TAU (2.0 * PI) // full turn\nprecision highp float;\nfloat a = TAU * PI2 + PI;",
        );

        assert!(sksl.contains("float a = (2.0 * 3.14159) * PI2 + 3.14159;"));
        assert!(!sksl.contains("#define"));
        assert!(!sksl.contains("precision"));
        assert!(sksl.contains("mainImage(fframesColor"));
    }

    #[test]
    fn shadertoy_keeps_function_like_macros() {
        let sksl = shadertoy_to_sksl("#define SQ(x) ((x)*(x))\nfloat b = SQ(2.0);");
        assert!(sksl.contains("#define SQ(x)"));
    }

    #[test]
    fn shadertoy_does_not_touch_number_suffixes() {
        let sksl = shadertoy_to_sksl("#define e 2.0\nfloat c = 1e5 + e;");
        assert!(sksl.contains("float c = 1e5 + 2.0;"));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn markers_resolve_only_while_the_image_lives() {
        let shader = Shader::sksl("half4 main(float2 p) { return half4(1); }");
        let frame = Frame::new(12, 12, 30);
        let image = shader.draw(&frame, ShaderUniforms::new().float("uX", 2.0));

        let href = image.href();
        let draw = resolve_shader_draw(&href).expect("marker resolves");
        assert_eq!(draw.shader.id(), shader.id());
        assert_eq!(draw.frame, 12);
        assert!((draw.time - 0.4).abs() < 1e-6);

        let unrelated = Arc::new(usvgr::PreloadedImageData::new("x".into(), 1, 1, &[0; 4]));
        assert!(resolve_shader_draw(&unrelated).is_none());

        let weak = Arc::downgrade(&href);
        drop(href);
        drop(image);
        assert!(weak.upgrade().is_none());
    }
}
