//! 3D scenes for fframes, with an API after three.js. fframes re-exports this crate as
//! `fframes::three_d` with its `3d` feature: `fframes = { features = ["3d", "wgpu"] }`.
//!
//! A [`Scene`] holds [`Node`]s in a hierarchy: meshes, lights, particles and groups. A
//! [`Camera`] looks at the scene. A [`Renderer`] makes an image of both for an `<image>`
//! element in the `svgr!` tree of a frame. Regular SVG can go below and above it.
//!
//! The renderer has 4x multisampling and physically based materials: metal and roughness,
//! clearcoat and specular antialiasing. A procedural studio or an HDR panorama lights the
//! scene. The renderer draws soft shadows, planar reflections ([`Reflector`]), transparency,
//! additive glows and particles. It also has fog, depth of field, motion blur, bloom and
//! ACES tone mapping.
//!
//! The default renderer is a multithreaded software rasterizer. It runs on all backends:
//! CPU, Skia and the wasm editor. The `wgpu` feature of fframes (the `gpu` feature of this
//! crate) renders with wgpu on Vulkan, Metal or DX12, see [`Renderer::gpu`]. The two paths
//! use the same shading. On average, a GPU frame differs from the CPU frame by less than
//! one 8-bit step. Without a usable GPU, the CPU renders.
//!
//! A backend can share its GPU, see `fframes::shared_gpu`. The Skia Vulkan backend does
//! this with its `wgpu` feature. [`Renderer::render`] then renders on that device into a
//! texture that Skia draws. The 3D image stays on the GPU until the encoder.
//!
//! A texture can show fframes content: [`Texture::from_image`] of
//! `ctx.render_svgr(svgr, width, height)` puts an svgr tree on a surface, and a 3D render is
//! an image for the next svgr tree. So svgr and 3D nest to any depth. On the shared GPU the
//! svgr image stays a texture too, and the GPU makes its mipmap levels.
//!
//! Units are meters and radians. Colors as hex numbers or `&str` are sRGB.
//!
//! For a physical camera, [`Lens::camera`] sets the field of view and depth of field
//! from the focal length, sensor height, f-stop and focus distance. [`Camera::compose`]
//! places a world point anywhere in the frame. [`Camera::rays`] reverses the projection.
//!
//! # Path tracing
//!
//! [`Renderer::ray_traced`] renders the same mesh scene with secondary rays for
//! reflections, transmission, shadows and indirect light. It returns an image
//! for the same SVG layer. See [`raytracing`] for backend selection, setup and
//! a complete example of printing a linear frame.
//!
//! | Shot | API |
//! | --- | --- |
//! | Focus and lens shift | [`Lens`], [`Camera::compose`], [`Aperture`] |
//! | Shutter timing and motion blur | [`Shutter`], [`PathTracer::render_exposure`] |
//! | Paper, thin ink layers, glass and water | [`Optics`], [`SheetLayer`], [`Spectrum`] |
//! | Surface relief | [`Texture::from_height`], [`Geometry::displacement_map`] |
//! | Soft boxes and focused light | [`Node::rect_light`], [`CausticPass`] |
//! | Reconstruction and grading | [`GuidePass`], [`Denoiser`], [`LinearFrame`], [`Film`] |
//!
//! # Example
//!
//! ```rust,ignore
//! use fframes::three_d::*;
//! use fframes::{FFramesContext, Frame, Svgr, Video, svgr};
//!
//! struct Spin {
//!     scene: Scene,
//!     cube: NodeId,
//!     renderer: Renderer,
//! }
//!
//! impl Spin {
//!     fn new() -> Self {
//!         let mut scene = Scene::new().environment(Environment::studio());
//!         let cube = scene.add(Node::mesh(
//!             Geometry::rounded_box(1.0, 1.0, 1.0, 0.08, 4),
//!             Material::metal(0xd4d8e0, 0.25),
//!         ).at(0.0, 0.5, 0.0));
//!         scene.add(Node::mesh(Geometry::floor(20.0, 20.0), Material::shadow_catcher(0.6)));
//!         scene.add(Node::light(Light::sun(Rgb::WHITE, 3.0, vec3(2.0, 5.0, 3.0))));
//!         Self { scene, cube, renderer: Renderer::new(1920, 1080).bloom(Bloom::default()) }
//!     }
//! }
//!
//! // in render_frame
//! let t = frame.seconds();
//! let mut scene = self.scene.clone();
//! scene[self.cube].rotation = euler(0.0, t, 0.0);
//! let camera = Camera::perspective(35.0).orbit(vec3(0.0, 0.5, 0.0), 5.0, 30.0, 15.0);
//! let image = self.renderer.render(&scene, &camera);
//! svgr!(<svg ...><image href={image.href()} x="0" y="0" width="1920" height="1080" /></svg>)
//! ```
//!
//! # Coming from three.js
//!
//! | three.js | `fframes_three_d` |
//! | --- | --- |
//! | `new Mesh(new BoxGeometry(1, 2, 3), new MeshStandardMaterial({ color: 0xff0000 }))` | `Node::mesh(Geometry::cuboid(1.0, 2.0, 3.0), Material::standard(0xff0000))` |
//! | `mesh.position.set(x, y, z)`, `mesh.rotation.set(x, y, z)` | `.at(x, y, z)`, `.euler(x, y, z)` or `scene[id].position = ...` |
//! | `new Group()`, `group.add(mesh)` | [`Node::group`], `scene.add_to(group, node)` |
//! | `metalness`, `roughness`, `emissive`, `emissiveIntensity`, `clearcoat`, `map`, `normalMap`, `normalScale`, `aoMap` | the same names on [`Material`] |
//! | `MeshBasicMaterial`, `ShadowMaterial` | [`Material::unlit`], [`Material::shadow_catcher`] |
//! | `AmbientLight`, `HemisphereLight`, `DirectionalLight`, `PointLight`, `SpotLight` | [`Light`] |
//! | `light.castShadow = true` | [`Light::sun`] or [`Light::with_shadow`] |
//! | `scene.environment = pmrem(RoomEnvironment)` | [`Environment::studio`] |
//! | `RGBELoader` panorama | [`Environment::map`] with [`EnvironmentMap::decode`] |
//! | `scene.fog = new Fog(color, near, far)` | [`Scene::fog`] with [`Fog::Linear`] |
//! | `Reflector` | [`Scene::reflector`] with [`Material::reflection`] |
//! | `camera.position.set(..); camera.lookAt(..)` | `Camera::perspective(fov).at(..).look_at(..)` |
//! | `vector.project(camera)` | [`Camera::project`] |
//! | `GLTFLoader` + `AnimationMixer` | [`Model::from_gltf`] + [`ModelInstance::play`] |
//! | `STLLoader`, `toCreasedNormals` | [`Geometry::from_stl`], [`Geometry::smooth`] |
//! | `VideoTexture` | [`Texture::from_image`] of a decoded video frame, for each frame |
//! | `CanvasTexture` | [`Texture::from_image`] of `ctx.render_svgr(svgr, width, height)` |
//! | `UnrealBloomPass`, `ACESFilmicToneMapping` | [`Bloom`], [`ToneMapping`] |
//! | `Points` | [`Node::particles`] |
//! | `InstancedMesh`, `instanceColor` | [`Node::instanced`] with [`Instances`] |

