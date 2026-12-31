//! On unified memory, the packed planes can be both a Metal render target
//! and the encoder's pixel buffer. Libav recycles a buffer only after the
//! last reference to its frame is released.

use std::collections::{HashMap, hash_map::Entry};
use std::ffi::c_void;

use fframes::ffmpeg_sys_fframes::{AVBufferRef, AVPixelFormat};
use fframes::{
    AvBuffer, FFramesRendererError, FFramesRendererResult, FrameLayout, FramePool, VideoFrame,
};
use foreign_types_shared::{ForeignType, ForeignTypeRef};
use metal_rs::{Buffer, BufferRef, CommandQueueRef, Device, DeviceRef};
use skia_safe::{ImageInfo, Surface, gpu};

use crate::metal::{LinearTexture, linear_descriptor, shared_buffer, wrap_buffer};

/// The pool keeps its buffers alive at least as long as the wrapped surfaces.
pub(super) struct LinearPlanes {
    surfaces: HashMap<usize, Surface>,
    pool: FramePool,
    desc: LinearTexture,
    queue: metal_rs::CommandQueue,
    previous: Option<metal_rs::CommandBuffer>,
}

/// A marker submitted to the same queue immediately after Skia. Even if the
/// pipeline is cancelled, wait before the associated frame returns to its pool.
pub(super) struct Completion(metal_rs::CommandBuffer);

impl Completion {
    pub(super) fn record(queue: &CommandQueueRef) -> Self {
        metal_rs::objc::rc::autoreleasepool(|| {
            let commands = queue.new_command_buffer().to_owned();
            commands.commit();
            Self(commands)
        })
    }

    pub(super) fn wait(self) -> FFramesRendererResult<()> {
        self.0.wait_until_completed();
        if self.0.status() == metal_rs::MTLCommandBufferStatus::Completed {
            Ok(())
        } else {
            Err(FFramesRendererError::Skia("Metal submission failed".into()))
        }
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        if self.0.status() != metal_rs::MTLCommandBufferStatus::Completed {
            self.0.wait_until_completed();
        }
    }
}

impl LinearPlanes {
    pub(super) fn new(
        queue: &CommandQueueRef,
        gpu: &mut gpu::DirectContext,
        format: AVPixelFormat,
        width: i32,
        height: i32,
        info: &ImageInfo,
        layout: FrameLayout,
    ) -> Option<Self> {
        let device = queue.device();
        let desc = linear_descriptor(device, gpu, info.width(), info.height())?;
        // The plane packer already aligned the rows for libav. Both
        // users of the same buffer need to agree on the stride.
        if desc.row_bytes != info.min_row_bytes() as u64 {
            return None;
        }

        // SAFETY: The pool owns one reference to the device. Its allocator
        // returns shared Metal buffers of layout.size bytes.
        let pool = unsafe {
            FramePool::with_allocator(
                format,
                width,
                height,
                layout,
                device.to_owned().into_ptr().cast(),
                allocate,
                release_device,
            )
            .ok()?
        };
        let mut planes = Self {
            surfaces: HashMap::new(),
            pool,
            desc,
            queue: queue.to_owned(),
            previous: None,
        };
        // Test that Skia can wrap this texture before selecting the fast path.
        planes.take(gpu).ok()?;
        Some(planes)
    }

    pub(super) fn submitted(&mut self, frame: VideoFrame) -> super::SubmittedFrame {
        let completion = Completion::record(&self.queue);
        // Overlap recording with GPU execution, keeping at most two unfinished
        // submissions per context regardless of the number of encoder threads.
        if let Some(previous) = self.previous.replace(completion.0.clone())
            && previous.status() != metal_rs::MTLCommandBufferStatus::Completed
        {
            previous.wait_until_completed();
        }
        super::SubmittedFrame {
            completion: Some(completion),
            frame,
        }
    }

    pub(super) fn take(
        &mut self,
        gpu: &mut gpu::DirectContext,
    ) -> FFramesRendererResult<(VideoFrame, &mut Surface)> {
        let (frame, raw) = self
            .pool
            .get_with_opaque()
            .map_err(|err| FFramesRendererError::from_chunk(0, err))?;
        let surface = match self.surfaces.entry(raw as usize) {
            Entry::Occupied(entry) => entry.into_mut(),
            Entry::Vacant(entry) => {
                // SAFETY: allocate() supplies a retained Metal buffer. The
                // frame owns its storage until libav returns it to the pool.
                let buffer = unsafe { BufferRef::from_ptr(raw.cast()) };
                let surface = wrap_buffer(gpu, &self.desc, buffer).ok_or_else(|| {
                    FFramesRendererError::Skia("cannot wrap Metal plane buffer".into())
                })?;
                entry.insert(surface)
            }
        };
        Ok((frame, surface))
    }
}

unsafe extern "C" fn allocate(opaque: *mut c_void, size: usize) -> *mut AVBufferRef {
    let device = unsafe { DeviceRef::from_ptr(opaque.cast()) };
    let Some(buffer) = shared_buffer(device, size as u64) else {
        return std::ptr::null_mut();
    };
    let data = buffer.contents().cast();
    let raw = buffer.into_ptr().cast();
    // SAFETY: Shared storage remains accessible until release_buffer drops
    // the Metal buffer. On failure libav takes no ownership.
    let Some(owner) =
        (unsafe { AvBuffer::from_external_with_opaque(data, size, raw, release_buffer) })
    else {
        unsafe { release_buffer(raw, data) };
        return std::ptr::null_mut();
    };
    owner.into_raw()
}

unsafe extern "C" fn release_buffer(raw: *mut c_void, _: *mut u8) {
    drop(unsafe { Buffer::from_ptr(raw.cast()) });
}

unsafe extern "C" fn release_device(raw: *mut c_void) {
    drop(unsafe { Device::from_ptr(raw.cast()) });
}
