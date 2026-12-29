# Making videos with fframes

[fframes](https://github.com/dmtrKovalenko/fframes) is a Rust library that renders video from
code. A video is a Rust struct with a `render_frame(frame) -> Svgr` method: for every frame it
returns an SVG tree, built with the `svgr!` macro (SVG markup with `{rust expressions}`).
Scenes split the timeline, `timeline!` and springs animate values, an audio map places sound,
and ffmpeg encodes the result.

## Plan the video

1. Identify the audience, format, main action and mood. Preserve existing art
   direction when editing. Ask only for missing information that affects the result.
2. Follow the user's brief, brand assets and [reference video](design.md#matching-an-existing-video).
   Preserve deliberate pauses, fast cuts or black frames. If the brief leaves the
   style open, choose one visual approach that fits the subject.
3. Decide what the viewer sees first, what moves and where the eye should land.
   For speech or music, map phrases or beats before placing cuts. Save large
   camera moves for changes that benefit from them.
4. Replace the sample artwork and copy. Check that each label is necessary, each
   gesture has room to finish and the subject stays visible. Leave out scene
   counters and progress bars unless the brief calls for them.

See [design](design.md) for layout, typography, color and motion techniques,
[API](api.md) for code, [audio](audio.md) for sound and [3D](3d.md) for 3D shots.

### The video is the Rust crate and `media/`

The Rust crate and its media data define which part of a file plays, when and at what speed,
how a voice syncs with its picture, captions, music, grading and the export settings.
Keep reusable drawing behavior in Rust; timed caption text and per-word enum metadata can
live in VTT/JSON loaded through the same media provider. Put source files into `media/`
as the user gave them.

- Keep all creative edits in the fframes project so `F render` reproduces the video.
  Make changes to text, overlays, cuts, timing, grading and the audio mix in the project.
  Use the bundled starter only for scaffolding and measuring levels. Keep scene code and
  composition in Rust. Do not use external scripts or FFmpeg to compose the video.
- You can inspect files with `ffprobe` and measure sync offsets. For additional deliverables,
  you may use FFmpeg to copy any selection of whole streams from the render into a new file
  without filtering, retiming or re-encoding. Keep the original render intact.
- Footage: make one scene for each spoken segment. `Clip::new("IMG_0926.mov", 19.2..24.7)`
  plays seconds 19.2 to 24.7 of the file. The scene's `fn audio` places the voice recorded
  with it, so picture and voice move together when an earlier scene changes. Inserts and
  picture in picture are clips of the same scene (`.at(1.2)`). `clip.image(&frame, ctx)` gives
  an image: draw it with your own size, crop, transform, filter, mask or shader. To remove a
  phrase, split the clip into two clips. See `references/api.md`.
- Write measured values (the offset between a camera file and an audio recorder) as named
  constants with a comment that says what was measured and in which direction.
- If fframes cannot express something the user asked for, stop and tell the user what was
  asked, which part fframes cannot do, and the closest result that works. Do not work around
  it with an external tool.

## 1. Install

Rust from <https://rustup.rs>, then the system libraries ffmpeg is built with:

```bash
# macOS
brew install pkg-config ffmpeg x264 x265 opus nasm ninja
# Debian / Ubuntu
sudo apt-get install -y yasm nasm ffmpeg libx264-dev libx265-dev libopus-dev libclang-dev clang ninja-build libvpx-dev libasound2-dev
# Arch
sudo pacman -S ninja yasm nasm ffmpeg x264 x265 opus clang
```

On Windows (x86_64) install the MSVC build tools and LLVM (`winget install LLVM.LLVM`, then set
`LIBCLANG_PATH` to `C:\Program Files\LLVM\bin`). A static FFmpeg with the `h264` and `h265` features
is downloaded. For other codecs set `FFMPEG_DIR` to an FFmpeg 9 shared build and add its `bin` to
`PATH`. Details are in the fframes README.

## 2. Create a project

For an existing video, skip scaffolding. Keep its dependency sources, backend and
project commands. For a new desktop video, use the platform default Skia backend.
It provides the native review window on Metal (macOS) or Vulkan (Linux and Windows).
The window is part of the local workflow even when the user only asked for an export.

For a published release, install `cargo-fframes` if needed and create a project.

```bash
curl -fsSL https://raw.githubusercontent.com/dmtrKovalenko/fframes/main/scripts/new-video.sh | FFRAMES_REINSTALL=1 bash -s -- my-video --yes
```

Or use Cargo directly.

```bash
cargo install --locked cargo-fframes &&
  cargo fframes new my-video --format landscape --fps 30 --yes
```

### Local engine checkout

When the user supplies a local engine, use its root directory (the one containing
`fframes/Cargo.toml`). For a standalone project, run this from **outside** that
checkout. Replace the sample path with the actual absolute path.

```sh
cargo fframes new my-video --yes --fframes-path "/absolute/path/to/fframes"
cd my-video
```

This uses the checkout for the engine, Skia renderer and native player. The platform
still selects the GPU backend. Use the matching CLI from the checkout if needed
(`cargo install --locked --path "/absolute/path/to/fframes/cargo-fframes"`).
Creating a video inside the engine workspace can register a new workspace member.
Do that only when adding an in-repository example is intended.

### Project options

Choose `--template single-scene|multi-scene`, `--format landscape|portrait|square|uhd`,
`--fps`, `--title`, `--backend`, `--dir`. The default dependency matches
the installed `cargo-fframes`. Use `--git` only for upstream `main`. Always pass `--yes` so nothing waits for input.

Templates:
- `single-scene` (default): one scene. It adapts to every format; start here for single-shot
  clips, title cards and portrait video.
- `multi-scene`: two scenes. Start here for anything with several scenes; it only accepts
  `landscape` and `uhd`.

The template content is placeholder code that shows the API. Replace its layout, colors,
fonts and decorations with a design made for the video the user asked for.

Use `--backend cpu` for a CPU-only project without the native player. The
[CPU starter](build-and-render.md) sets this flag explicitly. Use it for a new
headless short or a CPU-only request. A noninteractive shell, a local checkout
or a warm CPU build cache is not evidence that the user lacks a desktop.

From the video directory, start `cargo build --release` early so dependencies
compile while you work.

Use `cargo run --release -- <command>` for CPU and GPU work, including frame checks.
The generated project already configures fast release rebuilds. For repeated commands, use
the shell function `F` (short for fframes).

```bash
F() { cargo run --release -- "$@"; }
```

Invoke the function as `F frame 2s`. In a workspace, select the video with `-p <package>`;
add `--bin <name>` if it has several binaries. After building an edit, reuse the binary in
`target/release/` for further checks or runtime argument changes. Run Cargo again after source
or embedded-media edits. Use only the requested checks for a narrow text/layout change;
broaden the review when timing, scenes or audio change.

To try title text in a generated project, run `./target/release/my-video frame 2s --title "Take two"`
with the project's binary name. Save the chosen title as the default in `src/main.rs` once.

## 3. Review the video

Validate video content with the CLI and rendered frames. Skip test harnesses for creative edits.

### Follow live preview comments

On a user's desktop, launch the native preview yourself unless the user opts out.
Run the first command from the video project as soon as the first cut plays. Use
the second for a revision, replacing the time with a point just before the edit.

```sh
cargo run --release -- preview --json
cargo run --release -- preview 8.5s --json
```

For a workspace use `cargo run --release -p <package> -- preview --json`, adding
`--bin <name>` before `--` as needed. Use the project's preview feature if it has one.
Keep the process running in a session you can read. A strip or a printed command
does not give the user a live window.

Tell the user they can right-click to comment, right-drag to draw and press Enter
to submit. Read stdout while the window is open and drain it on exit. Each
`fframes.review` line is a separate submission, even at the same frame.
Use its zero-based frame and inspect any `image_path`. Coordinates start at the
top left in video pixels. If the stream breaks, **Copy all** in the player
recovers submissions while the window is open.

Apply clear edits as comments arrive. Keep the current window available during
review, then verify and open the revised cut. If the user asked only to launch
the player, leave it open for them.

If startup fails, check stderr, the display and the selected binary. Fix the
cause and retry. Distinguish two uses of `--backend cpu`.

- In a **player-enabled binary**, `preview --backend cpu --json` selects the
  window's Skia software renderer. Try it if GPU presentation fails. It cannot
  fix a failure that occurs before the player starts.
- At **project creation**, `cargo fframes new --backend cpu` omits the player.
  If an existing project has a separate preview target or feature, use it and
  keep the export backend intact. The CLI can offer `preview --help` even when
  no player was registered. Look for `.preview(fframes_native_player::cli_preview)`
  in the selected binary.

If a user-visible window is still unavailable, explain the specific limitation
and share a strip or draft render. In a headless session use file checks directly.

### Check the revision

Match checks to the edit. Inspect the resulting PNGs.

- Use `F strip Intro -n 12` for pacing and layout. Set cell size with `--width`.
- Check details at full size with `F frame Intro@end`. Use `--crop x,y,w,h` for a close
  look and `--ids` to identify elements. Use `F onion "Intro@0..Intro@1s" -n 6` for motion.
- Run `F inspect` for layout and media errors. Before delivery, use `F inspect --pops`
  to find sudden changes. Check flagged regions against the intended cuts and entrances.
- Check stderr for shader errors, decode failures and backend fallbacks that `inspect`
  can miss. Use `-v` for encoder details or `-vv` for libav logs. Keep stdout available
  for `--json` by logging with `fframes::log`.
- For an encoded sample, `F render Intro --draft` renders one scene at half resolution.

### Addressing time

`120` (frame), `3.2s`, `500ms`, `1:05.5`, `50%`, `start`, `end`; scenes by struct name, `Intro`
(also matches `IntroScene`, case-insensitive), `#3` (scene index), `Intro[1]` (second scene of
that type); inside a scene `Intro@1.2s`, `Intro@12`, `Intro@50%`, `Intro@end`. Ranges: `a..b`
(end exclusive), `a..`, `..b`, `all`, or a scene name for the whole scene. Separate several
times with commas.

### All commands

| command | use it to |
| --- | --- |
| `timeline` | see scenes, durations, audio tracks and their mix settings |
| `inspect [RANGE] [--every 0.1s \| --all-frames] [--fail-on warning] [--pops]` | find problems without rendering pixels; `--pops` also finds elements that pop in or out |
| `strip [RANGE \| TIMES] -n N [--columns 4] [--width 480] [--crop x,y,w,h]` | review flow and motion in one image |
| `frame TIMES [-o dir] [--svg] [--crop x,y,w,h] [--zoom N] [--ids]` | full-size PNGs (and the laid-out SVG) of chosen frames, sharp crops, labelled elements |
| `onion RANGE -n N` | see a movement's trajectory and easing |
| `svg TIME` | read a frame's final SVG as text (positions, text, colors) |
| `preview [TIME] [--paused] [--mute] [--backend auto\|metal\|vulkan\|cpu] [--json]` | real-time window with sound and live review events |
| `render [RANGE] [-o out.mp4] [--draft]` | encode the video or a part of it (audio cut to match) |
| `audio analyze [RANGE] [--waveform w.png]` | loudness (LUFS), true peak, clipping, silence, per scene |
| `audio at TIMES` | which sounds play at a moment, where in their file and how loud |
| `audio render [RANGE] -o a.wav` | the mix as a WAV file |

### Browser editor

fframes also has a web editor with a timeline and scrubbing, useful when a person wants to
tweak a video interactively. It runs the video compiled to WebAssembly and needs Node.js plus
`wasm-pack`; the setup is the `editor/` folder of the hello-world example in the fframes
repository (<https://github.com/dmtrKovalenko/fframes/tree/main/examples/hello-world>).
Mention it when the user asks for a GUI editor. For watching use `preview`, and for your own
review use the CLI.

## 4. Writing the video

```rust
impl Video for MyVideo<'_> {
    const FPS: usize = 30; const WIDTH: usize = 1920; const HEIGHT: usize = 1080;
    fn duration(&self) -> Duration<'_> { Duration::Auto }            // sum of the scenes
    fn audio(&self) -> AudioMap<'_> { AudioMap::none() }              // see references/audio.md
    fn define_scenes(&self) -> Scenes<'_> { Scenes::from(vec![&self.intro as &dyn Scene, &self.main]) }
    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        fframes::svgr!(<svg xmlns="http://www.w3.org/2000/svg" width={Self::WIDTH} height={Self::HEIGHT}>
            <rect width={Self::WIDTH} height={Self::HEIGHT} fill={BACKGROUND} />
            {ctx.render_scenes(&frame)}
        </svg>)
    }
}
```

- Inside a scene `frame.seconds()` counts from the scene start.
- Default to `frame.animate(fframes::timeline!(...))` directly in `svgr!` attributes for
  motion with fixed values. `svgr!` lifts these animations into cached statics. Define easings
  inline in the timeline, including `Easing::Spring { mass: 1.0, stiffness: 180.0, damping: 20.0 }`;
  named easing constants are optional. Leave the end time off a spring so it settles on its own.
- For motion on a whole-pixel grid, use integer endpoints such as `animate 0_i64 => 1000`.
  The spring can finish once no future swing can change the pixel index. Use floats or
  `Transform` when you want subpixel motion or when one SVG unit spans several pixels.
- For dynamic values or calls outside that optimized pattern (including `animate_loop`),
  construct timelines once on `self` and sample them by reference. Use cached
  `AnimationRuntime` values for starts that change after construction or custom/subframe
  clocks. Camera parameters and shader uniforms can use these APIs too; do not duplicate
  springs or tween interpolation. See `references/design.md` and `references/api.md`.
- Markup without `{}` is cached across frames. Keep decoration literal and put an animated
  opacity on a wrapping `<g opacity={..}>`. Everything under a `transform={..}` is drawn again
  in every frame; write a transform that never changes as a literal to keep the cache.
- `render_frame` runs for every frame on several threads: no panics, file reads or heavy work
  in it. Prepare data in the constructor or a `OnceLock`. Media lookups return `Option`; fall
  back to `Svgr::empty()` instead of `expect`.
- Put every font file in `media/` and refer to it by family name, with a numeric
  `font-weight`.
- Measure text rather than guess: `frame.text_width`, `frame.text_fit(.., TextOverflow::Ellipsis)`,
  `frame.text_break_lines` for paragraphs. `inspect` catches text leaving the canvas, not text
  leaving its own box, so check boxes in a `frame` PNG.
- For subtitles or timed lyrics, read `references/captions.md`: a VTT or JSON track in
  `media/`, one `Captions` component kept on the video, `metadata.typed::<T>()` for
  per-word effects. Never parse JSON or rebuild tracks per frame.
- Camera or phone footage plays through `fframes::Clip` inside scenes (see the rules at the
  top). `frame.video_frame_at(ctx, file, seconds, None)` is one frame of a file (a freeze frame).
- GPU shaders (SkSL or Shadertoy GLSL) run on the Skia backend through `fframes::Shader`; they
  take images and synced video frames as input (green-screen keying, color grading). See
  `references/api.md`.
- 3D shots (products, devices, logos in a material, camera moves through a set) come from
  `fframes::three_d` (feature `3d`), a three.js style scene graph that renders into an `<image>` with SVG below
  and above it. Build the scene once, pose it per frame. See `references/3d.md`.

## 5. Sound

Put audio files in `media/` (compiled in, mono unless `include_media_dir!(.., "media", stereo)`)
or load a folder at runtime with `MediaDirectory`, then place them:

```rust
AudioMap::from([
    AudioTrack::new("music.mp3", Second(0.)..Eof).gain_db(-18.).fade_in(1.).fade_out(2.).duck_under_voice(),
    AudioTrack::new("vo.wav", Second(0.6)..Eof).voice(),
    AudioTrack::new("whoosh.wav", Second(3.1)..Eof).gain_db(-8.),
])
```

Time sound effects from the same constants that drive the animation. Check levels with
`F audio analyze --waveform w.png` (about -14 LUFS integrated for web video, true peak below
-1 dBTP, no unintended silence) and `F audio at 3.1s` for what plays at an event. Then let
the user listen in the same `F preview --json` window.

## 6. Deliver

For a final export, run `F render -o out.mp4` and verify the streams and duration with
`ffprobe -v error -show_entries stream=codec_type,width,height,nb_frames,duration out.mp4`.
Report the output path and duration.

## Troubleshooting

- If a frame panics, rerun the failing command with `RUST_BACKTRACE=1` and check the
  first function of the video's source on the stack.

- Build fails in `ffmpeg-sys-fframes`: a system library from step 1 is missing (`nasm`,
  `pkg-config`, the codec `-dev` packages).
- Build fails in the Skia bindings (`skia-bindings`) with bindgen or libclang errors (Skia
  is only compiled from source when no prebuilt matches, e.g. `metal` and `vulkan` together): point `LIBCLANG_PATH` at a
  working libclang (on macOS Xcode's:
  `export LIBCLANG_PATH=$(xcode-select -p)/Toolchains/XcodeDefault.xctoolchain/usr/lib`).
- Skia bindings fail to compile on macOS 27 / Xcode 27 with ``cannot find type `_Traits` ``
  in `std___hash_table___node_allocator`: only happens when Skia is compiled from source (the
  prebuilt binaries ship their bindings). `skia-bindings` 0.153.3 lacks the bindgen rule
  (rust-skia [#1335](https://github.com/rust-skia/rust-skia/pull/1335)); use one GPU backend so
  the prebuilt download matches, or patch a copy of `skia-bindings-0.153.3` (add
  `"std::__hash_table.*",` after `"std::__tree.*",` in `OPAQUE_TYPES` in
  `build_support/skia_bindgen.rs`) through `[patch.crates-io]`.
- ``can't find crate for `fframes_media_dir_macro` `` on macOS 27 while the file exists: the
  proc macro was linked by an older Rust whose output the macOS 27 loader rejects (a "LINKEDIT
  string pool" error). Update Rust (`rustup update`; 1.98 works) and rebuild.
- Text renders in the wrong font or not at all: `inspect` shows "No match for ... font-family";
  add the font file to `media/` and use its exact family name.
