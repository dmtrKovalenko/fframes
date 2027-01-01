use std::sync::{Arc, OnceLock};

use glam::{Vec2, Vec3, Vec4};

use crate::Rgb;
use crate::color::{linear_to_srgb, srgb_to_linear};

/// An RGBA8 image that materials sample. The image repeats outside `0..1`. Sampling is
/// trilinear between mipmap levels that match the pixel footprint, so fine detail (floor
/// tiles, text) does not shimmer. Clones share the image.
#[derive(Clone)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    levels: Arc<Levels>,
    /// The image the texture comes from. While it lives, the backend does not draw into its
    /// texture on the GPU again, see [`Levels::layer`].
    #[cfg(not(target_arch = "wasm32"))]
    _image: Option<Arc<usvgr::PreloadedImageData>>,
    /// True for color data. The texture keeps it as sRGB and converts it to linear when it
    /// samples it. False for linear data such as metalness and roughness.
    pub srgb: bool,
    /// UV scale applied before sampling: `uv * repeat + offset`.
    pub repeat: Vec2,
    /// UV offset applied before sampling, after `repeat`.
    pub offset: Vec2,
}

/// The mipmap levels of a texture. Level 0 is the image. Each next level has half the size,
/// down to one texel.
pub(crate) struct Levels {
    cpu: OnceLock<Vec<Level>>,
    /// The width and the height of level 0.
    size: (u32, u32),
    /// The texture on the GPU that the image is (feature `gpu`): an svgr image or a 3D
    /// render that stays on the GPU. The GPU renderer makes the levels from it on the GPU.
    /// The CPU levels are its pixels, read back on first use. It is weak: the layer and its
    /// device go with the image and with the backend.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    layer: Option<std::sync::Weak<fframes_media::wgpu_layer::WgpuLayer>>,
}

impl Levels {
    fn cpu(levels: Vec<Level>) -> Arc<Self> {
        Arc::new(Self {
            size: (levels[0].width, levels[0].height),
            cpu: OnceLock::from(levels),
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            layer: None,
        })
    }

    /// The texture on the GPU that the levels come from.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    pub(crate) fn layer(&self) -> Option<Arc<fframes_media::wgpu_layer::WgpuLayer>> {
        self.layer.as_ref()?.upgrade()
    }
}

#[derive(Clone)]
struct Level {
    width: u32,
    height: u32,
    data: Vec<[u8; 4]>,
}

impl std::fmt::Debug for Texture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Texture")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("srgb", &self.srgb)
            // `cpu_levels` reads a GPU texture back, so only show the levels that exist
            .field("cpu_levels", &self.levels.cpu.get().map(Vec::len))
            .finish_non_exhaustive()
    }
}

