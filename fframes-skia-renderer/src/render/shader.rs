use std::collections::HashSet;

use fframes::usvgr::ahash::AHashMap;
use fframes::{ShaderDraw, ShaderFilter, ShaderTileMode, ShaderUniformValue, usvgr};
use skia_safe::runtime_effect::{ChildPtr, ChildType, uniform};
use skia_safe::{Canvas, Data, FilterMode, Paint, Rect, RuntimeEffect, TileMode};

use super::RenderCache;

/// Compile a shader to a Skia runtime effect.
///
/// The renderer does this lazily on first draw and only logs failures, so
/// call it from a test to catch `SkSL` errors before rendering a video:
///
/// ```rust
/// let shader = fframes::Shader::shadertoy(include_str!("tunnel.glsl"));
/// fframes_skia_renderer::render::compile_shader(&shader).unwrap();
/// ```
pub fn compile_shader(shader: &fframes::Shader) -> Result<RuntimeEffect, String> {
    RuntimeEffect::make_for_shader(shader.sksl_source(), None)
}

/// Compiled programs and "already reported" warnings, per renderer thread.
#[derive(Default)]
pub(super) struct ShaderCache {
    /// `Shader::id` → compiled effect, or `None` when compilation failed
    /// (the error was logged and the layer is skipped from then on).
    effects: AHashMap<u64, Option<RuntimeEffect>>,
    warned: HashSet<(u64, String)>,
}

impl ShaderCache {
    fn effect(&mut self, shader: &fframes::Shader) -> Option<RuntimeEffect> {
        self.effects
            .entry(shader.id())
            .or_insert_with(|| {
                compile_shader(shader)
                    .map_err(|err| {
                        fframes::log::error!("failed to compile shader #{}:\n{err}", shader.id());
                    })
                    .ok()
            })
            .clone()
    }

    fn warn_once(&mut self, shader: &fframes::Shader, message: String) {
        if self.warned.insert((shader.id(), message.clone())) {
            fframes::log::warn!("shader #{}: {message}", shader.id());
        }
    }
}

/// Fill the `<image>` element rect with the shader.
pub(super) fn render_shader(
    draw: &ShaderDraw,
    view_box: usvgr::ViewBox,
    canvas: &Canvas,
    cache: &mut RenderCache,
) {
    let rect = view_box.rect;
    let (width, height) = (rect.width(), rect.height());

    let Some(effect) = cache.shaders.effect(&draw.shader) else {
        return;
    };

    let uniforms = pack_uniforms(&effect, draw, width, height, cache);

    canvas.save();
    // Shader coordinates start at the element's top-left corner, in the
    // element's own units, so `iResolution` and `coord` agree at any scale.
    canvas.translate((rect.x(), rect.y()));

    let Some(children) = bind_children(&effect, draw, canvas, cache) else {
        canvas.restore();
        return;
    };

    let Some(shader) = effect.make_shader(Data::new_copy(&uniforms), &children, None) else {
        cache
            .shaders
            .warn_once(&draw.shader, "Skia refused to build the shader".into());
        canvas.restore();
        return;
    };

    let mut paint = Paint::default();
    paint.set_shader(shader);
    paint.set_anti_alias(true);
    canvas.draw_rect(Rect::from_wh(width, height), &paint);
    canvas.restore();
}

/// Returns whether the caller supplied any in-bounds element.
fn pack_float_array(
    data: &mut [u8],
    draw: &ShaderDraw,
    name: &str,
    cache: &mut RenderCache,
) -> bool {
    // Skia packs both float and half scalar uniforms as adjacent f32s.
    let (slots, _) = data.as_chunks_mut::<4>();
    let mut assigned = false;
    for (index, value) in draw.array_elements(name) {
        let Some(slot) = slots.get_mut(index) else {
            continue;
        };
        assigned = true;
        *slot = match value {
            ShaderUniformValue::Float(v) => v.to_ne_bytes(),
            ShaderUniformValue::Int(v) => (*v as f32).to_ne_bytes(),
            _ => {
                cache.shaders.warn_once(
                    &draw.shader,
                    format!("uniform `{name}[{index}]` expects a float"),
                );
                continue;
            }
        };
    }
    assigned
}

