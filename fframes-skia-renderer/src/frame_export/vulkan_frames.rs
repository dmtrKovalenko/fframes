use super::planes::Channel;
use super::vulkan_copy::{CopyRing, SharedQueueLock, vulkan_error};
use super::vulkan_video::{VulkanVideoFrames, plane_formats_supported};
use crate::HardwareFrameTarget;
use crate::render::gpu_video::GpuVideoSource;
use crate::vulkan::SkiaVulkanCtx;
use ash::vk::{self, Handle};
use fframes::ffmpeg_sys_fframes::{
    AVHWFramesContext, AVPixelFormat, AVVkFrame, AVVulkanFramesContext,
};
use fframes::{
    AvBuffer, EncoderInput, FFramesRendererError, FFramesRendererResult, VideoEncoderInfo,
    VideoFrame, YuvMatrix,
};
use skia_safe::gpu::{self, DirectContext};
use skia_safe::runtime_effect::ChildPtr;
use skia_safe::{
    AlphaType, BlendMode, ColorType, FilterMode, ImageInfo, MipmapMode, Paint, RuntimeEffect,
    SamplingOptions, Surface, TileMode,
};
use std::sync::{Arc, Mutex, PoisonError};

/// Copies that may be in flight on the GPU before the rendering thread waits for the oldest.
const IN_FLIGHT_COPIES: usize = 4;

const PLANE_SHADER: &str = "
uniform shader frame;
// frame pixels per sample of the plane
uniform float2 subsampling;
uniform float4 firstWeights;
uniform float4 secondWeights;
uniform float2 offsets;

half4 main(float2 coord) {
    // The center of a subsampled sample is the corner between the frame pixels it covers,
    // where bilinear filtering returns their average.
    float4 color = float4(frame.eval(coord * subsampling));
    return half4(float4(
        dot(color, firstWeights) + offsets.x,
        dot(color, secondWeights) + offsets.y,
        0.0,
        1.0));
}
";

fn skia_error(message: &str) -> FFramesRendererError {
    FFramesRendererError::Skia(message.to_owned())
}

/// Offers NV12 Vulkan frames to encoders that take them, when the device is shared.
pub(crate) fn negotiate(
    backend: &SkiaVulkanCtx,
    encoder: &VideoEncoderInfo<'_>,
) -> Option<EncoderInput> {
    let device = backend.encoder_device()?;
    if !super::accepts_hardware_frames(encoder, AVPixelFormat::AV_PIX_FMT_VULKAN) {
        return None;
    }

    // libav adds the usage flags the encoder needs to the images of the pool.
    let input = EncoderInput::hardware_frames(
        device,
        AVPixelFormat::AV_PIX_FMT_VULKAN,
        AVPixelFormat::AV_PIX_FMT_NV12,
        (encoder.width, encoder.height),
        |_| {},
    )
    .ok()?
    .with_color_matrix(encoder.options.color_matrix);

    // Draw a frame the way the render will, so a device that can not do it is found out
    // before the render depends on it.
    let (gpu, target) =
        VulkanFrameTarget::new(backend, &input, encoder.width, encoder.height).ok()?;
    super::trial_frame(Box::new(target), gpu).ok()?;

    Some(input)
}

/// A plane of the converted frame: the surface the shader draws it into and the image
/// behind that surface.
struct Plane {
    surface: Surface,
    image: vk::Image,
    extent: vk::Extent3D,
    channels: (Channel, Option<Channel>),
    matrix: YuvMatrix,
    subsampling: f32,
}

impl Plane {
    fn new(
        gpu: &mut DirectContext,
        color_type: ColorType,
        (width, height): (i32, i32),
        channels: (Channel, Option<Channel>),
        matrix: YuvMatrix,
        subsampling: f32,
    ) -> FFramesRendererResult<Self> {
        let mut surface = gpu::surfaces::render_target(
            gpu,
            gpu::Budgeted::Yes,
            &ImageInfo::new((width, height), color_type, AlphaType::Premul, None),
            None,
            gpu::SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )
        .ok_or_else(|| skia_error("can not create a GPU surface for a plane of the frame"))?;

        let image = crate::backends::vulkan_readback::backing_image(&mut surface)
            .ok_or_else(|| skia_error("a plane surface has no Vulkan image"))?;

        Ok(Self {
            surface,
            image,
            extent: vk::Extent3D {
                width: width as u32,
                height: height as u32,
                depth: 1,
            },
            channels,
            matrix,
            subsampling,
        })
    }

