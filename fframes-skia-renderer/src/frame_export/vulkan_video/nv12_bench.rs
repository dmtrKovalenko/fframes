//! Compare NV12 plane copies with direct sampling on one Vulkan queue.
//! The benchmark owns all eight source images until the last draw completes.
//! A live decoder would need an extra handoff before it could reuse a frame.

use super::*;
use fframes::{
    EncoderInput, VideoFrame,
    ffmpeg_sys_fframes::{AVPixelFormat::*, av_frame_get_buffer, av_hwframe_transfer_data},
};
use skia_safe::{
    AlphaType, ColorType, FilterMode, ImageInfo, MipmapMode, SamplingOptions, gpu::vk as sk,
};

const ROUNDS: usize = 10;

fn median(mut samples: [f64; ROUNDS]) -> f64 {
    samples.sort_by(f64::total_cmp);
    f64::midpoint(samples[ROUNDS / 2 - 1], samples[ROUNDS / 2])
}

#[test]
#[ignore = "requires a Vulkan device with sampled NV12 and linear YCbCr conversion"]
fn compare_nv12() {
    for (w, h) in [(1920, 1080), (3840, 2160)] {
        compare(w, h);
    }
}

fn compare(w: i32, h: i32) {
    // SAFETY: both test sizes are even. FFmpeg allocates all rows and the source
    // pool stays alive until the queue is idle and the Skia context is gone.
    unsafe {
        let backend =
            crate::vulkan::SkiaVulkanCtx::new_shared_with_encoder(w as _, h as _).unwrap();
        let dev = backend.encoder_device().unwrap();
        let input =
            EncoderInput::hardware_frames(dev, AV_PIX_FMT_VULKAN, AV_PIX_FMT_NV12, (w, h), |_| {})
                .unwrap();

        let host = VideoFrame::empty().unwrap();
        {
            let f = &mut *host.as_ptr();
            f.format = AV_PIX_FMT_NV12 as i32;
            f.width = w;
            f.height = h;
            assert_eq!(av_frame_get_buffer(f, 32), 0);
            for plane in 0..2 {
                for y in 0..h / (plane as i32 + 1) {
                    for x in 0..w {
                        *f.data[plane].offset((y * f.linesize[plane] + x) as _) = if plane == 0 {
                            (30 + (x / 16 + y / 16) % 180) as u8
                        } else {
                            (88 + ((x / 32 + y / 16 + x % 2 * 40) % 80)) as u8
                        };
                    }
                }
            }
        }
        // A pool of immutable inputs avoids measuring decoder throughput or reusing one texture.
        // The source frames remain alive until all draws finish on this single queue.
        let sources: Vec<_> = (0..8)
            .map(|idx| {
                let source =
                    VideoFrame::from_hw_frames(input.hw_frames_ctx.as_ref().unwrap()).unwrap();
                *(*host.as_ptr()).data[0] = 40 + idx * 20;
                assert_eq!(
                    av_hwframe_transfer_data(source.as_ptr(), host.as_ptr(), 0),
                    0
                );
                source
            })
            .collect();
        let source = &sources[0];
        let ctx = backend.create_context().unwrap();
        let mut gpu = ctx.gpu;
        let q = SharedQueueLock {
            backend_lock: ctx.queue_lock,
            encoder_device: dev.clone(),
            queue_family_index: backend.queue_family_index(),
        };
        let mut video = VulkanVideoFrames::new(
            backend.instance(),
            backend.physical_device(),
            backend.device(),
            ctx.queue,
            q.clone(),
        )
        .unwrap();
        let size = (w as u32, h as u32);
        let set = video.take_set(size).unwrap();
        let ii = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None);
        let mut surface = gpu::surfaces::render_target(
            &mut gpu,
            gpu::Budgeted::Yes,
            &ii,
            None,
            SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )
        .unwrap();
        let fmt = vk::Format::G8_B8R8_2PLANE_420_UNORM;
        let flags = backend
            .instance()
            .get_physical_device_format_properties(backend.physical_device(), fmt)
            .optimal_tiling_features;
        assert!(flags.contains(
            vk::FormatFeatureFlags::SAMPLED_IMAGE_YCBCR_CONVERSION_LINEAR_FILTER
                | vk::FormatFeatureFlags::MIDPOINT_CHROMA_SAMPLES
        ));
        let format = sk::Format::G8_B8R8_2PLANE_420_UNORM;
        let conversion = sk::YcbcrConversionInfo::new_with_format(
            format,
            sk::SamplerYcbcrModelConversion::YCBCR_709,
            sk::SamplerYcbcrRange::ITU_NARROW,
            sk::ChromaLocation::MIDPOINT,
            sk::ChromaLocation::MIDPOINT,
            sk::Filter::LINEAR,
            0,
            std::mem::zeroed(),
            flags.as_raw(),
        );
        let usage = with_locked_vulkan_frame(source.as_ptr(), |image, frames| {
            let hw = &*frames.hwctx.cast::<AVVulkanFramesContext>();
            eprintln!(
                "format {:?} usage {} queue {}",
                hw.format, hw.usage, image.queue_family[0]
            );
            assert_eq!(hw.format[0], fmt.as_raw());
            assert_eq!(image.img[1], 0);
            assert_ne!(hw.usage as u32 & vk::ImageUsageFlags::SAMPLED.as_raw(), 0);
            assert!([u32::MAX, backend.queue_family_index()].contains(&image.queue_family[0]));
            Some(hw.usage as u32)
        })
        .unwrap();
        let mut reference = Vec::new();
        let mut samples = [[0.0; ROUNDS]; 2];
        for round in 0..=ROUNDS {
            for direct in [round % 2 == 1, round % 2 == 0] {
                let n = if round == 0 { 128 } else { 512 };
                video.benchmark_direct = direct;
                let start = std::time::Instant::now();
                for i in 0..n {
                    let source = &sources[i % sources.len()];
                    let cmd = video.ring.take().unwrap();
                    let handle = with_locked_vulkan_frame(source.as_ptr(), |frame, _| {
                        video
                            .copy(frame, cmd, size, set)
                            .ok()
                            .map(|()| frame.img[0])
                    })
                    .unwrap();
                    let image = if direct {
                        let mut info = sk::ImageInfo::new(
                            handle as _,
                            sk::Alloc::default(),
                            sk::ImageTiling::OPTIMAL,
                            sk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                            format,
                            1,
                            None,
                            conversion,
                            gpu::Protected::No,
                            None,
                        );
                        info.image_usage_flags = usage;
                        info.sample_count = 1;
                        let texture = backend_textures::make_vk((w, h), &info, "direct");
                        images::borrow_texture_from(
                            &mut gpu,
                            &texture,
                            SurfaceOrigin::TopLeft,
                            ColorType::RGB888x,
                            AlphaType::Opaque,
                            None,
                        )
                        .expect("direct sampling")
                    } else {
                        yuva_image(&mut gpu, &video.sets[set], YUVColorSpace::Rec709_Limited)
                            .unwrap()
                    };
                    surface.canvas().draw_image_with_sampling_options(
                        &image,
                        (0., 0.),
                        SamplingOptions::new(FilterMode::Linear, MipmapMode::None),
                        None,
                    );
                    q.locked(|| gpu.flush_and_submit()).unwrap();
                }
                q.locked(|| gpu.flush_submit_and_sync_cpu()).unwrap();
                let ms = start.elapsed().as_secs_f64() * 1000. / n as f64;
                if round != 0 {
                    samples[usize::from(direct)][round - 1] = ms * 1000.0;
                }
                let mut pixels = vec![0u8; (w * h * 4) as usize];
                assert!(q.locked(|| surface.read_pixels(&ii, &mut pixels, w as usize * 4, (0, 0))));
                if reference.is_empty() {
                    reference = pixels.clone();
                }
                let mae = pixels
                    .iter()
                    .zip(&reference)
                    .map(|(a, b)| u64::from(a.abs_diff(*b)))
                    .sum::<u64>() as f64
                    / f64::from(w * h * 3);
                assert!(mae < 1.0, "mean channel error {mae} exceeds tolerance");
                assert!(
                    pixels
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .any(|px| px[0] != pixels[0])
                );
                let path = if direct { "direct" } else { "copy" };
                println!(
                    "{w}x{h} round {round} {path} {ms:.5} ms/draw, mean channel error {mae:.3}"
                );
            }
        }
        let [copy, direct] = samples.map(median);
        let saved = 100.0 * (copy - direct) / copy;
        println!(
            "{w}x{h} median of {ROUNDS} rounds, copy {copy:.2} µs, direct {direct:.2} µs, time saved {saved:.1}%"
        );
        drop(surface);
        q.locked(|| drop(gpu));
        video.destroy();
    }
}
