# Path tracing in fframes

Build a scene once, pose it at the frame timestamp and use the same camera for preview
and final rendering. `Renderer::render` rasterizes. Calling `ray_traced()` on the renderer
selects an offline path tracer. Both can return an image for an SVG layer.

## Choose a backend

| Features on `fframes` | Path tracer | Where intersections run |
| --- | --- | --- |
| `3d` | `TraceBackend::Cpu` | CPU, including WebAssembly |
| `3d`, `wgpu` | `TraceBackend::Compute` | A compute shader traverses the CPU-built hierarchy |
| `ray-query` | Explicit `TraceBackend::RayQuery` | The device builds and traverses native acceleration structures |

The `ray-query` feature includes `3d` and `wgpu`. It makes wgpu's experimental ray query
API available on compatible Metal and Vulkan devices. The default GPU path remains compute.
If you depend on `fframes_three_d` directly, the corresponding features are no features,
`gpu` and `ray-query`.

Use `tracer.device()?` to inspect the adapter and its `software` flag. Use
`tracer.try_render_prepared(&pose, &camera)?` when a missing device, oversized buffer or
readback failure should stop a job. The ordinary render methods can fall back to the CPU.
The path tracer uses a dedicated device and reads back linear pixels. The rasterizer's
shared Vulkan texture path remains available for interactive work.

## Print a frame

This example uses meters, a 50 mm lens and a paper card lit from the side. The lens shift
places the subject at 42% of the width and 52% of the height, measured from the top left.

```rust
use fframes::three_d::*;

fn print_card() -> Option<Pixels> {
    let mut scene = Scene::new().environment(Environment::studio());
    let paper = SheetLayer::diffuse(Spectrum::uniform(0.06), Spectrum::uniform(4.));
    scene.add(
        Node::mesh(Geometry::plane(0.18, 0.11), Material::standard(0xffedcf))
            .optics(Optics::sheet(paper).sheen(0x805c37, 0.55))
            .rotate_y(0.4),
    );
    scene.add(
        Node::rect_light(0.16, 0.2, 0xffeacc, 9.)
            .at(-0.22, 0.08, 0.14)
            .rotate_y(2.1),
    );

    let lens = Lens { focal_length_mm: 50., sensor_height_mm: 20.25, f_stop: 4. };
    let camera = lens.camera(0.45)?
        .at(0., 0., 0.45)
        .look_at(Vec3::ZERO)
        .compose(Vec3::ZERO, vec2(0.42, 0.52), 16. / 9.);
    let renderer = Renderer::new(640, 360);
    let pose = RayScene::new(&scene);
    let tracer = renderer.clone().ray_traced()
        .samples(16)
        .bounces(4)
        .aperture(Aperture::polygon(7));
    let mut light = tracer.render_prepared(&pose, &camera);
    let guides = renderer.guide_pass().capture(&pose, &camera, None);
    if !Denoiser::default().filter(&mut light, &guides, None) {
        return None;
    }
    Some(Film::default().print(light))
}
```

In a video, store the scene, renderer and film on the video. Clone the scene to pose each
frame. Convert the printed pixels with `into_image()` and use the image's `href()` in
`svgr!`. For the usual bloom and tone mapping, call `tracer.render(&scene, &camera)`
directly. To grade a rasterized scene with the same film, start from
`renderer.render_linear(&scene, &camera)`. Apply a single display transform after
compositing premultiplied linear light.

## Shape a shot

- **Surface relief.** Use `Texture::from_height` for fine detail. Use
  `Geometry::height_field` or `displacement_map` where the silhouette or cast shadow must
  move. Keep triangle order stable between poses for motion vectors.
- **Paper.** A `SheetLayer` combines absorption and scattering in eight wavelength bands.
  The resulting daylight reflectance and transmission are converted to RGB. Set a
  separate `back_map` for printing on the reverse side.
- **Glass.** Use `Node::optics(Optics::glass(1.5))` on a closed mesh with consistent
  outward winding. The tracer follows up to four nested media. Attenuation specifies the
  fraction of light that survives a given distance. Dispersion distributes samples
  across red, green and blue. Give a slab at least two bounces to cross both faces.
- **Lighting.** Mesh emitters and area lights are visible in reflections. The
  `sun_radius` setting broadens shadows from a shadow-casting directional light.
  Transparent shadow rays follow straight segments. To project concentrated light
  through water, bake a `LightMap` with `CausticPass` and an orthographic beam. The map
  includes direct irradiance, so avoid adding that same lamp twice.
- **Motion.** `render_exposure(Shutter::new(180.), 4, motion)` calls `motion` at four
  offsets in frames. Evaluate the scene at `seconds + offset / fps`. The sample count is
  per moment. To resume a still, advance `sample_offset` and average passes by their
  sample counts before grading.
- **History.** The CPU guide pass follows visible mesh surfaces and optionally one
  reflection. Pass it the previous pose and camera, then supply the previous linear
  frame and guides to the denoiser. Omit history at cuts or when rendering frames out of
  order. Particles are raster sprites and can be composited separately.

## Render the animated example

From the workspace root, render a still with a portable CPU configuration.

```sh
cargo run --release -p fframes --example paper_light \
  --features cli,compile-time-svgtree,3d -- \
  --scale 0.5 --samples 16 --denoise frame 2s
```

For the six-second 4K shot on a Mac with native ray queries and `VideoToolbox`, run

```sh
cargo run --release -p fframes --example paper_light \
  --features cli,compile-time-svgtree,ray-query,videotoolbox -- \
  --native-rays --samples 64 --scale 3 --denoise render -o paper.mp4
```

On Vulkan, omit `videotoolbox` and enable the encoder features for your system.
One 3840 × 2160 linear RGBA frame takes about 127 MiB. The example processes at most
two video frames concurrently by default. Set `--frame-jobs 1` to reduce memory use.
The GPU traces a tile at a time and keeps a bounded number of submissions in flight.