    fn draw(
        &mut self,
        effect: &RuntimeEffect,
        frame: &skia_safe::Image,
    ) -> FFramesRendererResult<()> {
        let filter = if self.subsampling > 1. {
            FilterMode::Linear
        } else {
            FilterMode::Nearest
        };
        let frame = frame
            .to_shader(
                (TileMode::Clamp, TileMode::Clamp),
                SamplingOptions::new(filter, MipmapMode::None),
                None,
            )
            .ok_or_else(|| skia_error("can not sample the rendered frame"))?;

        let (first_weights, first_offset) = self.channels.0.weights(self.matrix);
        let (second_weights, second_offset) = self
            .channels
            .1
            .map_or(([0.; 4], 0.), |channel| channel.weights(self.matrix));
        let uniforms = super::pack_uniforms(
            effect,
            &[
                ("subsampling", &[self.subsampling, self.subsampling]),
                ("firstWeights", &first_weights),
                ("secondWeights", &second_weights),
                ("offsets", &[first_offset, second_offset]),
            ],
        )?;
        let shader = effect
            .make_shader(uniforms, &[ChildPtr::Shader(frame)], None)
            .ok_or_else(|| skia_error("can not instantiate the plane shader"))?;

        let mut paint = Paint::default();
        paint.set_shader(shader);
        paint.set_blend_mode(BlendMode::Src);
        self.surface.canvas().draw_paint(&paint);
        Ok(())
    }
}

/// Renders frames into the Vulkan images of the encoder's frame pool, see the module docs.
pub(crate) struct VulkanFrameTarget {
    scene: Surface,
    luma: Plane,
    chroma: Plane,
    effect: RuntimeEffect,
    device: ash::Device,
    queue: vk::Queue,
    queue_lock: SharedQueueLock,
    ring: CopyRing,
    frames: AvBuffer,
    /// Draws decoded video frames from the GPU, see [`super::vulkan_video`]. `None` on a device
    /// that can not.
    video: Option<Arc<Mutex<VulkanVideoFrames>>>,
}

impl VulkanFrameTarget {
    pub(crate) fn new(
        backend: &SkiaVulkanCtx,
        input: &EncoderInput,
        width: i32,
        height: i32,
    ) -> FFramesRendererResult<(DirectContext, Self)> {
        let (Some(encoder_device), Some(frames)) = (backend.encoder_device(), &input.hw_frames_ctx)
        else {
            return Err(skia_error(
                "Vulkan frames need a device shared with FFmpeg (SkiaVulkanCtx::new_shared_with_encoder)",
            ));
        };
        if input.software_format() != AVPixelFormat::AV_PIX_FMT_NV12 {
            return Err(skia_error("only NV12 Vulkan frames are supported"));
        }
        if width % 2 != 0 || height % 2 != 0 {
            return Err(skia_error(
                "NV12 Vulkan frames need an even width and height",
            ));
        }

        let context = backend.create_context()?;
        // On failure the partially built surfaces and context drop under both locks.
        let _guard = crate::lock_queue(Some(&context.queue_lock));
        let mut gpu = context.gpu;

        let scene = gpu::surfaces::render_target(
            &mut gpu,
            gpu::Budgeted::Yes,
            &ImageInfo::new(
                (width, height),
                ColorType::RGBA8888,
                AlphaType::Premul,
                None,
            ),
            None,
            gpu::SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )
        .ok_or_else(|| skia_error("can not create the GPU surface for the frame"))?;
        let luma = Plane::new(
            &mut gpu,
            ColorType::R8UNorm,
            (width, height),
            (Channel::Y, None),
            input.color_matrix,
            1.,
        )?;
        let chroma = Plane::new(
            &mut gpu,
            ColorType::R8G8UNorm,
            (width / 2, height / 2),
            (Channel::U, Some(Channel::V)),
            input.color_matrix,
            2.,
        )?;
        let effect = RuntimeEffect::make_for_shader(PLANE_SHADER, None)
            .map_err(|err| FFramesRendererError::Skia(format!("plane shader: {err}")))?;

        let device = backend.device().clone();
        let queue_family_index = backend.queue_family_index();
        let ring = CopyRing::new(&device, queue_family_index, IN_FLIGHT_COPIES)?;

        let queue_lock = SharedQueueLock {
            backend_lock: context.queue_lock.clone(),
            encoder_device: encoder_device.clone(),
            queue_family_index,
        };
        let video = plane_formats_supported(backend.instance(), backend.physical_device())
            .then(|| {
                VulkanVideoFrames::new(
                    backend.instance(),
                    backend.physical_device(),
                    &device,
                    context.queue,
                    queue_lock.clone(),
                )
                .ok()
            })
            .flatten()
            .map(|video| Arc::new(Mutex::new(video)));

        Ok((
            gpu,
            Self {
                scene,
                luma,
                chroma,
                effect,
                device,
                queue: context.queue,
                queue_lock,
                ring,
                frames: frames.clone(),
                video,
            },
        ))
    }

