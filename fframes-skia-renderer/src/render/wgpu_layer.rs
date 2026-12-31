//! Textures of `fframes::wgpu_layer`s, sampled in place.
//!
//! Skia borrows the texture in the sampled layout that wgpu left it in
//! (`fframes::finish_wgpu_layer`), so Skia records no barrier. The transition at the end of
//! the layer's submission orders the layer before every later submission on the queue.

#[cfg(feature = "wgpu")]
use ash::vk::{self, Handle};
use skia_safe::gpu::{self, SurfaceOrigin};
use skia_safe::{AlphaType, Canvas, ColorType, Data, Image, ImageInfo, images};

/// The layer's texture as an image of the canvas's GPU context. `None` when the canvas
/// records a picture, or does not draw on the layer's device (`shared_gpu` is the device
/// of the context). Read the pixels back then.
pub(super) fn image(
    layer: &fframes::WgpuLayer,
    canvas: &Canvas,
    shared_gpu: Option<u64>,
) -> Option<Image> {
    if shared_gpu != Some(layer.gpu_id()) {
        return None;
    }
    let mut context = canvas.recording_context()?;
    let backend_texture = backend_texture(layer.texture(), TextureUse::Sample)?;
    gpu::images::borrow_texture_from(
        &mut context,
        &backend_texture,
        SurfaceOrigin::TopLeft,
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    )
}

/// The draw's image uniform keeps the layer marker alive through submission.
/// Borrow the texture on its device. A recorded picture can outlive the marker,
/// so give Skia its own copy on fallback instead of caching transient readbacks.
pub(super) fn shader_input(
    layer: &fframes::WgpuLayer,
    canvas: &Canvas,
    shared_gpu: Option<u64>,
) -> Option<Image> {
    if let Some(image) = image(layer, canvas, shared_gpu) {
        return Some(image);
    }
    let pixels = layer.pixels()?;
    let info = ImageInfo::new(
        (pixels.width as i32, pixels.height as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    images::raster_from_data(&info, Data::new_copy(&pixels.data), info.min_row_bytes())
}

/// Average 2x2 texels into the first reduced level. Skia owns this smaller
/// mipmapped surface. Sampling the borrowed image keeps it in the shader-read
/// layout that wgpu expects on Vulkan when it reuses the texture.
pub(super) fn half_size(image: &Image, canvas: &Canvas) -> Option<Image> {
    let mut context = canvas.recording_context()?;
    let width = (image.width() + 1) / 2;
    let height = (image.height() + 1) / 2;
    let mut surface = gpu::surfaces::render_target(
        &mut context,
        gpu::Budgeted::Yes,
        &image.image_info().with_dimensions((width, height)),
        None,
        SurfaceOrigin::TopLeft,
        None,
        true,
        None,
    )?;
    let mut paint = skia_safe::Paint::default();
    paint.set_blend_mode(skia_safe::BlendMode::Src);
    surface.canvas().draw_image_rect_with_sampling_options(
        image,
        None,
        skia_safe::Rect::from_wh(width as f32, height as f32),
        skia_safe::SamplingOptions::from(skia_safe::FilterMode::Linear),
        &paint,
    );
    Some(surface.image_snapshot())
}

pub(crate) enum TextureUse {
    Sample,
    Render,
}

/// Borrows a texture on the backend's device. Vulkan needs its current image
/// layout. Metal tracks dependencies on the shared queue automatically.
pub(crate) fn backend_texture(
    texture: &wgpu::Texture,
    usage: TextureUse,
) -> Option<gpu::BackendTexture> {
    #[cfg(feature = "metal-wgpu")]
    if let Some(hal) = unsafe { texture.as_hal::<wgpu::hal::api::Metal>() } {
        // SAFETY: The HAL guard holds the MTLTexture while TextureInfo retains it.
        // The caller keeps the wgpu layer alive at least through submission.
        let raw = std::ptr::from_ref(hal.raw_handle()).cast();
        return Some(unsafe {
            gpu::backend_textures::make_mtl(
                (texture.width() as i32, texture.height() as i32),
                gpu::Mipmapped::No,
                &gpu::mtl::TextureInfo::new(raw),
                "fframes wgpu texture",
            )
        });
    }
    #[cfg(feature = "wgpu")]
    {
        vulkan_texture(texture, usage)
    }
    #[cfg(not(feature = "wgpu"))]
    {
        let _ = usage;
        None
    }
}

#[cfg(feature = "wgpu")]
fn vulkan_texture(texture: &wgpu::Texture, usage: TextureUse) -> Option<gpu::BackendTexture> {
    use gpu::vk::ImageLayout;
    let layout = match usage {
        TextureUse::Sample => ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        TextureUse::Render => ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
    };
    let raw = {
        let hal = unsafe { texture.as_hal::<wgpu::hal::api::Vulkan>() }?;
        unsafe { hal.raw_handle() }
    };
    let mut info = unsafe {
        gpu::vk::ImageInfo::new(
            raw.as_raw() as _,
            gpu::vk::Alloc::default(),
            gpu::vk::ImageTiling::OPTIMAL,
            layout,
            gpu::vk::Format::R8G8B8A8_UNORM,
            1,
            None,
            None,
            gpu::Protected::No,
            None,
        )
    };
    info.image_usage_flags = usage_flags(texture.usage()).as_raw();
    info.sample_count = 1;
    Some(unsafe {
        gpu::ganesh::vk::backend_textures::make_vk(
            (texture.width() as i32, texture.height() as i32),
            &info,
            "fframes wgpu texture",
        )
    })
}

#[cfg(feature = "wgpu")]
fn usage_flags(usage: wgpu::TextureUsages) -> vk::ImageUsageFlags {
    let mut flags = vk::ImageUsageFlags::empty();
    for (from, to) in [
        (
            wgpu::TextureUsages::COPY_SRC,
            vk::ImageUsageFlags::TRANSFER_SRC,
        ),
        (
            wgpu::TextureUsages::COPY_DST,
            vk::ImageUsageFlags::TRANSFER_DST,
        ),
        (
            wgpu::TextureUsages::TEXTURE_BINDING,
            vk::ImageUsageFlags::SAMPLED,
        ),
        (
            wgpu::TextureUsages::STORAGE_BINDING,
            vk::ImageUsageFlags::STORAGE,
        ),
        (
            wgpu::TextureUsages::RENDER_ATTACHMENT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT,
        ),
    ] {
        if usage.contains(from) {
            flags |= to;
        }
    }
    flags
}
