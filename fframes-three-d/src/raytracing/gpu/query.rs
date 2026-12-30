//! Inline hardware ray queries through the Metal and Vulkan wgpu backends.
//! No native handles or unchecked acceleration-structure builds are required.

use wgpu::util::DeviceExt;

use crate::TraceError;

use super::pack::{Data, Vertex};

/// A high-performance adapter can be incapable of inline queries. In
/// particular, a system with DX12 can expose the same card through Vulkan.
pub(super) fn adapter(
    mut descriptor: wgpu::InstanceDescriptor,
) -> Result<wgpu::Adapter, TraceError> {
    if !cfg!(feature = "ray-query") {
        return Err(TraceError::Unavailable(
            "enable the ray-query Cargo feature".into(),
        ));
    }
    let backends = wgpu::Backends::METAL | wgpu::Backends::VULKAN;
    descriptor.backends = backends;
    let instance = wgpu::Instance::new(descriptor);
    pollster::block_on(instance.enumerate_adapters(backends))
        .into_iter()
        .filter(|a| {
            a.features()
                .contains(wgpu::Features::EXPERIMENTAL_RAY_QUERY)
        })
        .min_by_key(|a| match a.get_info().device_type {
            wgpu::DeviceType::DiscreteGpu => 0,
            wgpu::DeviceType::IntegratedGpu => 1,
            wgpu::DeviceType::VirtualGpu | wgpu::DeviceType::Other => 2,
            wgpu::DeviceType::Cpu => 3,
        })
        .ok_or_else(|| {
            TraceError::Unavailable("no Metal or Vulkan adapter supports inline ray queries".into())
        })
}

pub(super) fn enable(adapter: &wgpu::Adapter, desc: &mut wgpu::DeviceDescriptor<'_>) {
    let limits = adapter.limits();
    desc.required_features = wgpu::Features::EXPERIMENTAL_RAY_QUERY;
    desc.required_limits.max_blas_primitive_count = limits.max_blas_primitive_count;
    desc.required_limits.max_blas_geometry_count = 1;
    desc.required_limits.max_tlas_instance_count = 1;
    desc.required_limits
        .max_acceleration_structures_per_shader_stage = 1;
    // SAFETY: Only reached after explicit Cargo and backend opt-in. This
    // acknowledges wgpu's experimental implementation can have soundness bugs.
    // The shader is fixed and the device is private. We only enable ray queries,
    // use validated builds, and retain the top-level structure with the scene.
    desc.experimental_features = unsafe { wgpu::ExperimentalFeatures::enabled() };
}

pub(super) fn build(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    data: &Data,
    vertices: &wgpu::Buffer,
) -> Result<wgpu::Tlas, TraceError> {
    let limits = device.limits();
    let count = data.triangles.len().max(1);
    if count > limits.max_blas_primitive_count as usize || count > u32::MAX as usize / 3 {
        return Err(TraceError::Limit(format!(
            "cannot accelerate {count} triangles"
        )));
    }
    let mut indices = Vec::with_capacity(count * 3);
    for t in &data.triangles {
        indices.extend_from_slice(&t[..3]);
    }
    if indices.is_empty() {
        indices.extend_from_slice(&[0, 1, 2]);
    }
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("ray query indices"),
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::BLAS_INPUT,
    });
    let size = wgpu::BlasTriangleGeometrySizeDescriptor {
        vertex_format: wgpu::VertexFormat::Float32x3,
        vertex_count: data.vertices.len() as u32,
        index_format: Some(wgpu::IndexFormat::Uint32),
        index_count: Some(indices.len() as u32),
        // Evaluate facing and shadow flags per candidate, including mixed meshes.
        flags: wgpu::AccelerationStructureGeometryFlags::empty(),
    };
    let flags = wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE;
    let update_mode = wgpu::AccelerationStructureUpdateMode::Build;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let blas = device.create_blas(
        &wgpu::CreateBlasDescriptor {
            label: Some("posed triangles"),
            flags,
            update_mode,
        },
        wgpu::BlasGeometrySizeDescriptors::Triangles {
            descriptors: vec![size.clone()],
        },
    );
    let mut tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("posed scene"),
        max_instances: 1,
        flags,
        update_mode,
    });
    // Matrices are row-major, with an implicit fourth row. The vertices
    // already include the node, skin and instance transforms.
    let identity = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];
    tlas[0] = Some(wgpu::TlasInstance::new(&blas, identity, 0, 0xff));
    let entry = wgpu::BlasBuildEntry {
        blas: &blas,
        geometry: wgpu::BlasGeometries::TriangleGeometries(vec![wgpu::BlasTriangleGeometry {
            size: &size,
            vertex_buffer: vertices,
            first_vertex: 0,
            vertex_stride: size_of::<Vertex>() as u64,
            index_buffer: Some(&index_buffer),
            first_index: Some(0),
            transform_buffer: None,
            transform_buffer_offset: None,
        }]),
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.build_acceleration_structures([&entry], [&tlas]);
    queue.submit([encoder.finish()]);
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(TraceError::Validation(error.to_string()));
    }
    Ok(tlas)
}