    /// Copies the converted planes into the images of `frame` and hands the images over to
    /// the next user of the frame (the encoder), the way libav's own Vulkan code does.
    // `data[0]` of a Vulkan frame is the `AVVkFrame` libav allocated.
    #[allow(clippy::cast_ptr_alignment)]
    unsafe fn copy_planes(&mut self, frame: &VideoFrame) -> FFramesRendererResult<()> {
        unsafe {
            let frames_context = self.frames.data::<AVHWFramesContext>();
            let frames_hwctx = &*(*frames_context).hwctx.cast::<AVVulkanFramesContext>();
            let vk_frame = (*frame.as_ptr()).data[0].cast::<AVVkFrame>();
            if vk_frame.is_null() {
                return Err(skia_error("the hardware frame has no Vulkan image"));
            }

            let copy = self.ring.take()?;
            let (commands, fence) = (copy.commands, copy.fence);

            if let Some(lock) = frames_hwctx.lock_frame {
                lock(frames_context, vk_frame);
            }
            let result = self.submit_copy(vk_frame, commands, fence);
            if let Some(unlock) = frames_hwctx.unlock_frame {
                unlock(frames_context, vk_frame);
            }
            result?;

            self.ring.submitted(&copy);
            Ok(())
        }
    }

    /// Records and submits the copy. The frame has to be locked.
    unsafe fn submit_copy(
        &self,
        vk_frame: *mut AVVkFrame,
        commands: vk::CommandBuffer,
        fence: vk::Fence,
    ) -> FFramesRendererResult<()> {
        unsafe {
            let frame = &mut *vk_frame;
            // NV12 is one image with two planes, or an image per plane on devices
            // without multiplanar formats.
            let images = frame.img.iter().take_while(|image| **image != 0).count();
            if images == 0 || images > 2 {
                return Err(skia_error("unexpected image layout of the hardware frame"));
            }
            let image = |index: usize| vk::Image::from_raw(frame.img[index]);
            let (luma_target, chroma_target) = if images == 1 {
                (
                    (image(0), vk::ImageAspectFlags::PLANE_0),
                    (image(0), vk::ImageAspectFlags::PLANE_1),
                )
            } else {
                (
                    (image(0), vk::ImageAspectFlags::COLOR),
                    (image(1), vk::ImageAspectFlags::COLOR),
                )
            };

            let device = &self.device;
            let record = || -> Result<(), vk::Result> {
                device.begin_command_buffer(
                    commands,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )?;

                // Every byte of the images is overwritten, so their old content (and
                // layout) does not matter.
                let barriers: Vec<_> = (0..images)
                    .map(|index| {
                        vk::ImageMemoryBarrier2::default()
                            .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                            .src_access_mask(vk::AccessFlags2::NONE)
                            .dst_stage_mask(vk::PipelineStageFlags2::ALL_TRANSFER)
                            .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                            .old_layout(vk::ImageLayout::UNDEFINED)
                            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                            .image(image(index))
                            .subresource_range(vk::ImageSubresourceRange {
                                aspect_mask: vk::ImageAspectFlags::COLOR,
                                base_mip_level: 0,
                                level_count: 1,
                                base_array_layer: 0,
                                layer_count: 1,
                            })
                    })
                    .collect();
                // Skia transitions both source planes to TRANSFER_SRC_OPTIMAL. Queue
                // order alone does not make those writes visible to the following copies.
                let sources = [vk::MemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
                    .src_access_mask(vk::AccessFlags2::MEMORY_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COPY)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)];
                device.cmd_pipeline_barrier2(
                    commands,
                    &vk::DependencyInfo::default()
                        .memory_barriers(&sources)
                        .image_memory_barriers(&barriers),
                );

                for (plane, (target, aspect)) in
                    [(&self.luma, luma_target), (&self.chroma, chroma_target)]
                {
                    let layers = |aspect_mask| vk::ImageSubresourceLayers {
                        aspect_mask,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    };
                    device.cmd_copy_image(
                        commands,
                        plane.image,
                        vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        target,
                        vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                        &[vk::ImageCopy {
                            src_subresource: layers(vk::ImageAspectFlags::COLOR),
                            src_offset: vk::Offset3D::default(),
                            dst_subresource: layers(aspect),
                            dst_offset: vk::Offset3D::default(),
                            extent: plane.extent,
                        }],
                    );
                }

                device.end_command_buffer(commands)
            };
            record().map_err(|err| vulkan_error("can not record the frame copy", err))?;

            // The timeline semaphore of an image orders its users: wait for the previous
            // one, signal the next value for the one after us.
            let semaphore = |index: usize, value: u64| {
                vk::SemaphoreSubmitInfo::default()
                    .semaphore(vk::Semaphore::from_raw(frame.sem[index]))
                    .value(value)
                    .stage_mask(vk::PipelineStageFlags2::ALL_COMMANDS)
            };
            let waits: Vec<_> = (0..images)
                .map(|index| semaphore(index, frame.sem_value[index]))
                .collect();
            let signals: Vec<_> = (0..images)
                .map(|index| semaphore(index, frame.sem_value[index] + 1))
                .collect();
            let command_infos = [vk::CommandBufferSubmitInfo::default().command_buffer(commands)];
            let submit = vk::SubmitInfo2::default()
                .wait_semaphore_infos(&waits)
                .command_buffer_infos(&command_infos)
                .signal_semaphore_infos(&signals);

            self.queue_lock
                .locked(|| device.queue_submit2(self.queue, &[submit], fence))
                .map_err(|err| vulkan_error("can not submit the frame copy", err))?;

            for index in 0..images {
                frame.sem_value[index] += 1;
                frame.layout[index] = vk::ImageLayout::TRANSFER_DST_OPTIMAL.as_raw();
                // libav reuses this mask on the encoder queue, which may have no
                // transfer stage. The timeline semaphore orders the cross-queue write.
                frame.access[index] = vk::AccessFlags2::MEMORY_WRITE.as_raw();
            }

            Ok(())
        }
    }
}

