---
name: fframes-video
description: >-
  Create, edit, preview, debug and export programmatic videos with fframes in Rust.
  Use for motion graphics, explainers, promos, 3D animation, footage, captions,
  audio mixing and live review of fframes videos.
---

# Making videos with fframes

[fframes](https://github.com/dmtrKovalenko/fframes) is a Rust library that renders video from
code. A video is a Rust struct with a `render_frame(frame) -> Svgr` method: for every frame it
returns an SVG tree, built with the `svgr!` macro (SVG markup with `{rust expressions}`).
Scenes split the timeline, `timeline!` and springs animate values, an audio map places sound,
and ffmpeg encodes the result.

Each project gets a command line (from `fframes::cli`). Use it to render a video,
open the real-time preview window, and look at frames, contact sheets and loudness numbers as
files you can read. Read `references/design.md` before designing, `references/api.md` while
writing code, `references/audio.md` for sound and `references/3d.md` for 3D shots
(`fframes::three_d`).

When matching a supplied video, first follow the reference-analysis guidance in
`references/design.md`. Its cuts, pacing and motion take precedence over design defaults.
Preserve intentional fast edits and black frames.

## IMPORTANT: Plan before you write code

Do not open the template and start animating. First:

1. Pin down the brief: who watches it and where (the platform decides format and length), the
   one thing the viewer must remember, the tone, and the assets that exist (logo, product
   shots, footage, music, voice-over). Ask the user for what is missing and matters.
2. When the video is cut to music or a voice, choose the sound first. Its tempo, beats and
   phrases set the timing of everything else.
3. Plan the motion design first, sync the motion design to the audio beat and flow to make a single
   unique flow: where the elements will appear from, how they will transform, align it with the pace.
   Create a unique motion design for every scene so it looks unique, detailed, and interesting.
   The video shouldn't look like a slide show or presentation, unless the user asks for a slide show.
4. Try to reason about the feeling for the person that is watching the final video need to feel and adjust
   every piece of design & motion you do accordingly: the flow, tempo, beats, motion, and colors.

### No slop

Slop is a video made of default choices: it could be about any product with only the text
changed, and viewers recognise it within a second. Unless the user asks for it, do not ship:

- Template leftovers: the starter layout, colors, font or decorations, placeholder text, fake logos, invented numbers.
- Beat spam: the whole frame zooming, shaking or flashing on every beat. Sync small things to
  the beat (a stroke, a word, a spark) and change the whole frame only at a few cuts.
- One motion for everything: every element fading up 40 px with the same easing and duration.
- Static scenes: one thing appears, holds and fades while nothing else moves.
- Large amount of text: people can't preserve much of a text on a screen, try to limit the text to absolute bare minimum required to represent the thought
- Bottom progressbar of a current scene / video
- Corner text with a current scene number or name

### The video is the Rust crate and `media/`

The Rust crate and its media data define which part of a file plays, when and at what speed,
how a voice syncs with its picture, captions, music, grading and the export settings.
Keep reusable drawing behavior in Rust; timed caption text and per-word enum metadata can
live in VTT/JSON loaded through the same media provider. Put source files into `media/`
as the user gave them.

- Keep all creative edits in the fframes project so `F render` reproduces the video.
  Make changes to text, overlays, cuts, timing, grading and the audio mix in the project.
  Do not use custom scripts or FFmpeg to compose the video or generate Rust code or data tables.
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

Install Rust 1.98 or newer from <https://rustup.rs> for `cargo-fframes`. Check
`rustc --version` and run `rustup update stable` if needed. Install the system libraries below.

```bash
# macOS
brew install pkg-config ffmpeg x264 x265 opus nasm ninja
# Debian / Ubuntu
sudo apt-get install -y build-essential git curl pkg-config clang libclang-dev cmake ninja-build python3 yasm nasm ffmpeg libx264-dev libx265-dev libopus-dev libvpx-dev libfontconfig1-dev libfreetype6-dev libssl-dev libasound2-dev libwayland-dev libxkbcommon-dev libvulkan-dev
# Arch
sudo pacman -S ninja yasm nasm ffmpeg x264 x265 opus clang
```

Windows links a prebuilt FFmpeg 9 shared build instead (set `FFMPEG_DIR` to the unzipped
`ffmpeg-n9.0.2-39-g7adfbe40dc-win64-gpl-shared-9.0` build from BtbN/FFmpeg-Builds, add its `bin` to `PATH`,
install LLVM with `winget install LLVM.LLVM` and set `LIBCLANG_PATH`). Details are in the
fframes README.

## 2. Create a project

For a new project, install or update `cargo-fframes` to get the latest template. Skip setup for existing projects.

```bash
curl -fsSL https://raw.githubusercontent.com/dmtrKovalenko/fframes/main/scripts/new-video.sh | FFRAMES_REINSTALL=1 bash -s -- my-video --yes
```

Or use Cargo directly.

```bash
cargo install --locked cargo-fframes &&
  cargo fframes new my-video --format landscape --fps 30 --yes
```

Options: `--template single-scene|multi-scene`, `--format landscape|portrait|square|uhd`,
`--fps`, `--title`, `--backend`, `--dir`. The project depends on the fframes release that
matches the installed `cargo-fframes`; `--git` uses the repository's `main` branch instead. Always pass `--yes` so nothing waits for input.

Templates:
- `single-scene` (default): one scene. It adapts to every format; start here for single-shot
  clips, title cards and portrait video.
- `multi-scene`: two scenes. Start here for anything with several scenes; it only accepts
  `landscape` and `uhd`.

The template content is placeholder code that shows the API. Replace its layout, colors,
fonts and decorations with a design made for the video the user asked for.

The default Skia backend supports native preview on Metal (macOS) and Vulkan
(Linux and Windows). Use `--backend cpu` for a headless project without Skia.
Start `cargo build --release` early so dependencies compile while you work.

Use `cargo run --release -- <command>` for CPU and GPU work, including frame checks.
The generated project already configures fast release rebuilds. For repeated commands, use
the shell function `F` (short for fframes).

```bash
F() { cargo run --release -- "$@"; }
```

Without a GPU, use `F --renderer skia-cpu frame 2s` in a Skia project, or
`F --renderer cpu strip -n 8` for tiny-skia. Pass the flag on each command, including
`inspect`, `audio` and `render`. Older projects that eagerly create a GPU context in
`main.rs` need the Skia renderer's `cli` feature and
`.renderers(SkiaRenderers::gpu(SkiaPipelineConfig::default()))` in place of that context
and `.backend(...)`. Import `SkiaRenderers` from `fframes_skia_renderer::cli`.
On a headless machine skip the preview window and review strips, frames and an exported clip.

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

Unless the user opts out, open the first cut with `F preview --json`. Start revisions
just before the change, for example `F preview 8.5s --json`. If a window cannot open,
show a strip. In the player, right-click to comment, right-drag to draw and press
Enter to submit.

Keep reading stdout until the window closes, including the last lines on exit, unless
the user only wants the preview launched. Each `fframes.review` line is a separate
comment, even on the same frame. Use its zero-based frame and inspect `image_path`
when present. Coordinates are video pixels from the top left. **Copy all** recovers
comments while the window is open if the stream is unavailable.

Act on clear edit requests as they arrive. Leave the current preview available during
review, then verify and reopen the revised cut.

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
| `preview [TIME] [--paused] [--mute] [--json]` | real-time window with sound and live review events |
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

For original sound effects, synthesize a WAV in `media/`. For example, make a short
tone with a fade at both ends and place `tick.wav` on the timeline in `fn audio`.
Keep timing, layering, gain and the final mix in fframes.

```bash
ffmpeg -f lavfi -i "sine=frequency=880:sample_rate=48000:duration=0.12" -af "afade=t=in:d=0.005,afade=t=out:st=0.02:d=0.1" media/tick.wav
```

Put audio files in `media/` (compiled in, mono unless `include_media_dir!(.., "media", stereo)`)
or load a folder at runtime with `MediaDirectory`, then place them:

```rust
AudioMap::from([
    AudioTrack::new("music.mp3", Second(0.)..Eof).gain_db(-18.).fade_in(1.).fade_out(2.).duck_under_voice(),
    AudioTrack::new("vo.wav", Second(0.6)..Eof).voice(),
    AudioTrack::new("whoosh.wav", Second(3.1)..Eof).gain_db(-8.),
])
```

Import `use fframes::StaticMediaProvider;` wherever you call `MyVideoMedia::prepare()`.
The trait provides the method, including in a separate binary or test.

Inside a scene, `frame.index` starts at zero. For a track that plays from the start of
the video, use `frame.clone().into_global().visualize_audio_frame(input)` so the spectrum
continues across scene cuts. Use the local frame for a track starting with the scene.
Set `smooth_level: 0` for the current frame alone.

Time sound effects from the same constants that drive the animation. Check levels with
`F audio analyze --waveform w.png` (about -14 LUFS integrated for web video, true peak below
-1 dBTP, no unintended silence) and `F audio at 3.1s` for what plays at an event. Then let
the user listen in `F preview` or share a mix from `F audio render -o mix.wav` when headless.

## 6. Deliver

For a final export, run `F render -o out.mp4` and verify the streams and duration with
`ffprobe -v error -show_entries stream=codec_type,width,height,nb_frames,duration out.mp4`.
Report the output path and duration.

## Troubleshooting

- If a frame panics, rerun the failing command with `RUST_BACKTRACE=1` and check the
  first function of the video's source on the stack.

- `undefined reference to x264_encoder_open_163` with `ffmpeg-sys-fframes 9.0.0` means
  the prebuilt FFmpeg expects x264 build 163 (Ubuntu 24.04 has 164). With `libx264-dev`
  installed, run `cargo clean --release -p ffmpeg-sys-fframes` to clear the unpacked archive, then
  `FFMPEG_FORCE_BUILD=1 cargo build --release`. Compiling FFmpeg takes several minutes.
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
