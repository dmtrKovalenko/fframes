use crate::{SkiaBackend, SkiaContext, lock_queue};
use fframes::{
    Color, FFramesRendererError, FFramesRendererResult, FrameRenderer, RgbaFrame, usvgr,
};
use skia_safe::{AlphaType, Canvas, ColorType, ImageInfo, Surface, gpu, surfaces};

/// Creates a surface of the requested size. The backends create surfaces of the size they
/// were constructed with; scaled renders (`scale_resolution`, previews) need another size.
pub fn surface_with_size<TBackend: SkiaBackend + ?Sized>(
    backend: &TBackend,
    width: i32,
    height: i32,
) -> FFramesRendererResult<(Surface, Option<gpu::DirectContext>)> {
    let context = context_with_size(backend, width, height)?;
    Ok((context.surface, context.gpu))
}

/// [`surface_with_size`] with everything else of the new context, see
/// [`SkiaBackend::create_skia_context`].
pub fn context_with_size<TBackend: SkiaBackend + ?Sized>(
    backend: &TBackend,
    width: i32,
    height: i32,
) -> FFramesRendererResult<SkiaContext> {
    let context = backend.create_skia_context()?;
    if context.surface.width() == width && context.surface.height() == height {
        return Ok(context);
    }

    let queue_lock = context.queue_lock.clone();
    let _queue = lock_queue(queue_lock.as_ref());
    // Declare the context after the guard so failed resizing drops it while locked.
    let mut context = context;
    let info = ImageInfo::new(
        (width, height),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    context.surface = match context.gpu.as_mut() {
        Some(gpu_context) => gpu::surfaces::render_target(
            gpu_context,
            gpu::Budgeted::Yes,
            &info,
            None,
            gpu::SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        ),
        None => surfaces::raster(&info, None, None),
    }
    .ok_or_else(|| {
        FFramesRendererError::Skia(format!("can not create a {width}x{height} surface"))
    })?;

    Ok(context)
}

/// Both Skia's read and the backend reader submit the drawing and wait for the
/// pixels. An extra flush, CPU sync or image snapshot would serialize the GPU twice.
pub(crate) fn read_surface(
    gpu: Option<&mut gpu::DirectContext>,
    surface: &mut Surface,
    info: &ImageInfo,
    pixels: &mut [u8],
    lock: Option<&crate::QueueLock>,
    reader: Option<&mut (dyn crate::SurfaceReader + 'static)>,
) -> FFramesRendererResult<()> {
    // A reader copies the bytes of the surface as they are.
    if let (Some(reader), Some(gpu)) = (reader, gpu)
        && surface.image_info().color_type() == info.color_type()
    {
        return reader.read(gpu, surface, pixels);
    }

    // Skia submits and waits for the GPU in one call, the queue is busy for all of it.
    let _queue = lock_queue(lock);
    if surface.read_pixels(info, pixels, info.min_row_bytes(), (0, 0)) {
        Ok(())
    } else {
        Err(FFramesRendererError::Skia(
            "failed to read pixels from the Skia surface".to_owned(),
        ))
    }
}

/// Scales the canvas so `tree` fills `width`x`height`, see `fframes::fit_transform`.
pub fn apply_fit(canvas: &Canvas, tree: &usvgr::Tree, width: i32, height: i32) {
    let fit = fframes::fit_transform(tree, width as u32, height as u32);
    if !fit.is_identity() {
        canvas.scale((fit.sx, fit.sy));
    }
}

/// Skia as a `fframes::FrameRenderer` for `fframes::Previewer` and the CLI. Keeps the surface,
/// GPU context and render cache between frames.
pub struct SkiaFrameRenderer<'a, TBackend: SkiaBackend + ?Sized> {
    backend: &'a TBackend,
    cache_config: crate::SkiaCacheConfig,
    surface: Option<SkiaContext>,
    render_cache: crate::render::RenderCache,
    straight_alpha: Option<StraightAlpha>,
}

/// Draw into an exact-size target. Skia may round a temporary save-layer
/// up to a larger size, changing coverage at some antialiased edges.
struct StraightAlpha {
    source: Surface,
    paint: skia_safe::Paint,
}

impl StraightAlpha {
    /// On thumbnails a second GPU pass can cost more than scanning the pixels.
    /// Use the root bounds as a cost estimate only. Both paths process the
    /// entire surface, including any drawing outside those bounds.
    fn worthwhile(tree: &usvgr::Tree, width: u32, height: u32, background: Color) -> bool {
        const MIN_PIXELS: u64 = 256 * 256;
        let pixels = u64::from(width) * u64::from(height);
        if background.a == 255 || pixels < MIN_PIXELS {
            return false;
        }
        if background.a != 0 || pixels >= 1280 * 720 {
            return true;
        }
        let bounds = tree.root().layer_bounding_box();
        let fit = fframes::fit_transform(tree, width, height);
        bounds.width() * fit.sx * bounds.height() * fit.sy >= MIN_PIXELS as f32
    }

    fn new(gpu: &mut gpu::DirectContext, info: &ImageInfo) -> Option<Self> {
        let paint = straight_alpha_paint()?;
        let source = gpu::surfaces::render_target(
            gpu,
            gpu::Budgeted::Yes,
            info,
            None,
            gpu::SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )?;
        Some(Self { source, paint })
    }
}

/// Undo premultiplication after compositing, during the last GPU pass.
/// Recover the original 8-bit values first. Adding a quarter to the integer
/// numerator keeps floating-point error away from either rounding boundary.
fn straight_alpha_paint() -> Option<skia_safe::Paint> {
    let effect = skia_safe::RuntimeEffect::make_for_color_filter(
        r"
        half4 main(half4 color) {
            float a = floor(float(color.a) * 255.0 + 0.5);
            if (a == 0.0 || a == 255.0) return color;
            float3 c = floor(float3(color.rgb) * 255.0 + 0.5);
            float3 rgb = floor((c * 255.0 + floor(a * 0.5) + 0.25) / a);
            return half4(half3(min(rgb / 255.0, 1.0)), color.a);
        }
        ",
        None,
    )
    .ok()?;
    let filter = effect.make_color_filter(skia_safe::Data::new_empty(), None)?;
    let mut paint = skia_safe::Paint::default();
    paint.set_color_filter(filter);
    // This is the last draw. Store straight channels without further blending.
    paint.set_blend_mode(skia_safe::BlendMode::Src);
    Some(paint)
}

#[test]
fn preview_alpha_filter_compiles() {
    assert!(straight_alpha_paint().is_some());
}

#[test]
fn small_sparse_previews_do_not_need_an_extra_target() {
    let tree = usvgr::Tree::from_str(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="100">
            <rect width="10" height="10"/>
        </svg>"#,
        &usvgr::Options::default(),
        &usvgr::fontdb::Database::new(),
    )
    .unwrap();
    let partial = Color::rgba(4, 80, 192, 128);
    for (w, h, bg, expected) in [
        (1920, 1080, Color::WHITE, false),
        (1920, 1080, Color::TRANSPARENT, true),
        (640, 360, Color::TRANSPARENT, false),
        (640, 360, partial, true),
        (64, 64, partial, false),
    ] {
        assert_eq!(StraightAlpha::worthwhile(&tree, w, h, bg), expected);
    }
}

impl<TBackend: SkiaBackend + ?Sized> SkiaFrameRenderer<'_, TBackend> {
    fn preview_context(&self, w: i32, h: i32) -> FFramesRendererResult<SkiaContext> {
        #[cfg(feature = "metal")]
        if let Some(metal) = self.backend.metal_backend() {
            return metal.surface_context(w, h, true);
        }
        context_with_size(self.backend, w, h)
    }

    /// Drops the surface and its GPU context. Destroying a context waits for its queue.
    fn release_surface(&mut self) {
        if let Some(SkiaContext {
            surface,
            gpu,
            queue_lock,
            reader,
        }) = self.surface.take()
        {
            // what lives on the context goes first
            self.straight_alpha = None;
            self.render_cache = self.render_cache.cleared(self.cache_config);
            drop(surface);
            let _queue = lock_queue(queue_lock.as_ref());
            drop(gpu);
            // Keep readback resources alive until the GPU context has waited.
            drop(reader);
        }
    }
}