fn pack_uniforms(
    effect: &RuntimeEffect,
    draw: &ShaderDraw,
    width: f32,
    height: f32,
    cache: &mut RenderCache,
) -> Vec<u8> {
    let mut data = vec![0u8; effect.uniform_size()];

    for declared in effect.uniforms() {
        let name = declared.name();
        let value = match name {
            "iResolution" => Some(ShaderUniformValue::Float3([width, height, 1.0])),
            "iTime" => Some(ShaderUniformValue::Float(draw.time)),
            "iTimeDelta" => Some(ShaderUniformValue::Float(draw.time_delta)),
            "iFrame" => Some(ShaderUniformValue::Int(draw.frame as i32)),
            _ if declared.ty() == uniform::Type::Float && declared.count() > 1 => {
                let offset = declared.offset();
                let slots = &mut data[offset..offset + declared.size_in_bytes()];
                if pack_float_array(slots, draw, name, cache) {
                    continue;
                }
                None
            }
            _ => draw
                .uniforms
                .iter()
                .rev()
                .find(|(user_name, _)| user_name == name)
                .map(|(_, value)| value.clone()),
        };

        let Some(value) = value else {
            if name == "iChannelResolution"
                && declared.ty() == uniform::Type::Float3
                && declared.count() == 4
            {
                let offset = declared.offset();
                let bytes = f32_bytes(&channel_resolutions(draw));
                data[offset..offset + bytes.len()].copy_from_slice(&bytes);
                continue;
            }
            // Unset uniforms stay zero, which is what Shadertoy's
            // `iMouse`/`iDate` expect. Only report user-declared ones.
            if !matches!(name, "iMouse" | "iDate") {
                cache
                    .shaders
                    .warn_once(&draw.shader, format!("uniform `{name}` is not set"));
            }
            continue;
        };

        let bytes: Vec<u8> = match (declared.ty(), &value) {
            (uniform::Type::Float, ShaderUniformValue::Float(v)) => v.to_ne_bytes().to_vec(),
            (uniform::Type::Float2, ShaderUniformValue::Float2(v)) => f32_bytes(v),
            (uniform::Type::Float3, ShaderUniformValue::Float3(v)) => f32_bytes(v),
            (uniform::Type::Float4, ShaderUniformValue::Float4(v)) => f32_bytes(v),
            (uniform::Type::Int, ShaderUniformValue::Int(v)) => v.to_ne_bytes().to_vec(),
            // An `int` built-in declared as `float` (common in pasted code).
            (uniform::Type::Float, ShaderUniformValue::Int(v)) => {
                (*v as f32).to_ne_bytes().to_vec()
            }
            (ty, value) => {
                cache.shaders.warn_once(
                    &draw.shader,
                    format!("uniform `{name}` is declared as {ty:?} but got {value:?}"),
                );
                continue;
            }
        };

        let offset = declared.offset();
        if let Some(slot) = data.get_mut(offset..offset + bytes.len()) {
            slot.copy_from_slice(&bytes);
        }
    }

    data
}

fn f32_bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_ne_bytes()).collect()
}

/// `(width, height, 1)` in source pixels for each image bound to `iChannel0` to `iChannel3`.
fn channel_resolutions(draw: &ShaderDraw) -> [f32; 12] {
    const CHANNELS: [&str; 4] = ["iChannel0", "iChannel1", "iChannel2", "iChannel3"];
    let mut sizes = [0.0; 12];
    for (name, value) in &draw.uniforms {
        let ShaderUniformValue::Image(image) = value else {
            continue;
        };
        let Some(i) = CHANNELS.iter().position(|channel| channel == name) else {
            continue;
        };
        let size = (image.width, image.height);
        // the image that stands for a shared texture is one pixel
        #[cfg(any(feature = "wgpu", feature = "metal-wgpu"))]
        let size = fframes::resolve_wgpu_layer(image).map_or(size, |layer| {
            (layer.texture().width(), layer.texture().height())
        });
        sizes[i * 3..i * 3 + 3].copy_from_slice(&[size.0 as f32, size.1 as f32, 1.0]);
    }
    sizes
}

/// Name of the `uniform shader` child that receives what is already painted under the
/// element (a backdrop), in the element's own coordinates, so a shader can refract or
/// otherwise process the content beneath it. Only available when drawing straight onto a
/// surface; inside a recorded picture or an isolated layer it falls back to transparent.
pub const BACKDROP_CHILD: &str = "uBackdrop";

