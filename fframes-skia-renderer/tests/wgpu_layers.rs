//! Skia draws textures rendered with wgpu on its own device in place.
#![cfg(any(feature = "wgpu", feature = "metal-wgpu"))]

use fframes::{SvgrRasterizer, usvgr, wgpu};
#[cfg(feature = "metal-wgpu")]
use fframes_skia_renderer::metal::SkiaMetalCtx as GpuCtx;
use fframes_skia_renderer::render::{RenderCache, render_tree};
#[cfg(not(feature = "metal-wgpu"))]
use fframes_skia_renderer::vulkan::SkiaVulkanCtx as GpuCtx;
use fframes_skia_renderer::{SkiaBackend, SkiaSvgrRasterizer, lock_queue};
use skia_safe::{AlphaType, ColorType, ImageInfo};

const SIZE: u32 = 64;

/// `fframes::shared_gpu` is the GPU of the last shared Skia context. The tests make one
/// each, so they take turns.
static SHARED_GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn take_turn() -> std::sync::MutexGuard<'static, ()> {
    SHARED_GPU
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Clears the layer texture to `color` (premultiplied, as stored).
fn fill(gpu: &fframes::SharedGpu, texture: &wgpu::Texture, color: [f64; 4]) {
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = gpu
        .device()
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color {
                    r: color[0],
                    g: color[1],
                    b: color[2],
                    a: color[3],
                }),
                store: wgpu::StoreOp::Store,
            },
        })],
        ..Default::default()
    });
    fframes::finish_wgpu_layer(&mut encoder, texture);
    gpu.submit([encoder.finish()]);
}

/// Draws `layer` over white with `cache`. Returns the center pixel.
fn draw(
    ctx: &GpuCtx,
    layer: &fframes::media::ImageData<'static>,
    cache: &mut RenderCache,
) -> [u8; 4] {
    let tree = fframes::svgr!(
        <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64">
            <image href={layer.href()} x="0" y="0" width="64" height="64" />
        </svg>
    )
    .into_svg_tree(
        &usvgr::Options::default(),
        &mut usvgr::Cache::default(),
        &usvgr::fontdb::Database::new(),
    )
    .unwrap();
    let mut context = ctx.create_skia_context().unwrap();
    context.surface.canvas().clear(skia_safe::Color::WHITE);
    render_tree(&tree, context.surface.canvas(), cache);
    let info = ImageInfo::new(
        (SIZE as i32, SIZE as i32),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let mut pixels = vec![0u8; (SIZE * SIZE * 4) as usize];
    {
        let _queue = lock_queue(context.queue_lock.as_ref());
        assert!(
            context
                .surface
                .read_pixels(&info, &mut pixels, SIZE as usize * 4, (0, 0))
        );
    }
    drop(tree);
    let queue_lock = context.queue_lock.clone();
    let _queue = lock_queue(queue_lock.as_ref());
    drop(context);
    let i = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

fn assert_near(actual: [u8; 4], expected: [u8; 4]) {
    let close = actual
        .iter()
        .zip(expected)
        .all(|(a, e)| (i32::from(*a) - i32::from(e)).abs() <= 1);
    assert!(close, "expected {expected:?}, got {actual:?}");
}

fn layer_texture(gpu: &fframes::SharedGpu, side: u32) -> wgpu::Texture {
    gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("test layer"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: fframes::WGPU_LAYER_FORMAT,
        usage: fframes::WGPU_LAYER_USAGE | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

#[test]
fn channel_resolution_reports_the_shared_texture_size() {
    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let gpu = ctx.shared_gpu().expect("wgpu opens the device");
    let texture = layer_texture(gpu, 16);
    fill(gpu, &texture, [1., 0., 0., 1.]);
    let input = fframes::wgpu_layer(gpu, &texture);
    let shader = fframes::Shader::sksl(
        "uniform float3 iChannelResolution[4];
         uniform shader iChannel3;
         half4 main(float2 p) {
             float3 size = iChannelResolution[3];
             return half4(size.xy / 32.0, size.z, 1);
         }",
    );
    let layer = shader.draw(
        &fframes::Frame::new(0, 0, 30),
        fframes::ShaderUniforms::new().image("iChannel3", &input),
    );
    let mut cache = RenderCache::new().for_backend(&ctx);
    assert_near(draw(&ctx, &layer, &mut cache), [128, 128, 255, 255]);
}

#[test]
fn reduced_layers_filter_thin_stripes_after_each_update() {
    use wgpu::util::DeviceExt;

    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let gpu = ctx.shared_gpu().expect("wgpu opens the device").clone();
    let side = 4 * SIZE;
    let texture = layer_texture(&gpu, side);
    let mut cache = RenderCache::new().for_backend(&ctx);
    // Each output pixel covers four columns. Bilinear sampling alone would
    // read the two colored columns in the middle and miss both outer ones.
    for color in [[255, 0, 0, 255], [0, 255, 0, 255]] {
        let black = [0, 0, 0, 255];
        let pixels = [black, color, color, black]
            .concat()
            .repeat((side * side / 4) as usize);
        let buffer = gpu
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: &pixels,
                usage: wgpu::BufferUsages::COPY_SRC,
            });
        let mut encoder = gpu
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(side * 4),
                    rows_per_image: None,
                },
            },
            texture.as_image_copy(),
            texture.size(),
        );
        fframes::finish_wgpu_layer(&mut encoder, &texture);
        gpu.submit([encoder.finish()]);
        let layer = fframes::wgpu_layer(&gpu, &texture);
        assert_near(
            draw(&ctx, &layer, &mut cache),
            [color[0] / 2, color[1] / 2, 0, 255],
        );
    }
}