impl<TBackend: SkiaBackend + ?Sized> Drop for SkiaFrameRenderer<'_, TBackend> {
    fn drop(&mut self) {
        self.release_surface();
    }
}

impl<'a, TBackend: SkiaBackend + ?Sized> SkiaFrameRenderer<'a, TBackend> {
    pub fn new(backend: &'a TBackend) -> Self {
        Self {
            backend,
            cache_config: crate::SkiaCacheConfig::default(),
            surface: None,
            render_cache: crate::render::RenderCache::new().for_backend(backend),
            straight_alpha: None,
        }
    }

    /// Uses these cache limits for subsequent frames. Clears previously cached render resources.
    pub fn with_cache_config(mut self, config: crate::SkiaCacheConfig) -> Self {
        self.cache_config = config;
        self.render_cache = self.render_cache.cleared(config);
        self
    }
}

impl<TBackend: SkiaBackend + ?Sized> FrameRenderer for SkiaFrameRenderer<'_, TBackend> {
    fn fast_shapes(&self) -> bool {
        true
    }

    fn svg_text_cache_capacity(&self) -> Option<usize> {
        Some(self.cache_config.text_capacity)
    }

    fn render_tree(
        &mut self,
        tree: &usvgr::Tree,
        background: Color,
        width: u32,
        height: u32,
    ) -> FFramesRendererResult<RgbaFrame> {
        crate::with_autorelease_pool(|| self.render_rgba(tree, background, width, height))
    }
}

