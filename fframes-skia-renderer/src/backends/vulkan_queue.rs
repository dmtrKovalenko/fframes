//! Queue synchronization for the process-wide Vulkan device shared with `FFmpeg`.

use super::QueueLock;
use fframes::AvBuffer;
use fframes::ffmpeg_sys_fframes::{AVHWDeviceContext, AVVulkanDeviceContext};
use std::sync::{Arc, OnceLock};

struct SharedQueues {
    device: AvBuffer,
    family: u32,
    locks: Vec<QueueLock>,
}

// Every shared backend borrows the same device and enumerates its first graphics
// family from index zero. Keep the locks in that order for the life of the device.
static SHARED: OnceLock<SharedQueues> = OnceLock::new();

pub(super) fn shared_queue_locks(device: &AvBuffer, family: u32, count: usize) -> Vec<QueueLock> {
    let queues = SHARED.get_or_init(|| SharedQueues {
        device: device.clone(),
        family,
        locks: (0..count).map(|_| QueueLock::default()).collect(),
    });
    debug_assert_eq!(queues.device.data::<AVHWDeviceContext>(), device.data());
    debug_assert_eq!(queues.family, family);
    debug_assert_eq!(queues.locks.len(), count);
    queues.locks.clone()
}

pub(super) struct FfmpegGuard {
    device: *mut AVHWDeviceContext,
    family: u32,
    index: u32,
    unlock: unsafe extern "C" fn(*mut AVHWDeviceContext, u32, u32),
}

impl FfmpegGuard {
    /// Called with the backend mutex held. Private devices have no matching lock.
    pub(super) fn acquire(lock: &QueueLock) -> Option<Self> {
        let shared = SHARED.get()?;
        let index = shared
            .locks
            .iter()
            .position(|other| Arc::ptr_eq(lock, other))? as u32;
        let device = shared.device.data::<AVHWDeviceContext>();
        // SHARED retains the Vulkan device and its callbacks for the whole process.
        unsafe {
            let hwctx = &*(*device).hwctx.cast::<AVVulkanDeviceContext>();
            let (lock, unlock) = (hwctx.lock_queue?, hwctx.unlock_queue?);
            lock(device, shared.family, index);
            Some(Self {
                device,
                family: shared.family,
                index,
                unlock,
            })
        }
    }
}

impl Drop for FfmpegGuard {
    fn drop(&mut self) {
        unsafe { (self.unlock)(self.device, self.family, self.index) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{SkiaBackend, lock_queue, vulkan::SkiaVulkanCtx};

    #[test]
    fn ordinary_context_locks_the_matching_ffmpeg_queue_and_releases_it_on_error() {
        let Ok(backend) = SkiaVulkanCtx::new_shared_with_encoder(32, 32) else {
            eprintln!("Skipping shared queue test without a Vulkan device");
            return;
        };
        let context = backend.create_skia_context().unwrap();
        let lock = context.queue_lock.clone().unwrap();
        let private = QueueLock::default();
        assert!(lock_queue(Some(&private)).unwrap().ffmpeg.is_none());

        // Simulate a readback returning early, then reuse the queue on another thread.
        let read = || -> Result<(), ()> {
            let guard = lock_queue(Some(&lock)).unwrap();
            let ffmpeg = guard.ffmpeg.as_ref().expect("readback must lock FFmpeg");
            assert_eq!(ffmpeg.device, backend.encoder_device().unwrap().data());
            assert_eq!(ffmpeg.family, backend.queue_family_index());
            assert_eq!(ffmpeg.index, 0);
            std::thread::scope(|scope| {
                scope.spawn(|| assert!(lock.try_lock().is_err()));
            });
            Err(())
        };
        assert!(read().is_err());
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let guard = lock_queue(Some(&lock)).unwrap();
                assert!(guard.ffmpeg.is_some());
            });
        });
        let _guard = lock_queue(Some(&lock));
        drop(context);
    }
}
