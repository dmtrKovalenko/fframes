use crate::{Aperture, Camera, LinearFrame, Pixels, Renderer, Scene, Shutter};

use super::{RayScene, TraceError};

/// The intersection engines all use the same scene and sample indexing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TraceBackend {
    /// Portable CPU path tracing, also available in the WebAssembly editor.
    Cpu,
    /// A compute shader that traverses the triangle hierarchy on the device.
    Compute,
    /// Native acceleration structures and inline ray queries. Requires the
    /// `ray-query` Cargo feature, a compatible Metal or Vulkan adapter and an
    /// explicit selection here. This opts in to an experimental wgpu API.
    RayQuery,
}

/// The device selected for a strict render, including software Vulkan adapters.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TraceDevice {
    pub backend: TraceBackend,
    /// Graphics API, or `"CPU"` for the CPU renderer.
    pub api: String,
    /// Adapter name, as reported by the driver.
    pub name: String,
    /// True for CPU execution, including a software graphics driver.
    pub software: bool,
}

/// Offline renderer for reflections, indirect light and physically sampled focus.
///
/// Reuse a normal scene and camera. The final image has the same exposure, bloom
/// and tone mapping as a rasterized frame. Each pixel and sample has its own random
/// sequence, independent of the order of rendering frames or tiles.
///
/// ```rust
/// use fframes::three_d::*;
///
/// let scene = Scene::new().environment(Environment::studio());
/// let camera = Camera::perspective(45.).at(0., 0., 3.);
/// let tracer = Renderer::new(640, 360).ray_traced().samples(16).bounces(4);
/// let image = tracer.render(&scene, &camera);
/// ```
///
/// Meshes use the same textures, material sides, vertex colors and shadow flags
/// as the rasterizer. Rays can reflect from any standard material with no planar
/// reflector. The `reflection` slider applies only to the planar raster effect.
/// Particles are screen-space sprites. Render them as a separate layer if needed.
#[derive(Clone, Debug, PartialEq)]
pub struct PathTracer {
    pub(super) renderer: Renderer,
    pub(super) backend: TraceBackend,
    pub(super) samples: u32,
    pub(super) bounces: u32,
    pub(super) seed: u32,
    pub(super) first: u32,
    pub(super) sun_radius: f32,
    pub(super) aperture: Aperture,
}

impl Renderer {
    /// Traces light paths instead of rasterizing the triangles. Starts with
    /// eight samples per pixel and up to four bounces.
    pub fn ray_traced(self) -> PathTracer {
        PathTracer {
            backend: if self.gpu {
                TraceBackend::Compute
            } else {
                TraceBackend::Cpu
            },
            renderer: self,
            samples: 8,
            bounces: 4,
            seed: 0,
            first: 0,
            sun_radius: 0.,
            aperture: Aperture::default(),
        }
    }
}

impl PathTracer {
    /// Selects an engine explicitly. The default follows [`Renderer::gpu`]
    /// and [`Renderer::cpu`]. The ordinary render calls fall back to the CPU
    /// when a device is unavailable. Use [`Self::try_render_prepared`] for
    /// a strict render that reports failures.
    pub fn backend(mut self, backend: TraceBackend) -> Self {
        self.backend = backend;
        self
    }

    /// Resolves the selected device. Does not substitute a different backend.
    pub fn device(&self) -> Result<TraceDevice, TraceError> {
        if self.backend == TraceBackend::Cpu {
            return Ok(TraceDevice {
                backend: self.backend,
                api: "CPU".into(),
                name: "CPU".into(),
                software: true,
            });
        }
        #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
        return Ok(super::gpu::engine(self.backend)?.info.clone());
        #[cfg(not(all(feature = "gpu", not(target_arch = "wasm32"))))]
        Err(TraceError::Unavailable(
            "compile for a native target with the gpu feature".into(),
        ))
    }

    /// Camera samples per pixel and per shutter moment. Zero selects one.
    pub fn samples(mut self, count: u32) -> Self {
        self.samples = count.max(1);
        self
    }

    /// Maximum number of secondary rays along each path, from zero to 32.
    /// At zero, the camera sees emission and explicit lights only.
    pub fn bounces(mut self, count: u32) -> Self {
        self.bounces = count.min(32);
        self
    }