impl<TBackend: SkiaBackend + ?Sized> SkiaFrameRenderer<'_, TBackend> {
    fn render_rgba(
        &mut self,
        tree: &usvgr::Tree,
        background: Color,
        width: u32,
        height: u32,
    ) -> FFramesRendererResult<RgbaFrame> {
        let (w, h) = (width as i32, height as i32);
        if !matches!(&self.surface, Some(c) if c.surface.width() == w && c.surface.height() == h) {
            self.release_surface();
            self.surface = Some(self.preview_context(w, h)?);
        }
        let SkiaContext {
            surface,
            gpu,
            queue_lock,
            reader,
        } = self.surface.as_mut().expect("surface was just created");

        // SVG blend modes preserve an opaque destination. Masks and filters
        // operate inside saved layers before those layers are composited.
        let opaque = background.a == 255;
        let mut filter = if let Some(gpu) = gpu.as_mut()
            && StraightAlpha::worthwhile(tree, width, height, background)
        {
            if self.straight_alpha.is_none() {
                self.straight_alpha = StraightAlpha::new(gpu, &surface.image_info());
            }
            self.straight_alpha.as_mut()
        } else {
            None
        };
        let straight = opaque || filter.is_some();
        let canvas = match &mut filter {
            Some(filter) => filter.source.canvas(),
            None => surface.canvas(),
        };
        canvas.clear(skia_safe::Color::from_argb(
            background.a,
            background.r,
            background.g,
            background.b,
        ));
        canvas.save();
        apply_fit(canvas, tree, w, h);
        let result = crate::render::try_render_tree(tree, canvas, &mut self.render_cache);
        canvas.restore();
        result?;
        if let Some(filter) = filter {
            let image = filter.source.image_snapshot();
            surface
                .canvas()
                .draw_image(&image, (0, 0), Some(&filter.paint));
        }
        let pixels = if let (Some(reader), Some(gpu)) = (reader.as_mut(), gpu.as_mut())
            && surface.image_info().color_type() == ColorType::RGBA8888
            && let Some(mapped) = reader.read_mapped(gpu, surface)?
        {
            let chunks = mapped.chunks(width, height)?;
            if !straight {
                return Ok(RgbaFrame::from_premultiplied_rows(width, height, chunks));
            }
            let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
            for bytes in chunks {
                pixels.extend_from_slice(bytes);
            }
            pixels
        } else {
            // Always read back as RGBA regardless of the surface's native (often BGRA) order.
            let info = ImageInfo::new((w, h), ColorType::RGBA8888, AlphaType::Premul, None);
            let mut pixels = vec![0; info.min_row_bytes() * height as usize];
            read_surface(
                gpu.as_mut(),
                surface,
                &info,
                &mut pixels,
                queue_lock.as_ref(),
                reader.as_deref_mut(),
            )?;
            pixels
        };

        if straight {
            Ok(RgbaFrame {
                width,
                height,
                pixels,
            })
        } else {
            Ok(RgbaFrame::from_premultiplied(width, height, pixels))
        }
    }
}

