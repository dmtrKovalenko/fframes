use fframes::YuvMatrix;
use fframes::ffmpeg_sys_fframes::AVPixelFormat::{self, *};
use fframes::{
    FFramesRendererError, FFramesRendererResult, FrameLayout, FramePool, RenderEncodingError,
};
use skia_safe::runtime_effect::ChildPtr;
use skia_safe::{
    AlphaType, BlendMode, ColorType, Data, FilterMode, ImageInfo, MipmapMode, Paint, Rect,
    RuntimeEffect, SamplingOptions, Surface, TileMode, gpu,
};

/// A channel of the encoded picture as weights of RGBA, straight when retaining alpha.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Channel {
    Y,
    U,
    V,
    A,
}

impl Channel {
    /// `([r, g, b, a], offset)` when converting with `matrix`.
    pub(crate) fn weights(self, matrix: YuvMatrix) -> ([f32; 4], f32) {
        let yuv = |row: usize| {
            let [r, g, b, offset] = matrix.rgb_to_yuv()[row];
            ([r, g, b, 0.], offset)
        };

        match self {
            Self::Y => yuv(0),
            Self::U => yuv(1),
            Self::V => yuv(2),
            Self::A => ([0., 0., 0., 1.], 0.),
        }
    }
}

/// A plane of a pixel format: one channel per byte, or two alternating ones (NV12).
#[derive(Debug, Clone, Copy)]
struct PlaneSpec {
    channels: (Channel, Option<Channel>),
    /// Frame pixels per sample horizontally and vertically.
    subsampling: (i32, i32),
}

const fn plane(channel: Channel, subsampling: (i32, i32)) -> PlaneSpec {
    PlaneSpec {
        channels: (channel, None),
        subsampling,
    }
}

const fn interleaved(first: Channel, second: Channel, subsampling: (i32, i32)) -> PlaneSpec {
    PlaneSpec {
        channels: (first, Some(second)),
        subsampling,
    }
}

/// The planes of the 8 bit YUV formats this converter produces, in libav plane order.
fn plane_specs(format: AVPixelFormat) -> Option<&'static [PlaneSpec]> {
    use Channel::{A, U, V, Y};

    const FULL: (i32, i32) = (1, 1);
    const HALF: (i32, i32) = (2, 2);
    const HALF_WIDTH: (i32, i32) = (2, 1);

    const YUV420P: &[PlaneSpec] = &[plane(Y, FULL), plane(U, HALF), plane(V, HALF)];
    const YUVA420P: &[PlaneSpec] = &[
        plane(Y, FULL),
        plane(U, HALF),
        plane(V, HALF),
        plane(A, FULL),
    ];
    const NV12: &[PlaneSpec] = &[plane(Y, FULL), interleaved(U, V, HALF)];
    const NV21: &[PlaneSpec] = &[plane(Y, FULL), interleaved(V, U, HALF)];
    const YUV422P: &[PlaneSpec] = &[plane(Y, FULL), plane(U, HALF_WIDTH), plane(V, HALF_WIDTH)];
    const YUV444P: &[PlaneSpec] = &[plane(Y, FULL), plane(U, FULL), plane(V, FULL)];

    match format {
        AV_PIX_FMT_YUV420P => Some(YUV420P),
        AV_PIX_FMT_YUVA420P => Some(YUVA420P),
        AV_PIX_FMT_NV12 => Some(NV12),
        AV_PIX_FMT_NV21 => Some(NV21),
        AV_PIX_FMT_YUV422P => Some(YUV422P),
        AV_PIX_FMT_YUV444P => Some(YUV444P),
        _ => None,
    }
}

/// A plane placed inside the packed surface.
#[derive(Debug, Clone, Copy)]
struct PlacedPlane {
    spec: PlaneSpec,
    x: i32,
    y: i32,
    /// Size in bytes (= surface pixels) and rows.
    width: i32,
    height: i32,
}

/// Where the planes of a format go in the packed surface: shelves of planes, every plane
/// starting at a column that keeps its lines aligned for the encoder.
#[derive(Debug)]
struct Packing {
    width: i32,
    height: i32,
    planes: Vec<PlacedPlane>,
}

impl Packing {
    const LINE_ALIGN: i32 = 64;
    const PLANE_ALIGN: i32 = 32;
    /// Lines the pixel buffer extends past the packed planes.
    const BOTTOM_PADDING: i32 = 32;

