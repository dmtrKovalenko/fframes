---
name: fframes-video
description: >-
  Create, edit, preview, debug and export programmatic videos with fframes in Rust.
  Use for motion graphics, explainers, promos, 3D animation, footage, captions,
  audio mixing and live review of fframes videos.
---

# Making videos with fframes

## Choose one workflow

Keep an existing project's renderer, dependencies and commands unless asked
to switch. Read only the relevant guide.

- **[GPU](references/gpu-workflow.md)** — default for desktop videos.
  Use Skia for GPU effects and headless GPU exports.
- **[CPU](references/cpu-workflow.md)** — explicit CPU requests or headless
  jobs without a usable GPU. The CPU starter has no native player.

`--fframes-path` selects the engine source in either workflow. A local path
or noninteractive shell is no reason to skip desktop review.

## Follow live preview comments

**On the user's desktop, open the native preview yourself** for the first cut
and each revision unless the user opts out. Run `cargo run --release -- preview --json`
and [follow comments](references/gpu-workflow.md#live-review) through exit.
Use the project's player target even with CPU export. If no window can open,
explain why and share a strip or draft.

## Choose the style

Follow the brief, existing art and [supplied reference](references/design.md#matching-an-existing-video).
Choose framing, palette and pace for the intended mood. Plan a focal action,
contact and follow-through. Match speech or music, keep text legible and remove
template decorations. Keep edits in Rust and project media.

Consult [design](references/design.md), [API](references/api.md), [3D](references/3d.md),
[audio](references/audio.md), [captions](references/captions.md) or
[installation](references/full-guide.md#1-install) only as needed.
