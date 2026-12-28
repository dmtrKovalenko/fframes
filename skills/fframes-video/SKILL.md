---
name: fframes-video
description: >-
  Create, edit, preview, debug and export programmatic videos with fframes in Rust.
  Use for motion graphics, explainers, promos, 3D animation, footage, captions,
  audio mixing and live review of fframes videos.
---

# Making videos with fframes

Plan the focal action, format and timing first. For a supplied reference, follow
[Matching an existing video](references/design.md#matching-an-existing-video).
Keep edits in Rust and the project's media so the render is reproducible.

For existing projects, installation, Windows, Skia, multiple scenes or custom formats,
use the [full guide](references/full-guide.md). Preserve existing projects. Consult
[3D](references/3d.md), [sound](references/audio.md) or [captions](references/captions.md)
when needed.

## New headless CPU short

Set `SKILL` to the absolute directory containing this file. Work in a fresh directory
outside the fframes checkout. Use cargo-fframes 1.5.0, Python 3 and a POSIX shell.

1. Run `python3 "$SKILL/scripts/start" 30 4 landscape` with fps, whole seconds and
   format (landscape, portrait, square or uhd). An optional fourth argument embeds audio
   with frame levels or fits silent footage beneath the scene. For a local engine or
   prebuilt dependencies see [build and render](references/build-and-render.md).
2. Design a strong opening, visible change and held payoff. Give the subject room to
   move. Vary scale and framing on key beats. Use lighting and material detail to show
   depth. Keep essential text large, short, high contrast and unobscured.
3. Write `film/src/scene.rs` using the signature printed by `start`. Animate with
   anticipation, impact and follow-through. Derive touching surfaces from one contact
   point, articulate joints and plant feet. Follow the actual speech cues or musical
   accents. Use `svgr!` for custom shapes, `backdrop` for one fixed layer and `rgba_layer`
   for dense pixel work. Look up one topic with `python3 "$SKILL/scripts/ref" api text`
   or `python3 "$SKILL/scripts/ref" cpu depth`.
4. Run `sh "$SKILL/scripts/check"` and inspect `check.jpg` or `proof.png`. Check readability,
   contact and timing. Fix the weakest moment and repeat after changes. Unless preview-only,
   run `./render.sh` and verify the streams and duration with `ffprobe -v error -show_streams out.mp4`.

## Follow live preview comments

For interactive work use the Skia workflow. Unless the user opts out, open the first cut
and [follow review comments](references/full-guide.md#follow-live-preview-comments)
until the window closes. Use a strip if a window cannot open.