    fn new(specs: &[PlaneSpec], frame_width: i32, frame_height: i32) -> Self {
        let width = (frame_width + Self::LINE_ALIGN - 1) & !(Self::LINE_ALIGN - 1);
        let (mut x, mut y, mut shelf_height) = (0, 0, 0);

        let planes = specs
            .iter()
            .map(|&spec| {
                let samples = (frame_width + spec.subsampling.0 - 1) / spec.subsampling.0;
                let plane_width = samples * if spec.channels.1.is_some() { 2 } else { 1 };
                let plane_height = (frame_height + spec.subsampling.1 - 1) / spec.subsampling.1;

                if x + plane_width > width {
                    x = 0;
                    y += shelf_height;
                    shelf_height = 0;
                }

                let placed = PlacedPlane {
                    spec,
                    x,
                    y,
                    width: plane_width,
                    height: plane_height,
                };
                x = (x + plane_width + Self::PLANE_ALIGN - 1) & !(Self::PLANE_ALIGN - 1);
                shelf_height = shelf_height.max(plane_height);
                placed
            })
            .collect();

        Self {
            width,
            height: y + shelf_height,
            planes,
        }
    }

    /// Bytes of the planes one texel of the packed surface holds.
    const TEXEL_BYTES: i32 = 4;

    /// The packed surface as the pixel buffer of a frame: every plane is a window into it.
    fn frame_layout(&self) -> FrameLayout {
        let mut layout = FrameLayout {
            // encoders may read whole macroblocks, past the last line of the last plane
            size: self.width as usize * (self.height as usize + Self::BOTTOM_PADDING as usize)
                + Self::LINE_ALIGN as usize,
            ..Default::default()
        };
        for (index, plane) in self.planes.iter().enumerate() {
            let offset = plane.y as usize * self.width as usize + plane.x as usize;
            layout.planes[index] = Some((offset, self.width));
        }
        layout
    }
}

const PLANE_SHADER: &str = "
uniform shader frame;
// top left texel of the plane in the packed surface
uniform float2 origin;
// frame pixels per sample of the plane
uniform float2 subsampling;
// 1 when two channels alternate along a line
uniform float interleaved;
uniform float4 evenWeights;
uniform float4 oddWeights;
uniform float2 offsets;

float4 straight(float2 p) {
    float4 c = float4(frame.eval(p));
    if (c.a > 0.0) {
        c.rgb = min(c.rgb / c.a, float3(1.0));
    }
    return c;
}

float4 color(float index, float row) {
    float2 p = float2(index + 0.5, row) * subsampling;
    // Without alpha, bilinear filtering averages the colors over black.
    if (!straightAlpha || evenWeights.w > 0.0) {
        return float4(frame.eval(p));
    }
    if (subsampling.x == 1.0) {
        return straight(p);
    }
    // YUVA420P needs the straight color of each pixel before averaging.
    // Filtered premultiplied samples would weight chroma by opacity.
    return 0.25 * (straight(p + float2(-0.5, -0.5)) +
                   straight(p + float2( 0.5, -0.5)) +
                   straight(p + float2(-0.5,  0.5)) +
                   straight(p + float2( 0.5,  0.5)));
}

half4 main(float2 coord) {
    float2 position = coord - origin;
    // a texel holds four consecutive bytes of the plane
    float first = floor(position.x) * 4.0;
    float row = position.y;

    if (interleaved > 0.5) {
        float4 left = color(first * 0.5, row);
        float4 right = color(first * 0.5 + 1.0, row);
        return half4(float4(
            dot(left, evenWeights) + offsets.x,
            dot(left, oddWeights) + offsets.y,
            dot(right, evenWeights) + offsets.x,
            dot(right, oddWeights) + offsets.y));
    }

    return half4(float4(
        dot(color(first, row), evenWeights),
        dot(color(first + 1.0, row), evenWeights),
        dot(color(first + 2.0, row), evenWeights),
        dot(color(first + 3.0, row), evenWeights)) + offsets.x);
}
";

fn skia_error(message: &str) -> FFramesRendererError {
    FFramesRendererError::Skia(message.to_owned())
}

fn encoding_error(err: RenderEncodingError) -> FFramesRendererError {
    FFramesRendererError::from_chunk(0, err)
}