/// What is already painted under the element, as a shader in the element's local
/// coordinates: a snapshot of the surface mapped through the inverse of the current
/// local-to-device matrix.
fn backdrop_shader(canvas: &Canvas) -> Option<skia_safe::Shader> {
    // SAFETY: the surface handle is only used to take an immutable snapshot and is dropped
    // before the canvas draws again; the canvas stays the sole writer.
    let mut surface = unsafe { canvas.surface() }?;
    let image = surface.image_snapshot();
    let device_to_local = canvas.local_to_device_as_3x3().invert()?;
    image.to_shader(
        (skia_safe::TileMode::Clamp, skia_safe::TileMode::Clamp),
        skia_safe::SamplingOptions::new(skia_safe::FilterMode::Linear, skia_safe::MipmapMode::None),
        Some(&device_to_local),
    )
}

fn sample_image(
    image: &skia_safe::Image,
    sampler: fframes::ShaderSampler,
) -> Option<skia_safe::Shader> {
    let tile_mode = |mode| match mode {
        ShaderTileMode::Clamp => TileMode::Clamp,
        ShaderTileMode::Repeat => TileMode::Repeat,
        ShaderTileMode::Mirror => TileMode::Mirror,
        ShaderTileMode::Decal => TileMode::Decal,
    };
    let filter = match sampler.filter {
        ShaderFilter::Linear => FilterMode::Linear,
        ShaderFilter::Nearest => FilterMode::Nearest,
    };
    image.to_shader(
        (tile_mode(sampler.tile_x), tile_mode(sampler.tile_y)),
        skia_safe::SamplingOptions::from(filter),
        None,
    )
}

/// Every `uniform shader` child must be bound; missing images are bound to a
/// transparent shader so the rest of the program still runs. A child named
/// [`BACKDROP_CHILD`] with no image bound receives the backdrop.
fn bind_children(
    effect: &RuntimeEffect,
    draw: &ShaderDraw,
    canvas: &Canvas,
    cache: &mut RenderCache,
) -> Option<Vec<ChildPtr>> {
    let mut children = Vec::with_capacity(effect.children().len());

    for child in effect.children() {
        if child.ty() != ChildType::Shader {
            cache.shaders.warn_once(
                &draw.shader,
                format!(
                    "child `{}`: only `uniform shader` children are supported",
                    child.name()
                ),
            );
            return None;
        }

        let pixels = draw
            .uniforms
            .iter()
            .rev()
            .find_map(|(name, value)| match value {
                ShaderUniformValue::Image(pixels) if name == child.name() => Some(pixels),
                _ => None,
            });

        // a decoded video frame that stayed on the GPU is bound by its pixels
        let downloaded = match pixels.and_then(fframes::media::resolve_gpu_video_frame) {
            Some(video) => Some(cache.video_pixels(video.pixels())?),
            None => None,
        };
        let image_shader = downloaded.as_ref().or(pixels).and_then(|pixels| {
            let sampler = draw.shader.sampler(child.name());
            #[cfg(any(feature = "wgpu", feature = "metal-wgpu"))]
            if let Some(layer) = fframes::resolve_wgpu_layer(pixels) {
                let texture = super::wgpu_layer::image(&layer, canvas, cache.shared_gpu);
                return if let Some(texture) = texture {
                    sample_image(&texture, sampler)
                } else {
                    sample_image(cache.image(&layer.pixels()?)?.image(), sampler)
                };
            }
            sample_image(cache.image(pixels)?.image(), sampler)
        });

        let image_shader = image_shader.or_else(|| {
            if pixels.is_none() && child.name() == BACKDROP_CHILD && !cache.in_saved_layer {
                let backdrop = backdrop_shader(canvas);
                if backdrop.is_none() {
                    cache.shaders.warn_once(
                        &draw.shader,
                        format!(
                            "child `{}`: no surface to snapshot here, bound transparent",
                            child.name()
                        ),
                    );
                }
                backdrop
            } else {
                None
            }
        });

        let shader = image_shader.unwrap_or_else(|| {
            if child.name() != BACKDROP_CHILD {
                cache.shaders.warn_once(
                    &draw.shader,
                    format!("child `{}` has no image bound", child.name()),
                );
            }
            skia_safe::shaders::color(skia_safe::Color::TRANSPARENT)
        });

        children.push(ChildPtr::Shader(shader));
    }

    Some(children)
}