#[test]
fn layers_are_sampled_in_place_and_reused() {
    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let gpu = ctx.shared_gpu().expect("wgpu opens the device").clone();
    let texture = layer_texture(&gpu, SIZE);
    let mut cache = RenderCache::new().for_backend(&ctx);

    // opaque orange, then the same texture with half transparent blue: Skia draws the
    // last render, blended over white
    fill(&gpu, &texture, [1.0, 0.5, 0.0, 1.0]);
    let layer = fframes::wgpu_layer(&gpu, &texture);
    assert_near(draw(&ctx, &layer, &mut cache), [255, 128, 0, 255]);
    drop(layer);

    fill(&gpu, &texture, [0.0, 0.0, 0.5, 0.5]);
    let layer = fframes::wgpu_layer(&gpu, &texture);
    assert_near(draw(&ctx, &layer, &mut cache), [128, 128, 255, 255]);

    // a context on another device reads the texture back
    assert_near(
        draw(&ctx, &layer, &mut RenderCache::new()),
        [128, 128, 255, 255],
    );
    // a shader samples the layer the same way on both devices
    let shader = fframes::Shader::sksl(
        "uniform shader iChannel0;
         half4 main(float2 coord) { return iChannel0.eval(coord).bgra; }",
    );
    let output = shader.draw(
        &fframes::Frame::new(0, 0, 30),
        fframes::ShaderUniforms::new().image("iChannel0", &layer),
    );
    drop(layer);
    for cache in [&mut cache, &mut RenderCache::new()] {
        assert_near(draw(&ctx, &output, cache), [255, 128, 128, 255]);
    }

    // an sRGB view changes the colors, and Skia needs the copy usages: not a layer
    let wrong = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let layer = fframes::wgpu_layer(&gpu, &wrong);
    assert!(fframes::resolve_wgpu_layer(&layer.href()).is_none());

    // the backends wrap and read back one 2D image: not a layer
    let layered = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: fframes::WGPU_LAYER_FORMAT,
        usage: fframes::WGPU_LAYER_USAGE,
        view_formats: &[],
    });
    let layer = fframes::wgpu_layer(&gpu, &layered);
    assert!(fframes::resolve_wgpu_layer(&layer.href()).is_none());
}