/// Converts rendered frames into planar YUV frames on the GPU, see the module docs.
pub(crate) struct PlaneExporter {
    target: Target,
    conversion: Conversion,
}

enum Target {
    Readback {
        surface: Surface,
        info: ImageInfo,
        pool: FramePool,
    },
    #[cfg(feature = "metal")]
    Linear(super::metal_planes::LinearPlanes),
}

struct Conversion {
    effect: RuntimeEffect,
    planes: Vec<(PlacedPlane, Data)>,
    straight_alpha: bool,
}

impl PlaneExporter {
    /// Returns `None` to use CPU conversion if the format or device is unsupported.
    pub(crate) fn new(
        gpu: &mut gpu::DirectContext,
        format: AVPixelFormat,
        matrix: YuvMatrix,
        width: i32,
        height: i32,
        #[cfg(feature = "metal")] metal_queue: Option<&metal_rs::CommandQueueRef>,
    ) -> Option<Self> {
        let packing = Packing::new(plane_specs(format)?, width, height);
        let info = ImageInfo::new(
            (packing.width / Packing::TEXEL_BYTES, packing.height),
            ColorType::RGBA8888,
            AlphaType::Premul,
            None,
        );
        let layout = packing.frame_layout();
        let conversion = Conversion::new(packing, matrix)?;

        #[cfg(feature = "metal")]
        if let Some(queue) = metal_queue
            && let Some(target) = super::metal_planes::LinearPlanes::new(
                queue, gpu, format, width, height, &info, layout,
            )
        {
            return Some(Self {
                target: Target::Linear(target),
                conversion,
            });
        }
        let surface = gpu::surfaces::render_target(
            gpu,
            gpu::Budgeted::Yes,
            &info,
            None,
            gpu::SurfaceOrigin::TopLeft,
            None,
            false,
            None,
        )?;
        let pool = FramePool::with_layout(format, width, height, layout).ok()?;
        Some(Self {
            target: Target::Readback {
                surface,
                info,
                pool,
            },
            conversion,
        })
    }

    pub(super) fn export(
        &mut self,
        source: &mut Surface,
        gpu: &mut gpu::DirectContext,
        queue: &mut super::ContextQueue,
        #[cfg_attr(not(feature = "metal"), allow(unused_variables))] asynchronous: bool,
    ) -> FFramesRendererResult<super::SubmittedFrame> {
        match &mut self.target {
            #[cfg(feature = "metal")]
            Target::Linear(planes) => {
                let (frame, surface) = planes.take(gpu)?;
                self.conversion.draw(source, surface)?;
                gpu.flush_surface(surface);
                let sync = if asynchronous {
                    gpu::SyncCpu::No
                } else {
                    gpu::SyncCpu::Yes
                };
                if !gpu.submit(sync) {
                    return Err(skia_error("Metal plane submission failed"));
                }
                if asynchronous {
                    Ok(planes.submitted(frame))
                } else {
                    Ok(frame.into())
                }
            }
            Target::Readback {
                surface,
                info,
                pool,
            } => {
                self.conversion.draw(source, surface)?;
                let frame = pool.get().map_err(encoding_error)?;
                // The first plane begins at the start of the allocation. The
                // packed surface fits in the buffer, before the bottom padding.
                let pixels = unsafe {
                    std::slice::from_raw_parts_mut(
                        frame.plane(0).0,
                        info.compute_byte_size(info.min_row_bytes()),
                    )
                };
                queue.read(Some(gpu), surface, info, pixels)?;
                Ok(frame.into())
            }
        }
    }
}

impl Conversion {
    fn new(packing: Packing, matrix: YuvMatrix) -> Option<Self> {
        // Specialize once so formats without alpha keep the single filtered sample.
        let straight_alpha = packing
            .planes
            .iter()
            .any(|p| p.spec.channels.0 == Channel::A);
        let shader = format!("const bool straightAlpha = {straight_alpha};\n{PLANE_SHADER}");
        let effect = RuntimeEffect::make_for_shader(&shader, None).ok()?;
        let planes = packing
            .planes
            .into_iter()
            .map(|plane| {
                let data = Self::uniforms(&effect, matrix, &plane).ok()?;
                Some((plane, data))
            })
            .collect::<Option<_>>()?;
        Some(Self {
            effect,
            planes,
            straight_alpha,
        })
    }

