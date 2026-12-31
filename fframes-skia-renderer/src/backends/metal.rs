use super::SkiaBackend;
use crate::skia_backend::{SkiaFFramesRenderer, SkiaPipelineConfig};
use fframes::{FFramesRendererError, FFramesRendererResult};
use foreign_types_shared::ForeignType;
pub use metal_rs;
use metal_rs::Device;
use metal_rs::objc::{Message, runtime::Sel};
use skia_safe::gpu::DirectContext;
use skia_safe::gpu::ganesh::context_options::{Enable, ShaderCacheStrategy};
use skia_safe::{
    ColorType,
    gpu::{SurfaceOrigin, backend_render_targets, mtl},
};
use skia_safe::{Surface, gpu};

#[allow(dead_code)]
pub struct SkiaMetalCtx {
    device: metal_rs::Device,
    command_queue: metal_rs::CommandQueue,
    width: usize,
    height: usize,
    backend: mtl::BackendContext,
    #[cfg(feature = "metal-wgpu")]
    shared_gpu: Option<fframes::SharedGpu>,
}

unsafe impl Send for SkiaMetalCtx {}
unsafe impl Sync for SkiaMetalCtx {}

impl SkiaMetalCtx {
    pub fn new(width: usize, height: usize) -> FFramesRendererResult<Self> {
        #[cfg(feature = "metal-wgpu")]
        if let Some((gpu, queue)) = pollster::block_on(shared_metal_queue()) {
            let mut ctx = Self::new_with_device(queue.device().to_owned(), queue, width, height)?;
            fframes::register_shared_gpu(&gpu);
            ctx.shared_gpu = Some(gpu);
            return Ok(ctx);
        }

        let device = Device::system_default().ok_or_else(|| {
            FFramesRendererError::Skia("Failed to create Metal device".to_string())
        })?;
        let command_queue = device.new_command_queue();

        Self::new_with_device(device, command_queue, width, height)
    }

    pub fn new_with_device(
        device: Device,
        command_queue: metal_rs::CommandQueue,
        width: usize,
        height: usize,
    ) -> FFramesRendererResult<Self> {
        let backend = unsafe {
            mtl::BackendContext::new(
                device.as_ptr() as mtl::Handle,
                command_queue.as_ptr() as mtl::Handle,
            )
        };

        Ok(SkiaMetalCtx {
            device,
            command_queue,
            width,
            height,
            backend,
            #[cfg(feature = "metal-wgpu")]
            shared_gpu: None,
        })
    }

    /// The wgpu device on the same Metal queue. Caller-supplied queues and devices
    /// that wgpu cannot open keep the ordinary pixel readback path.
    #[cfg(feature = "metal-wgpu")]
    pub fn shared_gpu(&self) -> Option<&fframes::SharedGpu> {
        self.shared_gpu.as_ref()
    }

    /// Create skia context for the existing texture, make sure
    /// that the texture should be living longer than this context
    pub fn new_from_existing_texture(
        device_ptr: *mut std::ffi::c_void,
        command_queue_ptr: *mut std::ffi::c_void,
        texture_ptr: *mut std::ffi::c_void,
        color_type: ColorType,
        width: usize,
        height: usize,
    ) -> FFramesRendererResult<(Self, Surface, DirectContext)> {
        let device = unsafe { metal_rs::Device::from_ptr(device_ptr.cast()) };
        let command_queue = unsafe { metal_rs::CommandQueue::from_ptr(command_queue_ptr.cast()) };
        let texture = unsafe { metal_rs::Texture::from_ptr(texture_ptr.cast()) };
        let texture_info = unsafe { mtl::TextureInfo::new(texture.as_ptr() as mtl::Handle) };

        let backend = unsafe {
            mtl::BackendContext::new(
                device.as_ptr() as mtl::Handle,
                command_queue.as_ptr() as mtl::Handle,
            )
        };

        let mut gpu_context =
            gpu::direct_contexts::make_metal(&backend, Some(&gpu_context_options())).unwrap();
        let ctx = Self::new_with_device(device, command_queue, width, height)?;
        let surface = {
            let backend_render_target =
                backend_render_targets::make_mtl((width as i32, height as i32), &texture_info);

            gpu::surfaces::wrap_backend_render_target(
                &mut gpu_context,
                &backend_render_target,
                SurfaceOrigin::TopLeft,
                color_type,
                None,
                None,
            )
            .ok_or_else(|| {
                FFramesRendererError::Skia("Failed to wrap backend render target".to_string())
            })
        }?;

        Ok((ctx, surface, gpu_context))
    }
}