#[test]
fn straight_previews_round_every_premultiplied_channel_exactly() {
    use fframes::{Color, FrameRenderer, RgbaFrame};
    use fframes_skia_renderer::SkiaFrameRenderer;

    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(512, 512) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let mut src = Vec::with_capacity(512 * 512 * 4);
    for y in 0..512 {
        let a = y as u8;
        for x in 0..512 {
            let c = x as u8;
            src.extend([c.min(a), (255 - c).min(a), c.rotate_left(4).min(a), a]);
        }
    }
    let image = fframes::rendered_image(512, 512, src.clone());
    let tree = fframes::svgr!(<svg width="512" height="512">
        <image href={image.href()} width="512" height="512"/>
    </svg>)
    .into_svg_tree(
        &usvgr::Options::default(),
        &mut usvgr::Cache::default(),
        &usvgr::fontdb::Database::new(),
    )
    .unwrap();
    let expected = RgbaFrame::from_premultiplied(512, 512, src);
    let mut preview = SkiaFrameRenderer::new(&ctx);
    let actual = preview
        .render_tree(&tree, Color::TRANSPARENT, 512, 512)
        .unwrap();
    assert_eq!(actual.pixels.len(), expected.pixels.len());
    for (i, (p, q)) in actual
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(expected.pixels.as_chunks::<4>().0)
        .enumerate()
    {
        assert_eq!(p, q, "pixel {i}");
    }
}

#[test]
fn nested_svg_reuses_only_released_targets() {
    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let rasterizer =
        SkiaSvgrRasterizer::new(&ctx, fframes_skia_renderer::SkiaCacheConfig::default(), 1);
    let tree = fframes::svgr!(<svg width="1" height="1"><rect width="1" height="1"/></svg>)
        .into_svg_tree(
            &usvgr::Options::default(),
            &mut usvgr::Cache::default(),
            &usvgr::fontdb::Database::new(),
        )
        .unwrap();
    assert!(rasterizer.rasterize(&tree, 0, 1).is_none());
    assert!(rasterizer.rasterize(&tree, 1, u32::MAX).is_none());
    // Skia can sometimes render dimensions larger than wgpu negotiated.
    // Neither a pixel fallback nor an unsupported size should lose the slot.
    let limit = ctx
        .shared_gpu()
        .unwrap()
        .device()
        .limits()
        .max_texture_dimension_2d;
    if let Some(wide) = rasterizer.rasterize(&tree, limit + 1, 1) {
        assert!(fframes::resolve_wgpu_layer(&wide.href()).is_none());
        assert_eq!(wide.href().width, limit + 1);
    }
    let mut cache = RenderCache::new().for_backend(&ctx);
    let render = |fill: &str| {
        let tree = fframes::svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
                <rect x="12" y="12" width="40" height="40" fill={fill}/>
            </svg>
        )
        .into_svg_tree(
            &usvgr::Options::default(),
            &mut usvgr::Cache::default(),
            &usvgr::fontdb::Database::new(),
        )
        .unwrap();
        rasterizer.rasterize(&tree, SIZE, SIZE).unwrap()
    };
    let texture = |image: &fframes::media::ImageData<'_>| {
        fframes::resolve_wgpu_layer(&image.href())
            .unwrap()
            .texture()
            .clone()
    };

    let first = render("#f00");
    let slot = texture(&first);
    let second = render("#0f0");
    assert_ne!(slot, texture(&second));
    assert_eq!(draw(&ctx, &first, &mut cache), [255, 0, 0, 255]);
    drop(first);
    let third = render("#00f");
    assert_eq!(slot, texture(&third));
    assert_eq!(draw(&ctx, &third, &mut cache), [0, 0, 255, 255]);
    assert_eq!(draw(&ctx, &second, &mut cache), [0, 255, 0, 255]);

    #[cfg(feature = "metal-wgpu")]
    {
        // A caller's own queue must not borrow textures from the shared queue.
        let other = GpuCtx::new_with_device(
            ctx.device().to_owned(),
            ctx.device().new_command_queue(),
            SIZE as usize,
            SIZE as usize,
        )
        .unwrap();
        assert!(other.shared_gpu_id().is_none());
        let mut cache = RenderCache::new().for_backend(&other);
        assert_eq!(draw(&other, &third, &mut cache), [0, 0, 255, 255]);
    }
}