impl HardwareFrameTarget for VulkanFrameTarget {
    fn begin_frame(&mut self, _gpu: &mut DirectContext) -> FFramesRendererResult<&mut Surface> {
        // a frame that failed before it was submitted left its video planes held
        self.end_video_frame();
        Ok(&mut self.scene)
    }

    fn video_source(&self) -> Option<Arc<Mutex<dyn GpuVideoSource>>> {
        let video: Arc<Mutex<dyn GpuVideoSource>> = Arc::clone(self.video.as_ref()?) as _;
        Some(video)
    }

    fn retire(self: Box<Self>, gpu: DirectContext) {
        self.retire_with(gpu);
    }

    fn finish_frame(&mut self, gpu: &mut DirectContext) -> FFramesRendererResult<VideoFrame> {
        let frame = self.scene.image_snapshot();
        self.luma.draw(&self.effect, &frame)?;
        self.chroma.draw(&self.effect, &frame)?;
        drop(frame);

        // Skia leaves the planes ready to be copied from. Flushing them flushes the frame
        // they sample too.
        let copy_source = gpu::vk::mutable_texture_states::new_vulkan(
            gpu::vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
            vk::QUEUE_FAMILY_IGNORED,
        );
        for plane in [&mut self.luma, &mut self.chroma] {
            let _ = gpu.flush_surface_with_texture_state(
                &mut plane.surface,
                &gpu::FlushInfo::default(),
                Some(&copy_source),
            );
        }
        let submitted = self.queue_lock.locked(|| gpu.submit(gpu::SyncCpu::No));
        // what the frame drew is submitted: its video planes may be filled again
        self.end_video_frame();
        if !submitted {
            return Err(skia_error("can not submit the frame to the GPU"));
        }

        let frame = VideoFrame::from_hw_frames(&self.frames)
            .map_err(|err| FFramesRendererError::from_chunk(0, err))?;
        // Goes to the queue Skia submitted the draws to, so the copy runs after them.
        unsafe { self.copy_planes(&frame)? };

        Ok(frame)
    }
}

impl VulkanFrameTarget {
    fn end_video_frame(&self) {
        if let Some(video) = &self.video {
            video
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .end_frame();
        }
    }

    /// See [`HardwareFrameTarget::retire`].
    fn retire_with(mut self: Box<Self>, gpu: DirectContext) {
        if !self.ring.finish(self.queue, &self.queue_lock) {
            // Skia owns the copy sources. They must outlive any pending work.
            std::mem::forget((self, gpu));
            return;
        }
        let queue_lock = self.queue_lock.clone();
        let video = self.video.take();
        drop(self);
        // destroying the context waits for its queue
        queue_lock.locked(|| drop(gpu));
        // the planes of video frames lived on the context: they go after it
        if let Some(video) = video {
            video
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .destroy();
        }
    }
}