impl Texture {
    /// Makes a texture from tightly packed rows of straight (not premultiplied) RGBA8. A
    /// size of 0 counts as 1. Missing texels are transparent black, extra bytes are left out.
    pub fn from_rgba8(width: u32, height: u32, rgba: &[u8], srgb: bool) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut data = rgba.as_chunks::<4>().0.to_vec();
        data.resize((width * height) as usize, [0; 4]);
        Self::from_level(
            Level {
                width,
                height,
                data,
            },
            srgb,
        )
    }

    /// Decodes a PNG, JPEG or WebP image as a color texture. The bytes can come from
    /// `include_bytes!` or from an embedded media file.
    pub fn decode(bytes: &[u8]) -> Result<Self, image::ImageError> {
        let image = image::load_from_memory(bytes)?.to_rgba8();
        Ok(Self::from_rgba8(
            image.width(),
            image.height(),
            image.as_raw(),
            true,
        ))
    }

    /// A color texture from an fframes image: a media file, a decoded video frame, a
    /// rendered frame of another video, an svgr tree from `ctx.render_svgr`, or a 3D render.
    /// Use a new texture for each frame of a video, so a screen in the scene plays it.
    ///
    /// Textures of the same image reuse its mipmap levels. With the `gpu`
    /// feature, a layer on a shared Metal or Vulkan device gets its levels
    /// on that GPU. Other images get their levels on the CPU. Resize large
    /// video frames first (`into_resized_image`).
    #[cfg(not(target_arch = "wasm32"))]
    pub fn from_image(image: &fframes_media::ImageData<'_>) -> Self {
        let source = &image.image;
        let levels = images::levels(source, || {
            #[cfg(feature = "gpu")]
            if let Some(layer) = fframes_media::wgpu_layer::resolve_wgpu_layer(source) {
                return Arc::new(Levels {
                    cpu: OnceLock::new(),
                    layer: Some(Arc::downgrade(&layer)),
                    size: (layer.texture().width(), layer.texture().height()),
                });
            }
            // an image on the GPU without the `gpu` feature is read back
            Levels::cpu(match fframes_media::image_pixels(source) {
                Some(pixels) => levels_of_premultiplied(&pixels, true),
                None => transparent(),
            })
        });
        Self {
            _image: Some(Arc::clone(source)),
            ..Self::with_levels(levels, true)
        }
    }

    /// A color texture from an embedded image or nested SVG in the browser.
    /// An external URL has no synchronous pixel data and renders transparent.
    #[cfg(target_arch = "wasm32")]
    pub fn from_image(image: &fframes_media::ImageData<'_>) -> Self {
        image
            .get_container_bytes()
            .ok()
            .and_then(|bytes| Self::decode(&bytes).ok())
            .unwrap_or_else(|| Self::from_rgba8(1, 1, &[0; 4], true))
    }

    /// Decodes a PNG, JPEG or WebP image of linear data: a normal, roughness, metalness or
    /// ambient occlusion map.
    pub fn decode_linear(bytes: &[u8]) -> Result<Self, image::ImageError> {
        let image = image::load_from_memory(bytes)?.to_rgba8();
        Ok(Self::from_rgba8(
            image.width(),
            image.height(),
            image.as_raw(),
            false,
        ))
    }

    /// Makes an opaque color texture from `f(u, v)`, which returns the color for `u` and `v`
    /// in `0..1`. [`Self::from_fn_data`] makes one with alpha.
    pub fn from_fn(width: u32, height: u32, f: impl Fn(f32, f32) -> Rgb) -> Self {
        Self::from_fn_data(width, height, true, |u, v| {
            let [r, g, b] = f(u, v).to_srgb8();
            [r, g, b, 255]
        })
    }

    /// Makes a texture from `f(u, v)`, which returns raw RGBA bytes for `u` and `v` in
    /// `0..1`. A size of 0 counts as 1. For example, a glTF metallic-roughness map has
    /// roughness in green and metalness in blue, with `srgb` false.
    pub fn from_fn_data(
        width: u32,
        height: u32,
        srgb: bool,
        f: impl Fn(f32, f32) -> [u8; 4],
    ) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut data = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            let v = (y as f32 + 0.5) / height as f32;
            for x in 0..width {
                data.push(f((x as f32 + 0.5) / width as f32, v));
            }
        }
        Self::from_level(
            Level {
                width,
                height,
                data,
            },
            srgb,
        )
    }

    /// Makes an OpenGL tangent-space normal map from a periodic height field.
    /// `tile_size` gives the width and height of one repeat in meters. The
    /// function returns height in meters at each texel center. Differences use
    /// the original floats before encoding, so fine surface detail survives.
    /// A nonpositive extent flattens the slope along that axis.
    ///
    /// ```rust
    /// use fframes::three_d::*;
    ///
    /// use std::f32::consts::TAU;
    /// let grain = Texture::from_height(512, 256, vec2(0.04, 0.02), |u, v| {
    ///     8e-6 * (TAU * (32. * v + 0.2 * (TAU * u).sin())).sin()
    /// });
    /// let stock = Material::standard(0xe6dec9).normal_map(grain);
    /// ```
    pub fn from_height(
        width: u32,
        height: u32,
        tile_size: Vec2,
        height_m: impl Fn(f32, f32) -> f32,
    ) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut samples = Vec::with_capacity(width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                samples.push(height_m(
                    (x as f32 + 0.5) / width as f32,
                    (y as f32 + 0.5) / height as f32,
                ));
            }
        }
        Self::height_normals(width, height, tile_size, &samples)
    }

    /// Converts a height texture to a normal map. Linear red values from zero
    /// to one span `relief` meters. The result keeps the same UV transform.
    /// Use [`Self::decode_linear`] for a source image that stores height data.
    pub fn to_normal_map(&self, tile_size: Vec2, relief: f32) -> Self {
        let base = &self.cpu_levels()[0];
        let samples: Vec<_> = base
            .data
            .iter()
            .map(|p| {
                let red = f32::from(p[0]) / 255.;
                let height = if self.srgb { srgb_to_linear(red) } else { red };
                height * relief
            })
            .collect();
        let mut result = Self::height_normals(base.width, base.height, tile_size, &samples);
        result.repeat = self.repeat;
        result.offset = self.offset;
        result
    }

    fn height_normals(width: u32, height: u32, tile_size: Vec2, samples: &[f32]) -> Self {
        let (w, h) = (width as usize, height as usize);
        let mut data = Vec::with_capacity(samples.len());
        let scale = |size: f32, count: u32| {
            if size > 0. {
                0.5 * count as f32 / size
            } else {
                0.
            }
        };
        let (sx, sy) = (scale(tile_size.x, width), scale(tile_size.y, height));
        for y in 0..h {
            let up = (y + h - 1) % h * w;
            let down = (y + 1) % h * w;
            for x in 0..w {
                let left = samples[y * w + (x + w - 1) % w];
                let right = samples[y * w + (x + 1) % w];
                let dx = (right - left) * sx;
                let dy = (samples[down + x] - samples[up + x]) * sy;
                // The green channel points up in the image, toward decreasing V.
                let n = Vec3::new(-dx, dy, 1.).normalize_or(Vec3::Z);
                let [r, g, b] = n.to_array().map(|c| ((0.5 * c + 0.5) * 255.).round() as u8);
                data.push([r, g, b, 255]);
            }
        }
        Self::from_level(
            Level {
                width,
                height,
                data,
            },
            false,
        )
    }

    fn from_level(level: Level, srgb: bool) -> Self {
        Self::with_levels(Levels::cpu(mip_chain(level, srgb)), srgb)
    }

    fn with_levels(levels: Arc<Levels>, srgb: bool) -> Self {
        Self {
            width: levels.size.0,
            height: levels.size.1,
            levels,
            #[cfg(not(target_arch = "wasm32"))]
            _image: None,
            srgb,
            repeat: Vec2::ONE,
            offset: Vec2::ZERO,
        }
    }

    /// The mipmap levels. Clones of the texture share them.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    pub(crate) fn shared_levels(&self) -> &Arc<Levels> {
        &self.levels
    }

    /// The mipmap levels as width, height and RGBA8 texels, largest first.
    #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
    pub(crate) fn levels(&self) -> impl Iterator<Item = (u32, u32, &[[u8; 4]])> {
        self.cpu_levels()
            .iter()
            .map(|l| (l.width, l.height, l.data.as_slice()))
    }

    /// The mipmap levels on the CPU. A texture on the GPU reads them back on first use.
    fn cpu_levels(&self) -> &[Level] {
        self.levels.cpu.get_or_init(|| {
            #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
            if let Some(pixels) = self.levels.layer().and_then(|l| l.pixels()) {
                return levels_of_premultiplied(&pixels, self.srgb);
            }
            transparent()
        })
    }

    /// Sets how many times the texture repeats along U and V.
    pub fn repeat(mut self, u: f32, v: f32) -> Self {
        self.repeat = Vec2::new(u, v);
        self
    }

    /// Translates the texture after applying its UV repeat.
    pub fn offset(mut self, u: f32, v: f32) -> Self {
        self.offset = Vec2::new(u, v);
        self
    }

    /// Bilinear sample of the full-size image. Returns linear RGBA with straight alpha.
    pub fn sample(&self, uv: Vec2) -> Vec4 {
        self.sample_lod(uv, 0.0)
    }

    /// Trilinear sample at a mipmap level. Level 0 is the full size, each next level has
    /// half the size. Returns linear RGBA with straight alpha.
    pub fn sample_lod(&self, uv: Vec2, lod: f32) -> Vec4 {
        let uv = (uv * self.repeat + self.offset).fract_gl();
        let levels = self.cpu_levels();
        let max = (levels.len() - 1) as f32;
        let lod = if lod.is_finite() {
            lod.clamp(0.0, max)
        } else {
            0.0
        };
        let l0 = lod.floor() as usize;
        let a = self.bilinear(&levels[l0], uv);
        let f = lod - l0 as f32;
        if f < 1e-3 || l0 + 1 >= levels.len() {
            return a;
        }
        a.lerp(self.bilinear(&levels[l0 + 1], uv), f)
    }

    /// Anisotropic sample like the GPU sampler (`anisotropy_clamp` 8). `dx` and `dy` are the
    /// UV changes to the next pixel right and down, measured before `repeat`. Up to 8
    /// trilinear samples along the long axis of the pixel footprint, at the mipmap level of
    /// its short axis, so that a surface seen at a low angle stays as sharp as on the GPU.
    pub fn sample_grad(&self, uv: Vec2, dx: Vec2, dy: Vec2) -> Vec4 {
        const MAX_ANISOTROPY: f32 = 8.0;
        let texels = Vec2::new(self.width as f32, self.height as f32) * self.repeat;
        let (x, y) = ((dx * texels).length(), (dy * texels).length());
        let (major, minor, axis) = if x >= y { (x, y, dx) } else { (y, x, dy) };
        let count = (major / minor.max(1e-6)).ceil().clamp(1.0, MAX_ANISOTROPY);
        let lod = (major / count).max(1e-6).log2();
        if count <= 1.0 || !count.is_finite() {
            return self.sample_lod(uv, lod);
        }
        let sum = (0..count as usize).fold(Vec4::ZERO, |sum, i| {
            let t = (i as f32 + 0.5) / count - 0.5;
            sum + self.sample_lod(uv + axis * t, lod)
        });
        sum / count
    }

    fn bilinear(&self, level: &Level, uv: Vec2) -> Vec4 {
        let x = uv.x * level.width as f32 - 0.5;
        let y = uv.y * level.height as f32 - 0.5;
        let (w, h) = (level.width as i32, level.height as i32);
        // `uv` is in 0..=1, so the offset of one texel makes the casts round down.
        let (x, y) = (x + 1.0, y + 1.0);
        let (x0, y0) = (x as i32, y as i32);
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let xi = if x0 == 0 { w - 1 } else { x0 - 1 };
        let yi = if y0 == 0 { h - 1 } else { y0 - 1 };
        let xi1 = if xi + 1 == w { 0 } else { xi + 1 };
        let yi1 = if yi + 1 == h { 0 } else { yi + 1 };
        let lut = self.srgb.then(srgb_lut);
        let texel = |x: i32, y: i32| decode(level.data[(y * w + x) as usize], lut);
        let top = texel(xi, yi).lerp(texel(xi1, yi), fx);
        let bottom = texel(xi, yi1).lerp(texel(xi1, yi1), fx);
        top.lerp(bottom, fy)
    }
}

