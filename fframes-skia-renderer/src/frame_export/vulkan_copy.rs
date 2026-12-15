//! What the GPU contexts of the Vulkan backend that share their device with libav need to
//! submit copies of their own: the queue lock and a ring of command buffers.

use ash::vk;
use fframes::AvBuffer;
use fframes::ffmpeg_sys_fframes::{AVHWDeviceContext, AVVulkanDeviceContext};
use fframes::{FFramesRendererError, FFramesRendererResult};

pub(super) fn vulkan_error(what: &str, result: vk::Result) -> FFramesRendererError {
    FFramesRendererError::Skia(format!("{what}: {result}"))
}

/// The lock of the queue a GPU context submits to. `FFmpeg` uses the queues of the shared
/// device too and guards them with these locks, so everything Skia or we submit to the
/// queue has to hold it.
#[derive(Clone)]
pub(crate) struct SharedQueueLock {
    /// The lock other Skia contexts on the same queue take.
    pub(super) backend_lock: crate::QueueLock,
    pub(super) encoder_device: AvBuffer,
    pub(super) queue_family_index: u32,
    pub(super) queue_index: u32,
}

impl SharedQueueLock {
    /// Runs `submit` while no other thread submits to the queue.
    pub(crate) fn locked<T>(&self, submit: impl FnOnce() -> T) -> T {
        let _backend = crate::lock_queue(Some(&self.backend_lock));
        unsafe {
            let device = self.encoder_device.data::<AVHWDeviceContext>();
            let hwctx = &*(*device).hwctx.cast::<AVVulkanDeviceContext>();

            if let Some(lock) = hwctx.lock_queue {
                lock(device, self.queue_family_index, self.queue_index);
            }
            let result = submit();
            if let Some(unlock) = hwctx.unlock_queue {
                unlock(device, self.queue_family_index, self.queue_index);
            }
            result
        }
    }
}

/// A command buffer for one copy and the fence that tells when the GPU is done with it.
struct CopySlot {
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    in_flight: bool,
}

impl CopySlot {
    fn wait(
        &mut self,
        wait_for: impl FnOnce(vk::Fence) -> Result<(), vk::Result>,
    ) -> Result<(), vk::Result> {
        if self.in_flight {
            // A failed wait can lead to CPU fallback and another trip around the ring.
            wait_for(self.fence)?;
            self.in_flight = false;
        }
        Ok(())
    }
}

/// A few command buffers used in turn for copies, each with the fence of its submission.
/// Taking a buffer that is still running waits for it.
pub(crate) struct CopyRing {
    device: ash::Device,
    command_pool: vk::CommandPool,
    slots: Vec<CopySlot>,
    next: usize,
}

/// A command buffer taken from a [`CopyRing`]: record into it, submit it with the fence, and
/// say so with [`CopyRing::submitted`].
pub(crate) struct CopyCommands {
    pub(crate) commands: vk::CommandBuffer,
    pub(crate) fence: vk::Fence,
    slot: usize,
}

impl CopyRing {
    pub(crate) fn new(
        device: &ash::Device,
        queue_family_index: u32,
        size: usize,
    ) -> FFramesRendererResult<Self> {
        unsafe {
            let command_pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .queue_family_index(queue_family_index)
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                    None,
                )
                .map_err(|err| vulkan_error("can not create a command pool", err))?;

            let mut slots = Vec::with_capacity(size);
            let allocated = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(command_pool)
                        .level(vk::CommandBufferLevel::PRIMARY)
                        .command_buffer_count(size as u32),
                )
                .and_then(|buffers| {
                    for commands in buffers {
                        slots.push(CopySlot {
                            commands,
                            fence: device.create_fence(&vk::FenceCreateInfo::default(), None)?,
                            in_flight: false,
                        });
                    }
                    Ok(())
                });

            if let Err(err) = allocated {
                for slot in &slots {
                    device.destroy_fence(slot.fence, None);
                }
                device.destroy_command_pool(command_pool, None);
                return Err(vulkan_error("can not allocate command buffers", err));
            }
            Ok(Self {
                device: device.clone(),
                command_pool,
                slots,
                next: 0,
            })
        }
    }

    /// The next command buffer, reset, once the GPU is done with its last submission.
    pub(crate) fn take(&mut self) -> FFramesRendererResult<CopyCommands> {
        let index = self.next;
        self.next = (self.next + 1) % self.slots.len();
        let slot = &mut self.slots[index];
        unsafe {
            slot.wait(|fence| self.device.wait_for_fences(&[fence], true, u64::MAX))
                .map_err(|err| vulkan_error("waiting for a frame copy failed", err))?;
            self.device
                .reset_fences(&[slot.fence])
                .and_then(|()| {
                    self.device
                        .reset_command_buffer(slot.commands, vk::CommandBufferResetFlags::empty())
                })
                .map_err(|err| vulkan_error("can not reuse a command buffer", err))?;
        }
        Ok(CopyCommands {
            commands: slot.commands,
            fence: slot.fence,
            slot: index,
        })
    }

    /// The buffer was submitted with its fence.
    pub(crate) fn submitted(&mut self, copy: &CopyCommands) {
        self.slots[copy.slot].in_flight = true;
    }

    /// Waits until the copies that are still running on the GPU are done.
    fn wait(&mut self) -> Result<(), vk::Result> {
        for slot in &mut self.slots {
            slot.wait(|fence| unsafe { self.device.wait_for_fences(&[fence], true, u64::MAX) })?;
        }
        Ok(())
    }

    /// Before releasing the images touched by copies, establish completion even
    /// if a fence wait failed. Queue idle is only needed on the error path.
    pub(crate) fn finish(&mut self, queue: vk::Queue, lock: &SharedQueueLock) -> bool {
        if let Err(err) = self.wait() {
            fframes::log::warn!("Frame copy fence wait failed during cleanup: {err}");
            if let Err(err) = lock.locked(|| unsafe { self.device.queue_wait_idle(queue) }) {
                // Device loss counts as completion for resource destruction.
                if err != vk::Result::ERROR_DEVICE_LOST {
                    fframes::log::error!(
                        "Retaining pending Vulkan resources after queue wait failed: {err}"
                    );
                    return false;
                }
            }
            for slot in &mut self.slots {
                slot.in_flight = false;
            }
        }
        true
    }
}

impl Drop for CopyRing {
    fn drop(&mut self) {
        if let Err(err) = self.wait() {
            fframes::log::error!("Cannot release pending Vulkan copy commands: {err}");
            return;
        }
        unsafe {
            for slot in &self.slots {
                self.device.destroy_fence(slot.fence, None);
            }
            self.device.destroy_command_pool(self.command_pool, None);
        }
    }
}

#[test]
fn failed_fence_wait_is_retried_before_slot_reuse() {
    let mut slot = CopySlot {
        commands: vk::CommandBuffer::null(),
        fence: vk::Fence::null(),
        in_flight: true,
    };
    assert_eq!(
        slot.wait(|_| Err(vk::Result::TIMEOUT)),
        Err(vk::Result::TIMEOUT)
    );
    assert!(slot.in_flight);
    let mut retried = false;
    slot.wait(|_| {
        retried = true;
        Ok(())
    })
    .unwrap();
    assert!(retried);
    assert!(!slot.in_flight);
    slot.wait(|_| panic!("already completed")).unwrap();
}