/// Metal tracks texture hazards across command buffers submitted to the same
/// queue. Use wgpu's queue for Skia too so sampling and reuse are ordered.
#[cfg(feature = "metal-wgpu")]
async fn shared_metal_queue() -> Option<(fframes::SharedGpu, metal_rs::CommandQueue)> {
    use foreign_types_shared::ForeignTypeRef;

    let mut opts = wgpu::InstanceDescriptor::new_without_display_handle();
    opts.backends = wgpu::Backends::METAL;
    let instance = wgpu::Instance::new(opts);
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .ok()?;
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor::default())
        .await
        .ok()?;
    let metal_queue = {
        // SAFETY: The HAL guard keeps the MTLCommandQueue alive. to_owned
        // retains it before the guard is released, without taking wgpu's ref.
        let hal = unsafe { queue.as_hal::<wgpu::hal::api::Metal>() }?;
        let ptr = std::ptr::from_ref(hal.as_raw()).cast_mut().cast();
        unsafe { metal_rs::CommandQueueRef::from_ptr(ptr) }.to_owned()
    };
    let shared = fframes::SharedGpu::new(device, queue, std::sync::Arc::default());
    Some((shared, metal_queue))
}

#[cfg(feature = "metal-wgpu")]
impl Drop for SkiaMetalCtx {
    fn drop(&mut self) {
        if let Some(gpu) = &self.shared_gpu {
            fframes::release_wgpu_layers(gpu);
        }
    }
}

/// Skia GPU context settings, the same as the Vulkan backend uses.
fn gpu_context_options() -> gpu::ContextOptions {
    let mut gpu_context_opts = gpu::ContextOptions::new();

    // Cache configuration
    gpu_context_opts.glyph_cache_texture_maximum_bytes = 64 * 1024 * 1024; // 64MB
    gpu_context_opts.allow_multiple_glyph_cache_textures = Enable::Yes;
    gpu_context_opts.buffer_map_threshold = 4096;
    gpu_context_opts.minimum_staging_buffer_size = 1_048_576;

    // Path rendering optimizations
    gpu_context_opts.allow_path_mask_caching = true;
    gpu_context_opts.disable_distance_field_paths = false;
    gpu_context_opts.disable_coverage_counting_paths = true;

    // Shader configuration
    gpu_context_opts.runtime_program_cache_size = 256;
    gpu_context_opts.shader_cache_strategy = ShaderCacheStrategy::BackendBinary;
    gpu_context_opts.reduced_shader_variations = false;

    // Batch processing
    gpu_context_opts.reduce_ops_task_splitting = Enable::Yes;

    gpu_context_opts
}

impl SkiaMetalCtx {
    /// A new Skia context on the device. It submits to [`Self::command_queue`].
    pub fn create_context(&self) -> FFramesRendererResult<DirectContext> {
        gpu::direct_contexts::make_metal(&self.backend, Some(&gpu_context_options()))
            .ok_or_else(|| FFramesRendererError::Skia("Failed to create GPU context".to_string()))
    }

    pub fn device(&self) -> &metal_rs::DeviceRef {
        &self.device
    }

    /// The queue the Skia contexts of this backend submit to.
    pub fn command_queue(&self) -> &metal_rs::CommandQueueRef {
        &self.command_queue
    }

    /// The `id<MTLDevice>` of the context.
    #[cfg(target_os = "macos")]
    pub(crate) fn device_ptr(&self) -> *mut std::ffi::c_void {
        self.device.as_ptr().cast()
    }