    fn uniforms(
        effect: &RuntimeEffect,
        matrix: YuvMatrix,
        plane: &PlacedPlane,
    ) -> FFramesRendererResult<Data> {
        let (even_weights, even_offset) = plane.spec.channels.0.weights(matrix);
        let (odd_weights, odd_offset) = plane
            .spec
            .channels
            .1
            .map_or((even_weights, even_offset), |channel| {
                channel.weights(matrix)
            });

        super::pack_uniforms(
            effect,
            &[
                (
                    "origin",
                    &[(plane.x / Packing::TEXEL_BYTES) as f32, plane.y as f32],
                ),
                (
                    "subsampling",
                    &[
                        plane.spec.subsampling.0 as f32,
                        plane.spec.subsampling.1 as f32,
                    ],
                ),
                (
                    "interleaved",
                    &[f32::from(u8::from(plane.spec.channels.1.is_some()))],
                ),
                ("evenWeights", &even_weights),
                ("oddWeights", &odd_weights),
                ("offsets", &[even_offset, odd_offset]),
            ],
        )
    }

    /// Draws the planes of what was drawn into `source`. Nothing reaches the GPU before
    /// the context is flushed or the planes are read back.
    fn draw(&self, source: &mut Surface, dest: &mut Surface) -> FFramesRendererResult<()> {
        let image = source.image_snapshot();
        let shader_with = |filter: FilterMode| {
            image
                .to_shader(
                    (TileMode::Clamp, TileMode::Clamp),
                    SamplingOptions::new(filter, MipmapMode::None),
                    None,
                )
                .ok_or_else(|| skia_error("can not sample the rendered frame"))
        };
        let full_resolution = shader_with(FilterMode::Nearest)?;
        let subsampled = if self.straight_alpha {
            full_resolution.clone()
        } else {
            shader_with(FilterMode::Linear)?
        };

        for (plane, uniforms) in &self.planes {
            let frame = if plane.spec.subsampling == (1, 1) {
                full_resolution.clone()
            } else {
                subsampled.clone()
            };
            let shader = self
                .effect
                .make_shader(uniforms.clone(), &[ChildPtr::Shader(frame)], None)
                .ok_or_else(|| skia_error("can not instantiate the plane shader"))?;

            let mut paint = Paint::default();
            paint.set_shader(shader);
            paint.set_blend_mode(BlendMode::Src);
            // The last texel of a line may reach into the padding next to the plane.
            dest.canvas().draw_rect(
                Rect::from_xywh(
                    (plane.x / Packing::TEXEL_BYTES) as f32,
                    plane.y as f32,
                    ((plane.width + Packing::TEXEL_BYTES - 1) / Packing::TEXEL_BYTES) as f32,
                    plane.height as f32,
                ),
                &paint,
            );
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Run the actual packing shader on Skia raster surfaces, without a GPU.
    fn render_planes(format: AVPixelFormat) -> Vec<Vec<u8>> {
        let red = [255, 0, 0, 255];
        let green = [0, 64, 0, 64];
        let blue = [0, 0, 1, 1];
        // Dividing by alpha recovers RGB (0.5, 0.25, 0.125) even when no channel is saturated.
        let muted = [32, 16, 8, 64];
        let clear = [0; 4];
        let mut pixels = [red, green, clear, red, green, clear, muted, clear, blue];
        let packing = Packing::new(plane_specs(format).unwrap(), 3, 3);
        let stride = packing.width as usize;
        let mut bytes = vec![0; stride * packing.height as usize];
        let info = |size| ImageInfo::new(size, ColorType::RGBA8888, AlphaType::Premul, None);
        let output = info((packing.width / Packing::TEXEL_BYTES, packing.height));
        let conversion = Conversion::new(packing, YuvMatrix::Bt709).unwrap();
        {
            use skia_safe::surfaces::wrap_pixels;
            let mut src =
                wrap_pixels(&info((3, 3)), pixels.as_flattened_mut(), None, None).unwrap();
            let mut dst = wrap_pixels(&output, &mut bytes, None, None).unwrap();
            conversion.draw(&mut src, &mut dst).unwrap();
        }
        conversion
            .planes
            .iter()
            .map(|(plane, _)| {
                let offset = plane.y as usize * stride + plane.x as usize;
                bytes[offset..]
                    .chunks(stride)
                    .take(plane.height as usize)
                    .flat_map(|row| &row[..plane.width as usize])
                    .copied()
                    .collect()
            })
            .collect()
    }

    #[test]
    fn yuva_uses_straight_color_before_subsampling() {
        let planes = render_planes(AV_PIX_FMT_YUVA420P);
        let check = |channel: usize, expected: &[u8]| {
            let actual = &planes[channel];
            assert_eq!(actual.len(), expected.len());
            assert!(
                actual
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(*b) <= 1),
                "{actual:?}"
            );
        };
        check(0, &[63, 172, 16, 63, 172, 16, 80, 16, 32]);
        // Red and green contribute equally to chroma despite different opacity.
        // The bottom row repeats, averaging the muted pixel with transparent black.
        // The lone blue corner is replicated at both odd edges.
        check(1, &[72, 128, 118, 240]);
        check(2, &[133, 128, 143, 118]);
        assert_eq!(planes[3], [255, 64, 0, 255, 64, 0, 64, 0, 1]);
    }

    #[test]
    fn yuv_without_alpha_still_composites_over_black() {
        let planes = render_planes(AV_PIX_FMT_YUV420P);
        assert!(planes[0][1].abs_diff(55) <= 1);
        assert!(planes[1][0].abs_diff(104) <= 1);
        assert!(planes[2][0].abs_diff(171) <= 1);
    }

    #[cfg(feature = "metal")]
    #[test]
    fn linear_frames_match_readback_and_outlive_the_exporter() {
        use crate::{SkiaBackend, metal::SkiaMetalCtx};

        let Some(device) = metal_rs::Device::system_default() else {
            return;
        };
        if !device.supports_family(metal_rs::MTLGPUFamily::Apple7) {
            return;
        }
        // Odd sizes exercise the partial last texel, chroma edges and row padding.
        let (w, h) = (67, 45);
        let commands = device.new_command_queue();
        let backend = SkiaMetalCtx::new_with_device(device, commands, w, h).unwrap();
        let (mut source, gpu) = backend.create_skia_surface().unwrap();
        let mut gpu = gpu.unwrap();
        let mut queue = crate::frame_export::ContextQueue {
            lock: None,
            reader: None,
        };
        for (format, matrix) in [
            (AV_PIX_FMT_YUV420P, YuvMatrix::Bt601),
            (AV_PIX_FMT_YUVA420P, YuvMatrix::Bt709),
            (AV_PIX_FMT_YUV422P, YuvMatrix::Bt601),
            (AV_PIX_FMT_YUV444P, YuvMatrix::Bt709),
            (AV_PIX_FMT_NV12, YuvMatrix::Bt709),
            (AV_PIX_FMT_NV21, YuvMatrix::Bt601),
        ] {
            let mut reference =
                PlaneExporter::new(&mut gpu, format, matrix, w as i32, h as i32, None).unwrap();
            let mut linear = PlaneExporter::new(
                &mut gpu,
                format,
                matrix,
                w as i32,
                h as i32,
                Some(backend.command_queue()),
            )
            .unwrap();
            assert!(matches!(linear.target, Target::Linear(_)));
            let draw = |source: &mut Surface, i: u8| {
                source
                    .canvas()
                    .clear(skia_safe::Color::from_argb(182, i * 31, 65, 211));
                let mut paint = Paint::default();
                paint.set_color(skia_safe::Color::RED);
                source
                    .canvas()
                    .draw_rect(Rect::from_xywh(31., 29., 36., 16.), &paint);
            };
            let mut sent = Vec::new();
            for i in 0..6 {
                draw(&mut source, i);
                let frame = linear
                    .export(&mut source, &mut gpu, &mut queue, true)
                    .unwrap();
                if i % 2 == 0 {
                    // Cancellation without an explicit wait must be safe too.
                    drop(frame);
                } else {
                    sent.push((i, frame));
                }
            }
            drop(linear);
            for (i, frame) in sent.into_iter().rev() {
                let frame = frame.wait().unwrap();
                draw(&mut source, i);
                let original = reference
                    .export(&mut source, &mut gpu, &mut queue, false)
                    .unwrap()
                    .wait()
                    .unwrap();
                for (index, (plane, _)) in reference.conversion.planes.iter().enumerate() {
                    let (width, height) = (plane.width as usize, plane.height as usize);
                    assert_eq!(
                        frame.copy_plane(index, width, height),
                        original.copy_plane(index, width, height),
                        "{format:?} plane {index}"
                    );
                }
            }
        }
    }
}
