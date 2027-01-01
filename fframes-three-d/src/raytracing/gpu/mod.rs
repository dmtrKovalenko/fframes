//! Off-screen compute backend. A prepared scene owns immutable device buffers.
//! One tile and one staging buffer are shared across all frames on this device.

mod atlas;
mod pack;
mod query;

use std::sync::{Mutex, OnceLock, PoisonError};

use bytemuck::{Pod, Zeroable};
use glam::Vec4;
use wgpu::util::DeviceExt;

use crate::gpu::read_buffer;
use crate::{Camera, LinearFrame, PathTracer, RayScene, TraceBackend, TraceDevice, TraceError};

use pack::{Config, Data};

const TILE_PIXELS: u32 = 512 * 1024;
const PASS_SAMPLES: u32 = 8;
// Retire a group of submissions while the next one is running. Otherwise
// long exposures can retain thousands of command buffers and uniform uploads.
const GROUP_SAMPLES: u32 = 8 * PASS_SAMPLES;

pub(super) struct Engine {
    pub info: TraceDevice,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    config: wgpu::Buffer,
    output: wgpu::Buffer,
    staging: wgpu::Buffer,
    tile: Mutex<()>,
    atlas: Mutex<Option<atlas::Cached>>,
}

pub(super) struct Uploaded {
    config: Config,
    bindings: wgpu::BindGroup,
    _acceleration: Option<wgpu::Tlas>,
}

pub(super) fn engine(backend: TraceBackend) -> Result<&'static Engine, TraceError> {
    static COMPUTE: OnceLock<Result<Engine, TraceError>> = OnceLock::new();
    static NATIVE: OnceLock<Result<Engine, TraceError>> = OnceLock::new();
    let cell = if backend == TraceBackend::RayQuery {
        &NATIVE
    } else {
        &COMPUTE
    };
    cell.get_or_init(|| Engine::new(backend))
        .as_ref()
        .map_err(Clone::clone)
}