    pub(crate) fn surface_context(
        &self,
        width: i32,
        height: i32,
        readback: bool,
    ) -> FFramesRendererResult<crate::SkiaContext> {
        let mut gpu = self.create_context()?;
        if readback
            && let Some(desc) = linear_descriptor(self.device(), &gpu, width, height)
            && let Some(reader) = LinearReader::new(self.device(), &desc)
            && let Some(surface) = wrap_buffer(&mut gpu, &desc, &reader.buffer)
        {
            return Ok(crate::SkiaContext {
                surface,
                gpu: Some(gpu),
                queue_lock: None,
                reader: Some(Box::new(reader)),
            });
        }
        // The plane shader can sample a Skia-owned target in place.
        let surface = gpu::surfaces::render_target(
            &mut gpu,
            gpu::Budgeted::Yes,
            &skia_safe::ImageInfo::new(
                (width, height),
                ColorType::RGBA8888,
                skia_safe::AlphaType::Premul,
                None,
            ),
            None,
            SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )
        .ok_or_else(|| FFramesRendererError::Skia("Failed to create Metal render target".into()))?;
        Ok(crate::SkiaContext {
            surface,
            gpu: Some(gpu),
            queue_lock: None,
            reader: None,
        })
    }
}

impl SkiaBackend for SkiaMetalCtx {
    fn metal_backend(&self) -> Option<&Self> {
        Some(self)
    }

    #[cfg(feature = "metal-wgpu")]
    fn shared_gpu(&self) -> Option<&fframes::SharedGpu> {
        self.shared_gpu.as_ref()
    }

    #[cfg(target_os = "macos")]
    fn negotiate_hardware_frames(
        &self,
        encoder: &fframes::VideoEncoderInfo<'_>,
    ) -> Option<fframes::EncoderInput> {
        crate::frame_export::videotoolbox::negotiate(self, encoder)
    }

    #[cfg(target_os = "macos")]
    fn hardware_frame_target(
        &self,
        input: &fframes::EncoderInput,
        width: i32,
        height: i32,
    ) -> FFramesRendererResult<(DirectContext, Box<dyn crate::HardwareFrameTarget>)> {
        let (gpu, target) = crate::frame_export::videotoolbox::VideoToolboxFrameTarget::new(
            self, input, width, height,
        )?;
        Ok((gpu, Box::new(target)))
    }

    fn create_offscreen_context(
        &self,
    ) -> FFramesRendererResult<(Option<DirectContext>, Option<super::QueueLock>)> {
        Ok((Some(self.create_context()?), None))
    }

    fn create_skia_surface(&self) -> FFramesRendererResult<(Surface, Option<DirectContext>)> {
        let context = self.surface_context(self.width as i32, self.height as i32, false)?;
        Ok((context.surface, context.gpu))
    }
}

/// An RGBA render target backed by a CPU-visible buffer. Only the stride
/// is rounded up. Padding the texture itself would change clipping and fit.
pub(crate) struct LinearTexture {
    desc: metal_rs::TextureDescriptor,
    pub(crate) row_bytes: u64,
}

pub(crate) fn linear_descriptor(
    device: &metal_rs::DeviceRef,
    gpu: &DirectContext,
    width: i32,
    height: i32,
) -> Option<LinearTexture> {
    let rgba = metal_rs::MTLPixelFormat::RGBA8Unorm;
    if !device.supports_family(metal_rs::MTLGPUFamily::Apple7)
        || !device.has_unified_memory()
        || width.min(height) <= 0
        || width.max(height) > gpu.max_render_target_size()
    {
        return None;
    }
    let alignment = device.minimum_linear_texture_alignment_for_pixel_format(rgba);
    let row_bytes = (width as u64 * 4).checked_next_multiple_of(alignment)?;
    let desc = metal_rs::TextureDescriptor::new();
    desc.set_pixel_format(rgba);
    desc.set_width(width as u64);
    desc.set_height(height as u64);
    desc.set_usage(metal_rs::MTLTextureUsage::RenderTarget);
    desc.set_storage_mode(metal_rs::MTLStorageMode::Shared);
    Some(LinearTexture { desc, row_bytes })
}

