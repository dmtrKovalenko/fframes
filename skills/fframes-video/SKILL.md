---
name: fframes-video
description: >-
  Create, edit, preview, debug and export programmatic videos with fframes in Rust.
  Use for motion graphics, explainers, promos, 3D animation, footage, captions,
  audio mixing and live review of fframes videos.
---

# Making videos with fframes

## Follow live preview comments

**On the user's desktop, always launch the native preview yourself** for the first
playable cut and each revision unless the user opts out. A noninteractive shell
can still open a window.

- **Existing video** — edit in place. Keep its backend, dependencies and project commands.
- **New local video** — run `cargo fframes new my-video --yes`, then `cd my-video`.
  Keep the default Skia GPU backend (Metal on macOS, Vulkan on Linux and Windows).
  Create standalone videos outside the engine checkout. To use the local engine,
  append `--fframes-path "/absolute/path/to/fframes"` to the creation command.
  This selects the engine source and keeps the GPU and player defaults.
- **Headless or explicitly CPU-only** — use the [CPU starter](#new-headless-cpu-short)
  for short CPU renders. It has no native player. Headless GPU renders can still
  use Skia.

For local review, run `cargo run --release -- preview --json` from the video
directory in your own session. Read stdout until the window closes and process
any final lines. Handle each `fframes.review` as it arrives, inspect any
`image_path`, apply the requested edits and reopen near the change. If startup
fails, fix the cause and retry. If no window can open, explain why and show a strip.
See [live review](references/full-guide.md#follow-live-preview-comments)
for workspace commands, CPU projects and annotations.

For [installation](references/full-guide.md#1-install), multiple scenes, Windows
and GPU projects, use the [full guide](references/full-guide.md). Consult
[3D](references/3d.md), [sound](references/audio.md) or [captions](references/captions.md)
as needed.

## Choose the style

Follow the brief, supplied assets and [reference](references/design.md#matching-an-existing-video)
first. Preserve an existing video's look during edits. If style is open, choose a
palette, shapes, framing and pace that fit the intended mood. Make the subject's
action clear through pose, contact and follow-through. Leave out template titles,
progress bars and scene numbers unless requested.

Plan what draws the eye and what changes. Match motion to speech or music when
present. Keep requested text legible. Use the [design guide](references/design.md)
for optional techniques. Keep creative edits in Rust and the project's media.

## New headless CPU short

Set `SKILL` to this file's absolute directory. Use a fresh directory outside the
engine checkout. The starter needs cargo-fframes 1.5.0, Python 3 and a POSIX shell.

The starter encodes one continuous H.264 MP4 with libx264, CRF 16, preset ultrafast,
tune animation, 4 threads, GOP 24, qmin 15, qmax 60, yuv420p, limited range, smpte170m
matrix. Audio is AAC 192 kb/s stereo at 44.1 kHz. A video without audio input is silent.
Keep these defaults unless the brief requires a change. Adjust `EncoderOptions` in
`film/src/main.rs` for overrides, including x264 options such as `crf` in `codec_params`.

1. Run `python3 "$SKILL/scripts/start" 30 4 landscape` with fps, whole seconds and
   format (landscape, portrait, square or uhd). An optional fourth argument embeds audio
   with frame levels or fits silent footage beneath the scene. For a local engine or
   prebuilt dependencies see [build and render](references/build-and-render.md).
2. Write `film/src/scene.rs` using the signature printed by `start`. Return layers
   back to front. Use `svgr!` for [custom shapes](references/cpu.md#svg-example)
   and `backdrop` for one fixed layer. Before computing pixels for `rgba_layer`
   or `soft_layer`, read [CPU pixels](references/cpu.md#pixels).
3. Run `sh "$SKILL/scripts/check"` and inspect `check.jpg` or `proof.png` for
   readability, contact and timing. Recheck after changes. Unless preview-only,
   run `./render.sh` and verify with `ffprobe -v error -show_streams out.mp4`.

### Scene code

Enclose Rust expressions in braces inside `svgr!`, as in
`svgr!(<circle cx={x} cy="120" r="30" fill="#fc0"/>)`.

- Children are quoted text, `String`, `Node`, `Option<Node>` or `Vec<Node>`. A number needs `.to_string()`.
- Ids are shared by the whole frame, so keep them unique. Sizes and radii must stay above 0.
- DM Sans 500 is included. Put other fonts in `film/media/` and use their family name.
- Blur and shadow filters on moving parts are slow. Use gradients or stacked translucent shapes.

| Only when the video needs | Read |
| --- | --- |
| text wrapped or fitted to a box, Lottie, more of the API | `python3 "$SKILL/scripts/ref" api text` (or another heading) |
| pixels computed in code, solid objects | [cpu.md](references/cpu.md) |
| a local engine, prebuilt dependencies, footage, changed audio | [build-and-render.md](references/build-and-render.md) |
| color, type or motion guidance | `python3 "$SKILL/scripts/ref" design` lists the headings |
