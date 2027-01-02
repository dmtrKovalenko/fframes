<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="landing/brand/fframes-wordmark-dark.svg" />
    <img alt="fframes" src="landing/brand/fframes-wordmark.svg" width="290" align="bottom" />
  </picture>&emsp;&emsp;<a href="https://trendshift.io/repositories/266160?utm_source=repository-badge&amp;utm_medium=badge&amp;utm_campaign=badge-repository-266160" target="_blank" rel="noopener noreferrer"><img src="https://trendshift.io/api/badge/repositories/266160" alt="fframes on Trendshift" width="180" align="bottom" /></a>
</p>

<p align="center">
  <b>Video vibe coding framework that is actually fast.</b>
</p>

<p align="center">
  <a href="https://crates.io/crates/fframes"><img alt="crates.io" src="https://img.shields.io/crates/v/fframes.svg" /></a>
  <a href="https://docs.rs/fframes"><img alt="docs.rs" src="https://img.shields.io/docsrs/fframes" /></a>
  <a href="https://x.com/fframes_rust"><img alt="@fframes_rust on X" src="https://img.shields.io/badge/X-@fframes__rust-black.svg" /></a>
</p>

https://github.com/user-attachments/assets/9fdfd7b6-121b-4b49-bbf4-6f34d240f3a5

---

## What is it for 