#[test]
fn concurrent_renders_use_their_own_device() {
    let _turn = take_turn();
    let Ok(first) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let second = GpuCtx::new(SIZE as usize, SIZE as usize).unwrap();
    let first_id = first.shared_gpu().unwrap().id();
    let second_id = second.shared_gpu().unwrap().id();
    assert_ne!(first_id, second_id);
    let db = usvgr::fontdb::Database::new();
    let options = usvgr::Options::default();
    let scopes = [&first, &second].map(|ctx| {
        fframes::SvgrImages::new(Some(Box::new(SkiaSvgrRasterizer::new(
            ctx,
            fframes_skia_renderer::SkiaCacheConfig::default(),
            1,
        ))))
    });
    let current = || fframes::shared_gpu().unwrap().id();
    scopes[0].enter(&options, &db, || {
        assert_eq!(current(), first_id);
        std::thread::scope(|s| {
            s.spawn(|| scopes[1].enter(&options, &db, || assert_eq!(current(), second_id)));
            assert_eq!(current(), first_id);
        });
        scopes[1].enter(&options, &db, || assert_eq!(current(), second_id));
        assert_eq!(current(), first_id);
        let cpu = fframes_skia_renderer::SkiaCpuCtx::new(16, 16);
        let pixels = fframes::SvgrImages::new(Some(Box::new(SkiaSvgrRasterizer::new(
            &cpu,
            fframes_skia_renderer::SkiaCacheConfig::default(),
            1,
        ))));
        pixels.enter(&options, &db, || assert!(fframes::shared_gpu().is_none()));
        assert_eq!(current(), first_id);
    });
    assert_eq!(current(), second_id);
}

/// The state of a type is made once, and its `init` can use the state of another type.
#[test]
fn state_is_made_once_and_can_use_other_state() {
    struct Inner(u32);
    struct Outer(u32);

    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    let gpu = ctx.shared_gpu().expect("wgpu opens the device").clone();
    let made = std::sync::atomic::AtomicUsize::new(0);
    let outers: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    gpu.state(|gpu| {
                        made.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        Outer(gpu.state(|_| Inner(7)).0 + 1)
                    })
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(made.into_inner(), 1);
    assert!(outers.iter().all(|outer| outer.0 == 8));
}

/// A `fframes_three_d` frame on the shared GPU is a layer, and Skia draws the same picture as the
/// pixels that the renderer reads back.
#[test]
fn fframes_three_d_frames_are_layers() {
    use fframes::three_d::{Background, Camera, Geometry, Material, Node, Renderer, Rgb, Scene};

    let _turn = take_turn();
    let Ok(ctx) = GpuCtx::new(SIZE as usize, SIZE as usize) else {
        eprintln!("no GPU device, skipped");
        return;
    };
    assert!(ctx.shared_gpu().is_some(), "wgpu opens the device");
    let mut scene = Scene::new().background(Background::Color(Rgb::from("#2040ff")));
    scene.add(Node::mesh(
        Geometry::cuboid(1.0, 1.0, 1.0),
        Material::unlit("#ff8000"),
    ));
    let camera = Camera::perspective(40.0).at(0.0, 0.0, 4.0);
    let renderer = Renderer::new(SIZE, SIZE).gpu();

    let layer = renderer.render(&scene, &camera);
    assert!(fframes::resolve_wgpu_layer(&layer.href()).is_some());
    let drawn = draw(&ctx, &layer, &mut RenderCache::new().for_backend(&ctx));
    let expected = renderer.render_pixels(&scene, &camera);
    let center = (SIZE / 2) as usize * SIZE as usize + (SIZE / 2) as usize;
    let expected = expected.rgba.as_chunks::<4>().0[center];
    assert_near(drawn, expected);
}