// Colors are hex numbers as in three.js: `0xff8800`.
#![allow(clippy::unreadable_literal)]
// A texture can hold a wgpu texture. Proving that a texture is `Sync` goes deep into the
// types of wgpu in release builds.
#![recursion_limit = "256"]
// Rasterization and mesh generation index several parallel arrays in one loop.
#![allow(clippy::needless_range_loop, clippy::items_after_statements)]

mod animation;
mod camera;
mod color;
mod environment;
mod exposure;
mod geometry;
mod gltf;
#[cfg(all(feature = "gpu", not(target_arch = "wasm32")))]
mod gpu;
mod lens;
mod light;
mod material;
pub mod math;
pub mod raytracing;
mod render;
mod scene;
mod texture;

pub use animation::{AnimationClip, Channel, Interpolation, Keyframes};
pub use camera::{Camera, Focus};
pub use color::Rgb;
pub use environment::{Environment, EnvironmentMap, SoftBox, Studio};
pub use exposure::{Aperture, Shutter};
pub use geometry::{
    Geometry, Glyph, GlyphShapes, MorphTarget, Shape, SkinWeights, StlError, TextError,
};
pub use gltf::{Model, ModelError, ModelInstance};
pub use lens::{CameraRays, Lens, Ray};
pub use light::{DirectionalLight, Light, PointLight, Shadow, SpotLight};
pub use material::{Blending, Material, Shading, Side};
pub use math::{Aabb, Mat3, Mat4, Quat, Vec2, Vec3, Vec4, deg, euler, euler_deg, vec2, vec3, vec4};
pub use raytracing::{
    CausticPass, Denoiser, Dielectric, GuideFrame, GuidePass, LightMap, Motion, Optics, PathTracer,
    RayHit, RayScene, Sheet, SheetLayer, Spectrum, SurfaceGuide, TraceBackend, TraceDevice,
    TraceError, Transmission,
};
pub use render::{Bloom, Film, Halation, LinearFrame, Pixels, Renderer, ToneCurve, ToneMapping};
pub use scene::{
    Background, Fog, Instances, Mesh, Node, NodeId, Object, Particle, Particles, Reflector, Scene,
    Skin,
};
pub use texture::Texture;