/// One transparent texel, for an image that has no pixels to read.
fn transparent() -> Vec<Level> {
    vec![Level {
        width: 1,
        height: 1,
        data: vec![[0; 4]],
    }]
}

/// Level 0 and the levels below it.
fn mip_chain(level: Level, srgb: bool) -> Vec<Level> {
    let mut levels = vec![level];
    while let Some(last) = levels.last()
        && (last.width > 1 || last.height > 1)
    {
        let next = downsample(last, srgb);
        levels.push(next);
    }
    levels
}

/// The levels of premultiplied pixels (how fframes keeps images). The texture keeps
/// straight alpha.
#[cfg(not(target_arch = "wasm32"))]
fn levels_of_premultiplied(image: &usvgr::PreloadedImageData, srgb: bool) -> Vec<Level> {
    let data = image
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|&[r, g, b, a]| match a {
            0 | 255 => [r, g, b, a],
            _ => {
                let straight = |c: u8| (u32::from(c) * 255 / u32::from(a)).min(255) as u8;
                [straight(r), straight(g), straight(b), a]
            }
        })
        .collect();
    mip_chain(
        Level {
            width: image.width,
            height: image.height,
            data,
        },
        srgb,
    )
}

/// The levels of the images that textures were made of, so that a texture of the same
/// image again reuses them.
#[cfg(not(target_arch = "wasm32"))]
mod images {
    use std::num::NonZeroUsize;
    use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError, Weak};

    use lru::LruCache;
    use usvgr::PreloadedImageData;

    use super::Levels;

    /// Images that live for a whole render (media files) stay in the cache. This bounds
    /// their memory.
    const CAPACITY: NonZeroUsize = NonZeroUsize::new(32).unwrap();

    type Entry = (Weak<PreloadedImageData>, Arc<OnceLock<Arc<Levels>>>);

    static IMAGES: LazyLock<Mutex<LruCache<usize, Entry>>> =
        LazyLock::new(|| Mutex::new(LruCache::new(CAPACITY)));

    /// The levels of `image`: the ones made before, or the ones `make` makes. The cache
    /// holds the image weakly. The entry goes when the image is dropped.
    pub(super) fn levels(
        image: &Arc<PreloadedImageData>,
        make: impl FnOnce() -> Arc<Levels>,
    ) -> Arc<Levels> {
        let key = Arc::as_ptr(image) as usize;
        let slot = {
            let mut images = IMAGES.lock().unwrap_or_else(PoisonError::into_inner);
            let mut dead = [0; CAPACITY.get()];
            let mut count = 0;
            for (&key, (source, _)) in &*images {
                if source.strong_count() == 0 {
                    dead[count] = key;
                    count += 1;
                }
            }
            for key in &dead[..count] {
                images.pop(key);
            }
            let (_, slot) = images.get_or_insert(key, || (Arc::downgrade(image), Arc::default()));
            Arc::clone(slot)
        };
        // Workers racing on the first frame need the same Arc for the GPU
        // texture cache. Unrelated images build their levels in parallel.
        Arc::clone(slot.get_or_init(make))
    }

    #[test]
    fn parallel_materials_share_one_set_of_mipmaps() {
        use std::sync::{
            Barrier,
            atomic::{AtomicUsize, Ordering},
        };

        let image = fframes_media::rendered_image(2, 2, vec![255; 16]);
        let count = AtomicUsize::new(0);
        let start = Barrier::new(8);
        std::thread::scope(|scope| {
            let tasks: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        start.wait();
                        levels(&image.image, || {
                            count.fetch_add(1, Ordering::Relaxed);
                            super::Texture::from_rgba8(2, 2, &[255; 16], true).levels
                        })
                    })
                })
                .collect();
            let levels = tasks
                .into_iter()
                .map(|task| task.join().unwrap())
                .collect::<Vec<_>>();
            assert!(levels.iter().all(|other| Arc::ptr_eq(&levels[0], other)));
        });
        assert_eq!(count.load(Ordering::Relaxed), 1);
    }
}