pub(crate) fn shared_buffer(device: &metal_rs::DeviceRef, size: u64) -> Option<metal_rs::Buffer> {
    if size > device.max_buffer_length() {
        return None;
    }
    // SAFETY: The new* methods return an owned reference or nil on allocation
    // failure. Check for nil before constructing the non-null Rust wrapper.
    unsafe {
        let raw: *mut metal_rs::MTLBuffer = device
            .send_message(
                Sel::register("newBufferWithLength:options:"),
                (size, metal_rs::MTLResourceOptions::StorageModeShared.bits()),
            )
            .ok()?;
        (!raw.is_null()).then(|| metal_rs::Buffer::from_ptr(raw))
    }
}

pub(crate) fn wrap_buffer(
    gpu: &mut DirectContext,
    layout: &LinearTexture,
    buffer: &metal_rs::BufferRef,
) -> Option<Surface> {
    let desc: &metal_rs::TextureDescriptorRef = &layout.desc;
    if buffer.length() < layout.row_bytes * desc.height() {
        return None;
    }
    // SAFETY: linear_descriptor checked the alignment. TextureInfo retains
    // the owned Metal texture before its local reference is dropped.
    let info = unsafe {
        let raw: *mut metal_rs::MTLTexture = buffer
            .send_message(
                Sel::register("newTextureWithDescriptor:offset:bytesPerRow:"),
                (desc, 0u64, layout.row_bytes),
            )
            .ok()?;
        if raw.is_null() {
            return None;
        }
        let texture = metal_rs::Texture::from_ptr(raw);
        mtl::TextureInfo::new(texture.as_ptr().cast())
    };
    let target =
        backend_render_targets::make_mtl((desc.width() as i32, desc.height() as i32), &info);
    gpu::surfaces::wrap_backend_render_target(
        gpu,
        &target,
        SurfaceOrigin::TopLeft,
        ColorType::RGBA8888,
        None,
        None,
    )
}

struct LinearReader {
    buffer: metal_rs::Buffer,
    row_bytes: usize,
}

impl LinearReader {
    fn new(device: &metal_rs::DeviceRef, layout: &LinearTexture) -> Option<Self> {
        let height = layout.desc.height();
        let buffer = shared_buffer(device, layout.row_bytes.checked_mul(height)?)?;
        let row_bytes = layout.row_bytes as usize;
        let active = layout.desc.width() as usize * 4;
        if active < row_bytes {
            // Canvas clears cover only the active pixels. Initialize the gaps
            // once before lending the whole mapping as a byte slice.
            let bytes = buffer.contents().cast::<u8>();
            for y in 0..height as usize {
                // SAFETY: The new shared buffer has height rows of row_bytes
                // bytes and has not been wrapped as a texture yet.
                unsafe {
                    bytes
                        .add(y * row_bytes + active)
                        .write_bytes(0, row_bytes - active);
                };
            }
        }
        Some(Self { buffer, row_bytes })
    }
}

impl crate::SurfaceReader for LinearReader {
    fn read_mapped<'a>(
        &'a mut self,
        gpu: &'a mut DirectContext,
        surface: &'a mut Surface,
    ) -> FFramesRendererResult<Option<crate::SurfacePixels<'a>>> {
        gpu.flush_surface(surface);
        if !gpu.submit(gpu::SyncCpu::Yes) {
            return Err(FFramesRendererError::Skia("Metal readback failed".into()));
        }
        // SAFETY: This buffer backs the private preview surface. Skia has
        // finished writing it and there are no other users.
        let bytes = unsafe {
            std::slice::from_raw_parts(self.buffer.contents().cast(), self.buffer.length() as usize)
        };
        Ok(Some(crate::SurfacePixels {
            bytes,
            row_bytes: self.row_bytes,
        }))
    }
}

impl<'a> SkiaFFramesRenderer<'a, SkiaMetalCtx> {
    #[cfg(feature = "metal")]
    /// Provides default implementation of metal based backend, which is possible to replicate
    /// manually with `new_gpu` method.
    pub fn new_metal(
        ctx: &'a SkiaMetalCtx,
        pipeline_config: SkiaPipelineConfig,
    ) -> FFramesRendererResult<Self> {
        Ok(Self::new(pipeline_config, ctx))
    }
}