    /// Sets the shape of out-of-focus highlights. Has no effect on a
    /// pinhole or orthographic camera.
    pub fn aperture(mut self, aperture: Aperture) -> Self {
        self.aperture = aperture;
        self
    }

    /// Sets the angular radius in degrees of shadow-casting directional
    /// lights. Zero keeps parallel rays. Use `0.266` for the sun as seen
    /// from Earth or a larger value for broader penumbrae. The intensity
    /// stays constant as the disk grows.
    pub fn sun_radius(mut self, degrees: f32) -> Self {
        self.sun_radius = degrees.clamp(0., 89.).to_radians().tan();
        self
    }

    /// Scrambles the samples. A fixed value keeps the noise stable across frames.
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// Starts a new pass at this sample index. Average equal-length passes in
    /// linear light for a progressive render without repeating previous rays.
    pub fn sample_offset(mut self, first: u32) -> Self {
        self.first = first;
        self
    }

    /// Renders into the image type used by `svgr!`.
    pub fn render(&self, scene: &Scene, camera: &Camera) -> fframes_media::ImageData<'static> {
        self.render_pixels(scene, camera).into_image()
    }

    /// Renders premultiplied sRGB pixels.
    pub fn render_pixels(&self, scene: &Scene, camera: &Camera) -> Pixels {
        self.render_linear(scene, camera).develop(&self.renderer)
    }

    /// Renders linear light before bloom, exposure and tone mapping.
    pub fn render_linear(&self, scene: &Scene, camera: &Camera) -> LinearFrame {
        self.render_prepared(&RayScene::new(scene), camera)
    }

    /// Reuses the same hierarchy for multiple cameras or progressive passes.
    pub fn render_prepared(&self, posed: &RayScene<'_>, camera: &Camera) -> LinearFrame {
        if let Ok(frame) = self.try_render_prepared(posed, camera) {
            return frame;
        }
        if self.backend == TraceBackend::RayQuery
            && let Ok(frame) = self
                .clone()
                .backend(TraceBackend::Compute)
                .try_render_prepared(posed, camera)
        {
            return frame;
        }
        self.render_cpu(posed, camera)
    }

    /// As [`Self::render_prepared`], but returns an error on a missing device,
    /// a scene that exceeds the device limits or a readback failure.
    pub fn try_render_prepared(
        &self,
        posed: &RayScene<'_>,
        camera: &Camera,
    ) -> Result<LinearFrame, TraceError> {
        if self.backend == TraceBackend::Cpu {
            return Ok(self.render_cpu(posed, camera));
        }
        #[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
        return super::gpu::engine(self.backend)?.render(self, posed, camera);
        #[cfg(not(all(feature = "gpu", not(target_arch = "wasm32"))))]
        Err(TraceError::Unavailable(
            "compile for a native target with the gpu feature".into(),
        ))
    }

    /// Traces an exposure with a custom shutter. Offsets are in frames.
    /// Each pose gets a distinct range of path samples. Only the running
    /// average and the current pose are kept in memory.
    pub fn render_exposure(
        &self,
        shutter: Shutter,
        moments: usize,
        mut moment: impl FnMut(f32) -> (Scene, Camera),
    ) -> LinearFrame {
        let mut pass = self.clone();
        shutter.integrate(moments, |index, offset| {
            pass.first = self
                .first
                .wrapping_add(self.samples.wrapping_mul(index as u32));
            let (scene, camera) = moment(offset);
            pass.render_linear(&scene, &camera)
        })
    }

    /// Samples motion and focus together. The closure gets a centered offset
    /// in `-0.5..0.5`, as in [`Renderer::render_motion_blur`].
    pub fn render_motion_blur_linear(
        &self,
        moments: usize,
        moment: impl FnMut(f32) -> (Scene, Camera),
    ) -> LinearFrame {
        self.render_exposure(Shutter::new(360.), moments, moment)
    }

    /// Renders a moving scene for use in an SVG frame.
    pub fn render_motion_blur(
        &self,
        moments: usize,
        moment: impl FnMut(f32) -> (Scene, Camera),
    ) -> fframes_media::ImageData<'static> {
        self.render_motion_blur_linear(moments, moment)
            .develop(&self.renderer)
            .into_image()
    }
}