[fframes](https://fframes.studio/) is a Rust framework for rendering videos from code. You can work with an AI agent, preview changes in real time and export the finished video on the GPU.

In our [4K SVG export benchmark](https://fframes.studio/fframes-vs-remotion/), fframes with Skia GPU exported a 10-second animation in 4.07 seconds. Remotion with FFmpeg took 118.68 seconds on the same M4 Max. Each pipeline ran once on this scene.

## Get started 

Start with a skill and ask your favorite AI agent to make something you want. Then iterate.

```sh
npx skills add https://fframes.studio
```

## Here is how your videos composed in the code 

Every frame is an SVG tree returned by a Rust function, written with the `svgr!` macro. From
[examples/hello-world](examples/hello-world/src/hello_world.rs), shortened: a square moves along a timeline and a line
of text prints the current frame.

<details>
<summary><b>Show the code</b></summary>

```rust
impl Video for HelloWorldVideo<'_> {
    const FPS: usize = 30;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;

    fn duration(&self) -> fframes::Duration<'_> {
        fframes::Duration::Seconds(30.)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> fframes::Svgr<'_> {
        fframes::svgr!(
            <svg
                xmlns="http://www.w3.org/2000/svg"
                viewBox="0 0 1920 1080"
                width={ctx.current_video_size.width}
                height={ctx.current_video_size.height}
            >
                <rect
                    x="400"
                    y="400"
                    width="200"
                    height="200"
                    fill="blue"
                    transform={frame.animate(fframes::timeline!(
                        at 0., animate Transform::translate(0, 0) => Transform::translate(200, 480), Easing::Linear,
                        at 2. => 6.0, animate Transform::translate(200, 480) => Transform::translate(750, -400), Easing::Linear,
                        at 6.0 => 10.0, animate Transform::translate(750, -400) => Transform::translate(1310, 480), Easing::Linear,
                    ))}
                />

                <text
                    x="100"
                    y="440"
                    font-family="JetBrains Mono"
                    font-size="74"
                    font-weight="500"
                    fill="#3b5563"
                >
                    {format!("This frame index: {}, second: {:.2}", frame.index, frame.seconds())}
                </text>
            </svg>
        )
    }
}
```

</details>

## Animated GIFs

Run `cargo run --release -- render 2s..6s -o preview.gif` with the CPU or Skia renderer.
In Rust, pass a new `.gif` path to `fframes::render`. Existing files are never replaced.

Select up to 10 seconds. The GIF samples up to 30 frames per second and preserves lower
rates. At 60 FPS, `120..360` and `2s..6s` both export 120 pictures over four seconds.
An explicit `RenderOptions::override_fps` sets the timeline rate before this selection.

The GIF loops forever without audio. It uses FFmpeg’s fixed 256-color palette with
ordered dithering and composites transparency over black. GIF delays use hundredths
of a second. A final delay shorter than 20 ms extends the previous picture instead.
A single picture lasts at least 20 ms.

## Native preview

Play your project with `cargo run --release -- preview`. Click the video to pause, then use
`,` and `.` to step one frame at a time. [See the native player and its controls](fframes-native-player/).

<a href="fframes-native-player/">
  <img src="fframes-native-player/screenshots/fframes-intro.webp" width="800" alt="Native player paused on the GPU scene, above a filmstrip and three audio lanes" />
</a>

<!-- After editing this gallery, run `node scripts/build-examples-index.mjs` to update examples/README.md. -->

<a name="inspiration"></a>

## Examples

Select a poster to watch the video or a project name to browse the source.

- [Motion and launch videos](#motion-and-launch-videos)
- [Shaders and 3D](#shaders-and-3d)
- [Audio and video](#audio-and-video)
- [Animation and rendering](#animation-and-rendering)

From the repository root, use `just preview podcast` for the native player or `just render podcast` to export. For projects with an `editor/editor-bridge` directory, `just run podcast` opens the web editor. Replace `podcast` with a project name below.

Run `just preview-web` to open [Hello World](examples/hello-world/editor/main.tsx) in your browser.
Use `just preview-web shaders` or `just preview-web arm` to try another project.
Its [typed renderer](examples/hello-world/editor/renderer.ts) makes MP4 and WebM directly
from the same [Rust parameters](examples/hello-world/README.md) as the CLI.
The [web SDK guide](fframes-editor/README.md) covers generated forms, custom controls, presets and streaming.

<!-- Keep previews stacked so the gallery fits narrow screens on GitHub. -->

### Motion and launch videos

#### [fframes-intro](examples/fframes-intro)

The 128-second [launch video](https://x.com/0xfflock/status/2104432561200279774) syncs the animation to the beat of the soundtrack.

<a href="https://github.com/user-attachments/assets/9fdfd7b6-121b-4b49-bbf4-6f34d240f3a5">
  <img alt="Watch fframes-intro" src="examples/_previews/fframes-intro.jpg" width="640" />
</a>

#### [signal-lab](examples/signal-lab)

A 24-second motion study with animated product UI, charts and a technical explainer.

<a href="https://github.com/user-attachments/assets/d03e5fe7-4782-4a67-9571-e435ed367477">
  <img alt="Watch signal-lab" src="examples/_previews/signal-lab.jpg" width="640" />
</a>

#### [made-of-motion](examples/made-of-motion)

A 20-second adaptation of a reference film with pixel art, a perspective carousel, thermal shaders and vector ink.

<a href="https://github.com/user-attachments/assets/3c51ccae-3541-4c79-817c-f544cf83e415">
  <img alt="Watch made-of-motion" src="examples/_previews/made-of-motion.jpg" width="480" />
</a>

#### [beta](examples/beta)

Our beta announcement video combines multiple scenes.

<a href="https://github.com/user-attachments/assets/fee736cc-e6e4-4ad6-b2a8-ca2ad287ab53">
  <img alt="Watch beta" src="examples/_previews/beta.jpg" width="640" />
</a>

#### [marketing](examples/marketing)

Our 2021 announcement video with audio visualization.

<a href="https://github.com/user-attachments/assets/963e7f80-e13a-44a2-95de-63684e175006">
  <img alt="Watch marketing" src="examples/_previews/marketing.jpg" width="640" />
</a>

### Shaders and 3D

#### [shaders](examples/shaders)

SVG clips a Shadertoy raymarcher into a card over an SkSL background.

<a href="https://github.com/user-attachments/assets/2a97f8d0-abb9-4b24-9149-cde560b1efcb">
  <img alt="Watch shaders" src="examples/_previews/shaders.jpg" width="640" />
</a>

#### [shader-mode](examples/shader-mode)

A 31-second shader promo with reference audio, a moving panel wall, native preview footage and 18 GPU shader programs, rendered with Skia on Metal or Vulkan.

The preview is silent because the repository omits the soundtrack.

<a href="https://github.com/user-attachments/assets/53bed61f-6478-471b-81c1-125a3054ee18">
  <img alt="Watch shader-mode" src="examples/_previews/shader-mode.jpg" width="640" />
</a>

#### [neon-triangle](examples/neon-triangle)

A minimal shader clip built to make banding and motion artifacts easy to spot.

<a href="https://github.com/user-attachments/assets/8f15791f-0dc4-4589-bec4-c63e4ec0f912">
  <img alt="Watch neon-triangle" src="examples/_previews/neon-triangle.jpg" width="640" />
</a>

#### [paper-light](examples/paper-light)

A folded paper boat moves on water. Geometry, texture, lighting and the sky are built in Rust.
Render a still with the CPU path tracer from the workspace root.

```sh
cargo run --release -p paper-light -- --renderer cpu --scale 0.5 --denoise frame 2s
```

`--renderer gpu` traces in compute shaders. For native Metal or Vulkan ray queries, add
`--features ray-query` and pass `--native-rays` after `--`. On macOS, add `videotoolbox` for
hardware H.264 output. Replace `--scale 0.5` with `--scale 3` and `frame 2s` with
`render -o paper.mp4` for the six-second 4K clip. See the [path tracing guide](fframes-three-d/src/raytracing/README.md).

#### [arm](examples/arm)

In this 37-second GPU-rendered 3D short, a robot spells fframes, drops a letter and picks it up again.

<a href="https://github.com/user-attachments/assets/f752ebc6-6d7c-4304-abb6-27becc64801c">
  <img alt="Watch arm" src="examples/_previews/arm.jpg" width="640" />
</a>

#### [svg-in-3d](examples/svg-in-3d)

A rotating 3D monitor displays an SVG interface with a 3D cube and an SVG logo. All four layers stay on the GPU.

<a href="https://github.com/user-attachments/assets/09432a37-4bd9-42ac-b068-ce92f59695af">
  <img alt="Watch svg-in-3d" src="examples/_previews/svg-in-3d.jpg" width="640" />
</a>

### Audio and video

#### [captions](examples/captions)

Caption presets and custom word highlights using the `Captions` module.

<a href="examples/_previews/captions.png">
  <img alt="Caption presets and custom word highlights" src="examples/_previews/captions.png" width="640" />
</a>

#### [audio-announce](examples/audio-announce)

Animated sound waves and automatic subtitles.

<a href="https://github.com/user-attachments/assets/2b6706b8-562d-41fe-97aa-cc8198980001">
  <img alt="Watch audio-announce" src="examples/_previews/audio-announce.jpg" width="640" />
</a>

#### [podcast](examples/podcast)

An audio visualization for a podcast placeholder video.

<a href="https://github.com/user-attachments/assets/602f32c6-4c4c-4d07-b5e9-da5e9dfe80ad">
  <img alt="Watch podcast" src="examples/_previews/podcast.jpg" width="640" />
</a>

#### [teej-podcast](examples/teej-podcast)

A two-speaker podcast with video and chapter markers.

<a href="https://github.com/user-attachments/assets/fb57ae04-f908-4787-9ef0-bd440d36b1a4">
  <img alt="Watch teej-podcast" src="examples/_previews/teej-podcast.jpg" width="640" />
</a>

#### [anamorphic-video](examples/anamorphic-video)

Decode a clip with non-square pixels at its intended display size. [View the rendered frame](e2e/snapshots/anamorphic-video/50p.png).

### Animation and rendering

#### [hello-world](examples/hello-world)

A minimal video to start with if you want to read the code.

<a href="https://github.com/user-attachments/assets/4731c533-c120-44d0-8022-e09600d0c52f">
  <img alt="Watch hello-world" src="examples/_previews/hello-world.jpg" width="640" />
</a>

#### [tiktok](examples/tiktok)

A vertical video with audio visualization.

<a href="https://github.com/user-attachments/assets/20dda3c9-8c44-4ea9-9663-860527d635be">
  <img alt="Watch tiktok" src="examples/_previews/tiktok.jpg" width="240" />
</a>

#### [lottie](examples/lottie)

An 18-second vertical video with Lottie animations and music synthesized in Rust.

<a href="https://github.com/user-attachments/assets/3736d334-624b-42b5-870d-0afd39cfe3ff">
  <img alt="Watch lottie" src="examples/_previews/lottie.jpg" width="240" />
</a>

#### [conference-splash-screen](examples/conference-splash-screen)

One splash screen per conference talk, rendered in batch.

<a href="https://github.com/user-attachments/assets/066d349e-aad6-4d03-b76b-25ad8ccdf8eb">
  <img alt="Watch conference-splash-screen" src="examples/_previews/conference-splash-screen.jpg" width="640" />
</a>

#### [low-poly-art](examples/low-poly-art)

Animal illustrations with thousands of polygons stress-test the renderer.

<a href="https://github.com/user-attachments/assets/71f0b506-e37b-4e56-8064-b9bbc57cdfad">
  <img alt="Watch low-poly-art" src="examples/_previews/low-poly-art.jpg" width="640" />
</a>

#### [ripple](examples/ripple)

Two butterfly koi circle a pond. A falling petal reveals the Bézier handles that shape the fish, and a second petal brings the color back.

<a href="examples/ripple">
  <img alt="Red and gold koi swimming among water lilies" src="e2e/snapshots/ripple/0.png" width="320" />
</a>

#### [pixel-memory](examples/pixel-memory)

My dog's memorial video generator (totally randomized).

<a href="https://github.com/user-attachments/assets/fdddfc5e-72f2-4e5f-8ebe-892b9025ee1f">
  <img alt="Watch pixel-memory" src="examples/_previews/pixel-memory.jpg" width="640" />
</a>

## Without an agent

```sh
cargo install --locked cargo-fframes
cargo fframes new my-video
cd my-video && cargo run --release -- preview
```

For a project without a GPU, follow the [CPU starter](skills/fframes-video/references/cpu-workflow.md)
to add a timed SVG element and review the result as stills and a short draft.

From this repository, preview any example with `just preview <example>`:

```sh
just preview hello-world
just preview teej-podcast --software-decode
```

With the comment panel closed, press `?` or `F1` to see common shortcuts without
changing playback. Press `Tab` to switch between playback and review. Press `Esc`
or click to close the shortcut sheet.

The preview timeline sits below landscape and square videos and to the left of portrait videos.
The bottom timeline grows into extra vertical space. Hover over its top edge to reveal
the resize handle. Drag to resize the filmstrip and waveforms, or double-click the
edge to restore automatic sizing.
Drag the filmstrip to scrub, or click a scene marker to pause on its first frame. Use `[` and `]`
to jump between scenes and `,` and `.` to step one frame. Press `Space` to play or pause.
Fullscreen keeps the timeline visible. In a window, press `Shift+T` to hide the timeline and
`T` to bring it back.

Right-click the picture to pause and comment, or hold the right button and drag to
draw freehand. Release to type at the starting point. Drag with either button to add
more strokes. Hold Shift while dragging for a rectangle. Switching windows cancels
any drag in progress and keeps completed marks, even in a draft with no text.
To discard the draft and its marks before typing, click outside the input in the preview.
Use `Cmd/Ctrl+Z` to undo text edits and marks in order, and `Cmd/Ctrl+Shift+Z` to redo.
On macOS, use Option with the arrow keys to move by word or paragraph and Command
to move to the ends of lines or the draft. Hold Shift to select as you move.
`Option+Delete` and `Ctrl+W` delete the preceding word. `Cmd+Delete` deletes to
the start of the displayed line and `Ctrl+U` deletes to the previous line break.
Use `Shift+Enter` or `Option+Enter` for a new line. Press `Enter`
or click the arrow to send. The picture stays paused. Press `Esc` to discard a draft.

With the comment panel closed, press `C` to pause and comment at the picture center.
The JSON field `anchor` holds that center or the original right-click position as
`[x, y]` in video pixels. Drawing and undoing marks leave the anchor in place.

During playback and scrubbing, comments and their marks fade in and out within five
seconds on either side of the annotated frame. The window ends at scene boundaries.
A comment made during a crossfade appears only while both scenes overlap. Click a
comment card or an orange timeline marker to open the full note and jump to its frame.
With the panel closed, press `Shift+C` to open the latest comment. The left and right
arrow keys browse comments in submission order, including multiple comments on the
same frame. Use the up and down arrows to scroll within a long comment. Press `Esc`
to close a comment or `Space` to resume playback.

In a terminal, each send shows the note and frame first, followed by the video,
scene, timecode, pin and any annotated PNG. Set `NO_COLOR=1` for plain text. Pipe stdout or use
`preview --json` to receive one flushed JSON line per submission, even while the
window is open. The event starts with `"event":"fframes.review"`, `text` and `frame`.
If present, `image_path` comes next so the agent can open the drawing right away.

After the first submission, click **Copy all** above the timeline or use
`Cmd/Ctrl+Shift+C` to copy every submitted comment for an agent. The clipboard
always contains the JSON lines in submission order, including marks and comments from
other scenes. Unsent drafts stay out of the export. When the button is hidden or covered,
the result shows briefly over the picture. In a draft, `Cmd/Ctrl+C` copies only the selected text.
Comments live in memory until the window closes. An agent running a [live review](skills/fframes-video/SKILL.md#follow-live-preview-comments)
should keep reading stdout until the preview exits and process the last lines on exit.
Submitting a comment does not start a new agent turn.
Each event includes the video title, zero-based frame,
FPS, seconds, timecode, overlapping scenes and their local frames, text and annotations.
Anchors, rectangles and freehand stroke `bounds` use video pixels from the top left,
independent of the window size. Bounds give the sampled stroke's `x`, `y`, `width`
and `height`. Inspect the PNG for the shape and direction of a drawing.

Submitting a drawing or selection saves a full-resolution PNG of the frame with that
comment’s marks. Both stdout and **Copy all** include the absolute `image_path`, e.g.
`/tmp/fframes-review/1797216000123456789.png` on Unix. Other platforms use the system
temporary directory. The image stays local after the preview closes. An agent on a
different machine needs a copy of the file. Text-only comments omit `image_path`.
Freehand points stay in memory for playback. The rendered video is unchanged.

To save a review for another machine or a later session, set `FFRAMES_REVIEW_DIR` to
a **new directory** under an existing folder. Choose a location outside your source
tree to avoid committing private notes or frames.

```sh
FFRAMES_REVIEW_DIR="$HOME/take-1" cargo run --release -- preview --paused
```

The player creates `take-1/review.jsonl` and saves annotated PNGs beside it. Each
submitted note gets one JSON line, even when the terminal shows formatted text.
In the file, resolve `image_path` relative to the folder. The live stdout stream
and **Copy all** keep using absolute paths. Close the player before moving the
folder or editing its log. Check the contents before sharing, as each PNG
includes the entire frame.

Each run needs a fresh path. The player never overwrites a session or reloads its
notes. Discarded drafts stay out of the file. If you pipe stdout, keep the reader
open. A send requires both the local file and stdout to succeed. If a send fails,
the draft stays open for retry. Restore a moved folder before trying again.
A reader may receive a line before a final flush fails and see the same comment
ID again on retry.

If the player cannot roll back the last write, it stops accepting sends. Select
the draft text with `Cmd/Ctrl+A`, copy it with `Cmd/Ctrl+C` and paste it somewhere
safe before closing the window. Check the last line of `review.jsonl` and its
image, then start a new session with a fresh path.

On macOS the studio tries VideoToolbox for supported source videos and falls back to software
for unsupported formats. `preview --software-decode` uses the CPU for decoding while keeping
the selected drawing backend. Playback and filmstrip workers release idle source decoders.
The GPU preview draws each scene through Skia directly into the window drawable or swapchain.
The default buffer holds up to four prepared scene trees, and only the frame under the pointer
is prepared while you drag the timeline. Decoders reuse the pixel buffers of frames that no
scene tree holds any more. The native player can also draw through Skia on the CPU, directly
into the window buffer. This is separate from the tiny-skia project backend selected by
`cargo fframes new --backend cpu`.

`cargo fframes new` takes `--template single-scene|multi-scene`, `--format landscape|portrait|square|uhd`, `--fps`,
`--title` and `--backend`. On macOS and Linux (arm64, x86_64) the first build downloads prebuilt Skia and ffmpeg
libraries and takes under a minute on a fast machine; other targets and feature combinations
compile them from source (up to ~20 minutes). Later builds take seconds. To track `main`, install with
`--git https://github.com/dmtrKovalenko/fframes`.

A project generated with `--backend cpu` skips Skia and does not include the `preview` command.
To inspect a frame without the preview window, run:

```sh
cargo fframes new my-cpu-video --backend cpu --yes
cd my-cpu-video && cargo run --release -- frame 1s
```

### Keeping 3D and SVG textures on the GPU

Enable `["3d", "wgpu"]` on `fframes` and select the matching `fframes_skia_renderer` feature.

| Backend | Renderer feature | Context |
| --- | --- | --- |
| Metal on macOS | `metal-wgpu` | `SkiaMetalCtx::new` |
| Vulkan | `wgpu` | `SkiaVulkanCtx::new` |

Skia and wgpu then share a device and queue. Skia can draw a 3D frame directly from its
texture, and a 3D material can sample an SVG rendered by `ctx.render_svgr`. See
[svg-in-3d](examples/svg-in-3d) for nested layers. A caller-supplied Metal queue or
an unavailable shared device uses pixel readback.

Exports, CLI frame previews and native playback select their backend's device on each worker.
GPU windows use that device for nested SVGs and for filmstrip thumbnails with images
or effects. Plain vector thumbnails draw directly into a small raster surface to avoid
a GPU wait. CPU windows keep the pixel fallback.
When using `Previewer` directly, pass `.with_svgr_rasterizer(backend.svgr_rasterizer())`
so nested SVGs and 3D layers use the same device, even during concurrent renders.

For 2D video, the ordinary `metal` feature already supports direct rendering into
VideoToolbox frames. On supported Apple GPUs it also writes packed YUV planes into
shared buffers for software encoders such as x264. These paths are selected automatically.
If VideoToolbox omits a frame, the renderer retries that segment once with the same
settings. A second incomplete result stops the export before the segments are joined.

GPU previews of transparent artwork convert premultiplied pixels to straight RGBA on an
exact-size render target. Small or mostly empty thumbnails can use the CPU conversion
to avoid an extra GPU pass. Opaque backgrounds skip the conversion. Metal previews
on unified memory also support padded rows, including odd widths and portrait sizes.

### Reducing memory during Skia exports

For software encoding, Skia normally schedules up to 1.5 times
`SkiaPipelineConfig::encoder_threads` workers, subject to an estimated 8 GiB budget.
To lower it, chain `.software_encoder_memory_budget(1 << 30)` on the
`SkiaFFramesRenderer` you pass to `.backend(...)`. With eight threads at 1080p,
this 1 GiB budget gives x264 medium three workers instead of twelve.
You can also lower `FFRAMES_NUM_THREADS` when using the default configuration.

The estimate uses the scaled output dimensions and 150 bytes per pixel per encoder,
or 56 for known x264 ultrafast settings (including `codec_params: None` on libx264).
Each segment holds a slot until its encoder closes. The scheduler allows at least
one encoder even if its estimate exceeds the budget. Codec settings, queued frames
and media can push total memory use higher. Segment boundaries, explicit codec options
and hardware encoding stay the same.

## Requirements

[Rust](https://www.rust-lang.org/learn/get-started) and, for working on the editor, [NodeJS](https://nodejs.org/en/download/).
fframes links ffmpeg's libav libraries statically. A prebuilt build that includes x264 and x265 is downloaded for macOS and Linux
(arm64 and x86_64) and Windows (x86_64). Other targets, other codec features and `FFMPEG_FORCE_BUILD=1` compile FFmpeg from source,
which needs the encoders to be installed.

The examples enable `fframes/build-portable` on native non-Windows targets. CI builds the
whole workspace, combining the examples' x264, x265, VPX and Opus features; no published
FFmpeg archive currently matches that combination, so it falls back to a source build.
Without `build-portable`, that build uses `-march=native -mtune=native`. Caching it and
restoring it on a runner with a different CPU can cause `SIGILL` (illegal instruction).
The feature omits those flags for source builds while keeping matching prebuilt downloads
enabled, and also applies to FFmpeg used by the compile-time media macro.

Within this workspace, use the same setting for native builds that will be cached or run on
other machines:

```toml
[target.'cfg(not(any(target_arch = "wasm32", windows)))'.dependencies]
fframes = { workspace = true, features = ["build-portable"] }
```

`build-portable` also enables FFmpeg's source-build support, so the examples exclude Windows
(where FFmpeg can't be compiled from source) and browser targets. Setting `FFMPEG_MARCH` or
`FFMPEG_MTUNE`, even to an empty string, bypasses prebuilt downloads; prefer the feature when
you want portable source fallbacks and prebuilt downloads.

<details>
<summary><b>macOS</b></summary>

```sh
brew install pkg-config ffmpeg x264 x265 opus nasm ninja
```

</details>

<details>
<summary><b>Linux</b></summary>

for debian based distros:
```sh
sudo apt-get install -y yasm nasm ffmpeg libx264-dev libx265-dev libopus-dev libclang-dev clang ninja-build libvpx-dev libasound2-dev
```

for arch based distros:
```sh
sudo pacman -S ninja yasm nasm ffmpeg x264 x265 opus clang
```

for nix users:
```sh
nix-shell
```

</details>

<details>
<summary><b>Windows</b></summary>

Install the MSVC build tools and LLVM (for bindgen). A static FFmpeg with the `h264` and `h265` features is downloaded:

```powershell
winget install LLVM.LLVM
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
```

There are no prebuilt binaries with other codec or hardware features, and compiling FFmpeg from source is not supported on Windows.
For those, point `FFMPEG_DIR` to an FFmpeg 9 shared build, for example from
[BtbN/FFmpeg-Builds](https://github.com/BtbN/FFmpeg-Builds/releases), and leave the codec features off:

```powershell
$env:FFMPEG_DIR = "C:\ffmpeg-n9.0.2-39-g7adfbe40dc-win64-gpl-shared-9.0"
# the ffmpeg DLLs must be reachable when building (proc macros load them) and running
$env:PATH = "$env:FFMPEG_DIR\bin;$env:PATH"
```

</details>

<details>
<summary><b>Codecs</b></summary>

Cargo features of the `fframes` crate choose which codecs and hardware acceleration libraries are linked:

```toml
[dependencies]
# this will enable and try to link libx264 during the build
fframes = { version = "1", features = ["h264", "libav-agree-gpl"] }
```

All the build and linking of codecs and other system libs are leveraging the ffmpeg build system, so for
troubleshooting please refer the [ffmpeg compilation guide](https://trac.ffmpeg.org/wiki/CompilationGuide).

</details>

<details>
<summary><b>Troubleshooting</b></summary>

- **Build fails in `ffmpeg-sys-fframes`:** a system library from the list above is missing (`nasm`, `pkg-config`, the codec packages).
- **Build fails in the Skia bindings with a bindgen or libclang error** (only when Skia is compiled from source, e.g. with
  both `metal` and `vulkan` enabled): point `LIBCLANG_PATH` at a working libclang,
  on macOS Xcode's: `export LIBCLANG_PATH=$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib`.
- **Text renders in the wrong font.** If `inspect` reports `No match for ... font-family`,
  run `cargo run --release -- fonts` in your video project to see registered family names,
  styles and nominal weights. Compare `fonts --json` locally and on the render machine.
  Each face comes from `media` (embedded or loaded at runtime) or `system` (only when
  `RenderOptions::load_system_fonts` is enabled). For reproducible renders, put the font in
  `media/` and use its exact family name. The list cannot tell which face drew a glyph.

</details>

## Working on fframes

Agents working on fframes itself should start from [AGENTS.md](AGENTS.md). For humans, install the
[just](https://github.com/casey/just) command runner and init the repo:

```bash
npm install --global pnpm # the package manager for the nodejs based editor
cargo install --locked just cargo-watch wasm-bindgen-cli wasm-pack
just init-repo
just watch-editor # in a separate terminal, to work on the editor
```

## License

fframes is released under the [MIT License](./LICENSE.txt).