impl Engine {
    fn new(backend: TraceBackend) -> Result<Self, TraceError> {
        let mut descriptor = wgpu::InstanceDescriptor::new_without_display_handle();
        let adapter = if backend == TraceBackend::RayQuery {
            query::adapter(descriptor)?
        } else {
            descriptor.backends = wgpu::Backends::PRIMARY;
            let instance = wgpu::Instance::new(descriptor);
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            }))
            .map_err(|e| TraceError::Unavailable(e.to_string()))?
        };
        let details = adapter.get_info();
        let info = TraceDevice {
            backend,
            api: format!("{:?}", details.backend),
            name: details.name,
            software: details.device_type == wgpu::DeviceType::Cpu,
        };
        let limits = adapter.limits();
        let required_limits = wgpu::Limits {
            max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
            max_buffer_size: limits.max_buffer_size,
            ..wgpu::Limits::default()
        };
        let mut desc = wgpu::DeviceDescriptor {
            label: Some("fframes path tracer"),
            required_limits,
            ..wgpu::DeviceDescriptor::default()
        };
        let (extension, intersection) = if backend == TraceBackend::RayQuery {
            query::enable(&adapter, &mut desc);
            ("enable wgpu_ray_query;\n", include_str!("query.wgsl"))
        } else {
            ("", include_str!("intersect.wgsl"))
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&desc))
            .map_err(|e| TraceError::Unavailable(e.to_string()))?;

        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let source = [
            extension,
            include_str!("types.wgsl"),
            intersection,
            include_str!("texture.wgsl"),
            include_str!("bsdf.wgsl"),
            include_str!("optics.wgsl"),
            include_str!("lights.wgsl"),
            include_str!("trace.wgsl"),
        ]
        .concat();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("fframes path tracer"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("trace"),
            layout: None,
            module: &module,
            entry_point: Some("trace"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(TraceError::Validation(error.to_string()));
        }
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let bytes = u64::from(TILE_PIXELS) * 16;
        let config = buffer(
            "camera",
            size_of::<Config>() as u64,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let output = buffer(
            "tile",
            bytes,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let staging = buffer(
            "linear readback",
            bytes,
            wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        );
        Ok(Self {
            info,
            device,
            queue,
            pipeline,
            config,
            output,
            staging,
            tile: Mutex::new(()),
            atlas: Mutex::new(None),
        })
    }

    fn storage<T: Pod + Zeroable>(
        &self,
        name: &str,
        items: &[T],
    ) -> Result<wgpu::Buffer, TraceError> {
        self.storage_with_usage(name, items, wgpu::BufferUsages::empty())
    }

    fn storage_with_usage<T: Pod + Zeroable>(
        &self,
        name: &str,
        items: &[T],
        extra: wgpu::BufferUsages,
    ) -> Result<wgpu::Buffer, TraceError> {
        // A runtime WGSL array needs at least one element even for an empty scene.
        let zero = T::zeroed();
        let contents = if items.is_empty() {
            bytemuck::bytes_of(&zero)
        } else {
            bytemuck::cast_slice(items)
        };
        let limits = self.device.limits();
        let limit = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        if contents.len() as u64 > limit {
            return Err(TraceError::Limit(format!(
                "{name} requires {} bytes, device limit is {limit}",
                contents.len()
            )));
        }
        Ok(self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(name),
                contents,
                usage: wgpu::BufferUsages::STORAGE | extra,
            }))
    }

    fn upload(&self, scene: &RayScene<'_>) -> Result<Uploaded, TraceError> {
        let native = self.info.backend == TraceBackend::RayQuery;
        let data = Data::new(scene, native);
        let usage = if native {
            wgpu::BufferUsages::BLAS_INPUT
        } else {
            wgpu::BufferUsages::empty()
        };
        let vertices = self.storage_with_usage("vertices", &data.vertices, usage)?;
        let triangles = self.storage("triangles", &data.triangles)?;
        let materials = self.storage("materials", &data.materials)?;
        let lights = self.storage("lights", &data.lights)?;
        let levels = self.storage("mip levels", &data.levels)?;
        let texels = data.texels.upload(self)?;
        let acceleration = if native {
            Some(query::build(&self.device, &self.queue, &data, &vertices)?)
        } else {
            None
        };
        let hierarchy;
        let traversal = if let Some(tlas) = &acceleration {
            tlas.as_binding()
        } else {
            hierarchy = self.storage("hierarchy", &data.nodes)?;
            hierarchy.as_entire_binding()
        };
        let entries = [
            self.config.as_entire_binding(),
            vertices.as_entire_binding(),
            triangles.as_entire_binding(),
            traversal,
            materials.as_entire_binding(),
            lights.as_entire_binding(),
            levels.as_entire_binding(),
            texels.as_entire_binding(),
            self.output.as_entire_binding(),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, resource)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource,
        })
        .collect::<Vec<_>>();
        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let bindings = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("traced scene"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(TraceError::Validation(error.to_string()));
        }
        Ok(Uploaded {
            config: data.config,
            bindings,
            _acceleration: acceleration,
        })
    }

    pub fn render(
        &self,
        tracer: &PathTracer,
        scene: &RayScene<'_>,
        camera: &Camera,
    ) -> Result<LinearFrame, TraceError> {
        let upload = if self.info.backend == TraceBackend::RayQuery {
            &scene.native
        } else {
            &scene.compute
        };
        let uploaded = upload
            .get_or_init(|| self.upload(scene))
            .as_ref()
            .map_err(Clone::clone)?;
        let mut config = uploaded.config.for_view(tracer, camera);
        let [w, h, ..] = config.size;
        let rows =
            (TILE_PIXELS / w).min(self.device.limits().max_compute_workgroups_per_dimension * 8);
        if rows == 0
            || w.div_ceil(8) > self.device.limits().max_compute_workgroups_per_dimension
            || w.checked_mul(h).is_none()
        {
            return Err(TraceError::Limit(format!(
                "cannot dispatch {w} by {h} pixels"
            )));
        }
        let mut data = vec![Vec4::ZERO; w as usize * h as usize];
        for (i, tile) in data.chunks_mut((rows * w) as usize).enumerate() {
            config.size[2] = i as u32 * rows;
            config.size[3] = tile.len() as u32 / w;
            self.render_tile(&uploaded.bindings, config, tile)?;
        }
        LinearFrame::from_rgba(w, h, data).ok_or(TraceError::Readback)
    }

    fn render_tile(
        &self,
        bindings: &wgpu::BindGroup,
        mut config: Config,
        tile: &mut [Vec4],
    ) -> Result<(), TraceError> {
        // No two callers can overwrite the uniforms or staging area mid-tile.
        let _guard = self.tile.lock().unwrap_or_else(PoisonError::into_inner);
        let [first, count, ..] = config.pass;
        let mut completed = 0;
        let mut previous = None;
        let bytes = size_of_val(tile) as u64;
        let submission = loop {
            let batch = (count - completed).min(PASS_SAMPLES);
            config.pass[0] = first.wrapping_add(completed);
            config.pass[1] = batch;
            config.lens[3] = completed as f32;
            self.queue
                .write_buffer(&self.config, 0, bytemuck::bytes_of(&config));
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, bindings, &[]);
                pass.dispatch_workgroups(config.size[0].div_ceil(8), config.size[3].div_ceil(8), 1);
            }
            completed += batch;
            if completed == count {
                encoder.copy_buffer_to_buffer(&self.output, 0, &self.staging, 0, bytes);
                break self.queue.submit([encoder.finish()]);
            }
            let index = self.queue.submit([encoder.finish()]);
            if completed.is_multiple_of(GROUP_SAMPLES)
                && let Some(earlier) = previous.replace(index)
            {
                self.device
                    .poll(wgpu::PollType::Wait {
                        submission_index: Some(earlier),
                        timeout: None,
                    })
                    .map_err(|_| TraceError::Readback)?;
            }
        };
        read_buffer(&self.device, submission, &self.staging, |mapped| {
            let pixels: &[[f32; 4]] = bytemuck::cast_slice(&mapped[..bytes as usize]);
            for (dst, &rgba) in tile.iter_mut().zip(pixels) {
                *dst = Vec4::from_array(rgba);
            }
        })
        .ok_or(TraceError::Readback)
    }
}