#[cfg(all(test, feature = "metal"))]
#[test]
fn metal_preview_matches_skia_readback_after_resizing() {
    let Some(device) = metal_rs::Device::system_default() else {
        eprintln!("no Metal device, skipped");
        return;
    };
    let queue = device.new_command_queue();
    let backend = crate::metal::SkiaMetalCtx::new_with_device(device, queue, 64, 64).unwrap();
    let mut preview = SkiaFrameRenderer::new(&backend);
    let tree = usvgr::Tree::from_str(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64">
            <defs>
                <mask id="mask"><circle cx="24" cy="34" r="17" fill="white"/></mask>
                <filter id="blur"><feGaussianBlur stdDeviation="1"/></filter>
            </defs>
            <rect x="4" width="60" height="25" fill="red" opacity=".64" />
            <circle cx="24" cy="21" r="18" fill="navy" opacity=".3" />
            <g mask="url(#mask)" filter="url(#blur)" style="mix-blend-mode:multiply">
                <rect x="16" y="32" width="32" height="20" fill="orange"/>
            </g>
        </svg>"#,
        &usvgr::Options::default(),
        &usvgr::fontdb::Database::new(),
    )
    .unwrap();

    // Packed and padded rows, portrait and landscape, then the original
    // size again. Include both translucent and opaque backgrounds.
    for (w, h) in [
        (64, 64),
        (1, 3),
        (127, 43),
        (733, 1031),
        (128, 81),
        (64, 64),
    ] {
        let mut reference = backend.surface_context(w, h, false).unwrap();
        let mut cache = crate::render::RenderCache::new();
        for background in [
            Color::TRANSPARENT,
            Color::rgba(74, 47, 32, 129),
            Color::WHITE,
        ] {
            // Independently draw into an ordinary GPU target and use the
            // CPU conversion. This also checks the full-size alpha pass.
            let canvas = reference.surface.canvas();
            canvas.clear(skia_safe::Color::from_argb(
                background.a,
                background.r,
                background.g,
                background.b,
            ));
            canvas.save();
            apply_fit(canvas, &tree, w, h);
            crate::render::render_tree(&tree, canvas, &mut cache);
            canvas.restore();
            let info = reference.surface.image_info();
            let mut pixels = vec![0; info.min_row_bytes() * h as usize];
            assert!(reference.surface.read_pixels(
                &info,
                &mut pixels,
                info.min_row_bytes(),
                (0, 0)
            ));
            let expected = RgbaFrame::from_premultiplied(w as u32, h as u32, pixels);
            let frame = preview
                .render_tree(&tree, background, w as u32, h as u32)
                .unwrap();
            assert_eq!(frame.pixels.len(), expected.pixels.len());
            for (i, (actual, expected)) in frame.pixels.iter().zip(&expected.pixels).enumerate() {
                assert_eq!(actual, expected, "{w} × {h}, byte {i}");
            }
            let opaque = frame.pixels.as_chunks::<4>().0.iter().all(|p| p[3] == 255);
            assert_eq!(opaque, background.a == 255);
        }
        let context = preview.surface.as_mut().unwrap();
        let supported =
            crate::metal::linear_descriptor(backend.device(), context.gpu.as_ref().unwrap(), w, h)
                .is_some();
        assert_eq!(context.reader.is_some(), supported);
        if let Some(reader) = &mut context.reader {
            let gpu = context.gpu.as_mut().unwrap();
            let len = (w * h * 4) as usize;
            let mut bytes = vec![0x5a; len + 1];
            assert!(
                reader
                    .read(gpu, &mut context.surface, &mut bytes[..len - 1])
                    .is_err()
            );
            reader.read(gpu, &mut context.surface, &mut bytes).unwrap();
            assert_eq!(bytes[len], 0x5a, "leave caller padding untouched");
        }
    }
}