/// Converts a stored texel to linear RGBA in `0..1`. `lut` converts sRGB color channels;
/// without it the texel is linear data. Alpha is always linear.
#[inline]
fn decode(c: [u8; 4], lut: Option<&[f32; 256]>) -> Vec4 {
    match lut {
        Some(lut) => Vec4::new(
            lut[c[0] as usize],
            lut[c[1] as usize],
            lut[c[2] as usize],
            f32::from(c[3]) / 255.0,
        ),
        None => Vec4::from_array(c.map(f32::from)) / 255.0,
    }
}

/// Makes the next mipmap level: half the size, each texel the mean of four texels in
/// linear light.
fn downsample(level: &Level, srgb: bool) -> Level {
    let width = (level.width / 2).max(1);
    let height = (level.height / 2).max(1);
    let lut = srgb.then(srgb_lut);
    let inverse = srgb.then(srgb_encode_lut);
    let byte = |v: f32| (v * 255.0 + 0.5) as u8;
    let encode = |v: f32| match inverse {
        Some(table) => encode_srgb(table, v),
        None => byte(v),
    };
    let mut data = Vec::with_capacity((width * height) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = Vec4::ZERO;
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let sx = (x * 2 + dx).min(level.width - 1);
                let sy = (y * 2 + dy).min(level.height - 1);
                sum += decode(level.data[(sy * level.width + sx) as usize], lut);
            }
            let mean = sum / 4.0;
            data.push([encode(mean.x), encode(mean.y), encode(mean.z), byte(mean.w)]);
        }
    }
    Level {
        width,
        height,
        data,
    }
}

