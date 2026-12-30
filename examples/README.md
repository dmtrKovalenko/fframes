<!-- Generated from the Examples section in ../README.md by scripts/build-examples-index.mjs. -->

# Examples

Select a poster to watch the video or a project name to browse the source.

- [Motion and launch videos](#motion-and-launch-videos)
- [Shaders and 3D](#shaders-and-3d)
- [Audio and video](#audio-and-video)
- [Animation and rendering](#animation-and-rendering)

From the repository root, use `just preview podcast` for the native player or `just render podcast` to export. For projects with an `editor/editor-bridge` directory, `just run podcast` opens the web editor. Replace `podcast` with a project name below.

<!-- Keep previews stacked so the gallery fits narrow screens on GitHub. -->

## Motion and launch videos

### [fframes-intro](fframes-intro)

The 128-second [launch video](https://x.com/0xfflock/status/2104432561200279774) syncs the animation to the beat of the soundtrack.

<a href="https://github.com/user-attachments/assets/9fdfd7b6-121b-4b49-bbf4-6f34d240f3a5">
  <img alt="Watch fframes-intro" src="_previews/fframes-intro.jpg" width="640" />
</a>

### [signal-lab](signal-lab)

A 24-second motion study with animated product UI, charts and a technical explainer.

<a href="https://github.com/user-attachments/assets/d03e5fe7-4782-4a67-9571-e435ed367477">
  <img alt="Watch signal-lab" src="_previews/signal-lab.jpg" width="640" />
</a>

### [made-of-motion](made-of-motion)

A 20-second adaptation of a reference film with pixel art, a perspective carousel, thermal shaders and vector ink.

<a href="https://github.com/user-attachments/assets/3c51ccae-3541-4c79-817c-f544cf83e415">
  <img alt="Watch made-of-motion" src="_previews/made-of-motion.jpg" width="480" />
</a>

### [beta](beta)

Our beta announcement video combines multiple scenes.

<a href="https://github.com/user-attachments/assets/fee736cc-e6e4-4ad6-b2a8-ca2ad287ab53">
  <img alt="Watch beta" src="_previews/beta.jpg" width="640" />
</a>

### [marketing](marketing)

Our 2021 announcement video with audio visualization.

<a href="https://github.com/user-attachments/assets/963e7f80-e13a-44a2-95de-63684e175006">
  <img alt="Watch marketing" src="_previews/marketing.jpg" width="640" />
</a>

## Shaders and 3D

### [shaders](shaders)

SVG clips a Shadertoy raymarcher into a card over an SkSL background.

<a href="https://github.com/user-attachments/assets/2a97f8d0-abb9-4b24-9149-cde560b1efcb">
  <img alt="Watch shaders" src="_previews/shaders.jpg" width="640" />
</a>

### [shader-mode](shader-mode)

A 31-second shader promo with reference audio, a moving panel wall, native preview footage and 18 GPU shader programs, rendered with Skia on Metal or Vulkan.

The preview is silent because the repository omits the soundtrack.

<a href="https://github.com/user-attachments/assets/53bed61f-6478-471b-81c1-125a3054ee18">
  <img alt="Watch shader-mode" src="_previews/shader-mode.jpg" width="640" />
</a>

### [neon-triangle](neon-triangle)

A minimal shader clip built to make banding and motion artifacts easy to spot.

<a href="https://github.com/user-attachments/assets/8f15791f-0dc4-4589-bec4-c63e4ec0f912">
  <img alt="Watch neon-triangle" src="_previews/neon-triangle.jpg" width="640" />
</a>

### [paper_light](../fframes/examples/paper_light)

A folded paper boat moves on water. Geometry, texture, lighting and the sky are built in Rust.
Render a still with the CPU path tracer from the workspace root.

```sh
cargo run --release -p fframes --example paper_light \
  --features cli,compile-time-svgtree,3d -- --scale 0.5 --samples 16 --denoise frame 2s
```

For GPU compute, add `wgpu`. For native Metal or Vulkan ray queries, add `ray-query` and
pass `--native-rays` after `--`. On macOS, add `videotoolbox` for H.264 output.
Replace `--scale 0.5` with `--scale 3` and `frame 2s` with `render -o paper.mp4` for the
six-second 4K clip. See the [path tracing guide](../fframes-three-d/src/raytracing/README.md).

The [workspace binary](paper-light) renders the same scene for the visual tests.
Run `just e2e cpu --example paper-light` to compare the boat at [2 seconds](../e2e/snapshots/paper-light/2s.png)
and [4 seconds](../e2e/snapshots/paper-light/4s.png). Use `skia-cpu` or `gpu` to check the Skia backends.

### [arm](arm)

In this 37-second GPU-rendered 3D short, a robot spells fframes, drops a letter and picks it up again.

<a href="https://github.com/user-attachments/assets/f752ebc6-6d7c-4304-abb6-27becc64801c">
  <img alt="Watch arm" src="_previews/arm.jpg" width="640" />
</a>

### [svg-in-3d](svg-in-3d)

A rotating 3D monitor displays an SVG interface with a 3D cube and an SVG logo. All four layers stay on the GPU.

<a href="https://github.com/user-attachments/assets/09432a37-4bd9-42ac-b068-ce92f59695af">
  <img alt="Watch svg-in-3d" src="_previews/svg-in-3d.jpg" width="640" />
</a>

## Audio and video

### [captions](captions)

Caption presets and custom word highlights using the `Captions` module.

<a href="_previews/captions.png">
  <img alt="Caption presets and custom word highlights" src="_previews/captions.png" width="640" />
</a>

### [audio-announce](audio-announce)

Animated sound waves and automatic subtitles.

<a href="https://github.com/user-attachments/assets/2b6706b8-562d-41fe-97aa-cc8198980001">
  <img alt="Watch audio-announce" src="_previews/audio-announce.jpg" width="640" />
</a>

### [podcast](podcast)

An audio visualization for a podcast placeholder video.

<a href="https://github.com/user-attachments/assets/602f32c6-4c4c-4d07-b5e9-da5e9dfe80ad">
  <img alt="Watch podcast" src="_previews/podcast.jpg" width="640" />
</a>

### [teej-podcast](teej-podcast)

A two-speaker podcast with video and chapter markers.

<a href="https://github.com/user-attachments/assets/fb57ae04-f908-4787-9ef0-bd440d36b1a4">
  <img alt="Watch teej-podcast" src="_previews/teej-podcast.jpg" width="640" />
</a>

### [anamorphic-video](anamorphic-video)

Decode a clip with non-square pixels at its intended display size. [View the rendered frame](../e2e/snapshots/anamorphic-video/50p.png).

## Animation and rendering

### [hello-world](hello-world)

A minimal video to start with if you want to read the code.

<a href="https://github.com/user-attachments/assets/4731c533-c120-44d0-8022-e09600d0c52f">
  <img alt="Watch hello-world" src="_previews/hello-world.jpg" width="640" />
</a>

### [tiktok](tiktok)

A vertical video with audio visualization.

<a href="https://github.com/user-attachments/assets/20dda3c9-8c44-4ea9-9663-860527d635be">
  <img alt="Watch tiktok" src="_previews/tiktok.jpg" width="240" />
</a>

### [lottie](lottie)

An 18-second vertical video with Lottie animations and music synthesized in Rust.

<a href="https://github.com/user-attachments/assets/3736d334-624b-42b5-870d-0afd39cfe3ff">
  <img alt="Watch lottie" src="_previews/lottie.jpg" width="240" />
</a>

### [conference-splash-screen](conference-splash-screen)

One splash screen per conference talk, rendered in batch.

<a href="https://github.com/user-attachments/assets/066d349e-aad6-4d03-b76b-25ad8ccdf8eb">
  <img alt="Watch conference-splash-screen" src="_previews/conference-splash-screen.jpg" width="640" />
</a>

### [low-poly-art](low-poly-art)

Animal illustrations with thousands of polygons stress-test the renderer.

<a href="https://github.com/user-attachments/assets/71f0b506-e37b-4e56-8064-b9bbc57cdfad">
  <img alt="Watch low-poly-art" src="_previews/low-poly-art.jpg" width="640" />
</a>

### [ripple](ripple)

Two butterfly koi circle a pond. A falling petal reveals the Bézier handles that shape the fish, and a second petal brings the color back.

<a href="ripple">
  <img alt="Red and gold koi swimming among water lilies" src="../e2e/snapshots/ripple/0.png" width="320" />
</a>

### [pixel-memory](pixel-memory)

My dog's memorial video generator (totally randomized).

<a href="https://github.com/user-attachments/assets/fdddfc5e-72f2-4e5f-8ebe-892b9025ee1f">
  <img alt="Watch pixel-memory" src="_previews/pixel-memory.jpg" width="640" />
</a>