/// sRGB to linear conversion for every 8-bit value.
pub(crate) fn srgb_lut() -> &'static [f32; 256] {
    static LUT: OnceLock<[f32; 256]> = OnceLock::new();
    LUT.get_or_init(|| std::array::from_fn(|i| srgb_to_linear(i as f32 / 255.0)))
}

/// Below 1/8 the slope of the sRGB curve in byte units is at most
/// 12.92 * 255. Above 1/8 it is below 512. Each interval therefore crosses
/// at most one rounding boundary. The tables fit a 16 KiB GPU uniform binding.
fn interval_start(i: usize) -> f32 {
    if i < 512 {
        i as f32 / 4096.0
    } else {
        (i - 448) as f32 / 512.0
    }
}

/// Initial byte and first float that rounds up, shared with `gpu/mip.wgsl`.
pub(crate) fn srgb_encode_lut() -> &'static [[f32; 2]; 960] {
    static LUT: OnceLock<[[f32; 2]; 960]> = OnceLock::new();
    LUT.get_or_init(|| {
        let byte = |v| (linear_to_srgb(v) * 255.0 + 0.5) as u8;
        std::array::from_fn(|i| {
            let start = interval_start(i);
            let end = interval_start(i + 1);
            let base = byte(start);
            if base == byte(end) {
                return [f32::from(base), 2.0];
            }
            // The bit patterns of nonnegative floats are ordered.
            let (mut lo, mut hi) = (start.to_bits(), end.to_bits());
            while hi - lo > 1 {
                let mid = lo.midpoint(hi);
                if byte(f32::from_bits(mid)) == base {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            [f32::from(base), f32::from_bits(hi)]
        })
    })
}

fn encode_srgb(table: &[[f32; 2]; 960], v: f32) -> u8 {
    let bin = if v < 0.125 {
        (v * 4096.0) as usize
    } else {
        (v * 512.0) as usize + 448
    };
    let [base, threshold] = table[bin.min(959)];
    base as u8 + u8::from(v >= threshold)
}

#[test]
fn mipmap_quantization_matches_the_srgb_curve() {
    let table = srgb_encode_lut();
    for (i, &[_, threshold]) in table.iter().enumerate() {
        for v in [
            interval_start(i),
            interval_start(i + 1).next_down(),
            threshold.next_down(),
            threshold,
            threshold.next_up(),
        ] {
            if v <= 1.0 {
                assert_eq!(
                    encode_srgb(table, v),
                    (linear_to_srgb(v) * 255.0 + 0.5) as u8
                );
            }
        }
    }
    assert_eq!(encode_srgb(table, 1.0), 255);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_repeat_outside_the_texture() {
        for (width, height) in [(8, 4), (5, 3), (1, 1)] {
            let texture = Texture::from_fn_data(width, height, false, |u, v| {
                [
                    (u * 255.0) as u8,
                    (v * 255.0) as u8,
                    (u * v * 255.0) as u8,
                    255,
                ]
            });
            let (w, h) = (width as i32, height as i32);
            let level = &texture.cpu_levels()[0];
            let at = |x: i32, y: i32| {
                let i = y.rem_euclid(h) * w + x.rem_euclid(w);
                decode(level.data[i as usize], None)
            };
            for v in -40..=40 {
                for u in -40..=40 {
                    let uv = Vec2::new(u as f32, v as f32) / 16.0;
                    let p = uv * Vec2::new(w as f32, h as f32) - 0.5;
                    let (i, f) = (p.floor().as_ivec2(), p - p.floor());
                    let top = at(i.x, i.y).lerp(at(i.x + 1, i.y), f.x);
                    let bottom = at(i.x, i.y + 1).lerp(at(i.x + 1, i.y + 1), f.x);
                    let (got, expected) = (texture.sample(uv), top.lerp(bottom, f.y));
                    assert!(
                        got.abs_diff_eq(expected, 1e-4),
                        "{width}x{height} at {uv}: {got} is not {expected}"
                    );
                }
            }
            // broken coordinates still read a texel
            let _ = texture.sample(Vec2::NAN);
            let _ = texture.sample(Vec2::INFINITY);
        }
    }
}
