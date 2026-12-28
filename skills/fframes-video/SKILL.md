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

This section is enough for most shorts. Open a reference only when a line below names it
for something the video needs. Set `SKILL` to the absolute directory containing this file.
Work in a fresh directory outside the fframes checkout. `start` needs cargo-fframes 1.5.0,
Python 3 and a POSIX shell, and stops with an error if one is missing.

The starter already encodes one continuous H.264 MP4: libx264, CRF 16, preset ultrafast,
tune animation, 4 threads, GOP 24, qmin 15, qmax 60, yuv420p, limited range, smpte170m
matrix. Audio is AAC 192 kb/s stereo at 44.1 kHz. A video without audio input is silent.
There is no need to look these up in the engine. To change one, edit `EncoderOptions` in
`film/src/main.rs`: `gop_size`, `qmin`, `qmax`, `color_matrix`, `pixel_format`, `bitrate`,
and x264 options such as `crf` in `codec_params`.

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
   accents. Use `svgr!` for custom shapes and `backdrop` for one fixed layer. Before you
   compute pixels for `rgba_layer`, read [CPU pixels](references/cpu.md), as this is
   where slow renders come from.
4. Run `sh "$SKILL/scripts/check"` and inspect `check.jpg` or `proof.png`. Check readability,
   contact and timing. Fix the weakest moment and repeat after changes. Unless preview-only,
   run `./render.sh` and verify the streams and duration with `ffprobe -v error -show_streams out.mp4`.

### Scene code

`art` returns the layers of frame `i`, back to front. `start` prints the drawing helpers.
Everything else is SVG in `svgr!`, with Rust in braces:

```rust
let k = ((i as f64 - 12.) / 18.).clamp(0., 1.); // 0 to 1 over frames 12..30
let ease = 1. - (1. - k).powi(3);
let bars: Vec<Node> = (0..5).map(|n| rect(200. + 90. * n as f64, 700., 60., 200. * ease + 1., 8., "#fc0")).collect();
svgr!(
    <g opacity={ease} transform={format!("translate({} 540) rotate({})", 960. * ease, 8. * (1. - ease))}>
        <defs>
            <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color="#123"/><stop offset="1" stop-color="#48a"/>
            </linearGradient>
            <clipPath id="card"><rect x="0" y="0" width="600" height="300" rx="24"/></clipPath>
        </defs>
        <rect width="600" height="300" fill="url(#sky)" clip-path="url(#card)"/>
        <path d={format!("M0 0 Q{} 80 200 0", 100. * k)} fill="none" stroke="#fff" stroke-width="6" stroke-linecap="round"/>
        <text x="40" y="90" font-family="DM Sans" font-weight="500" font-size="64" fill="#fff">"Frame " {i.to_string()}</text>
        {bars}
    </g>
)
```

- Children are quoted text, `String`, `Node`, `Option<Node>` or `Vec<Node>`. A number needs `.to_string()`.
- Ids are shared by the whole frame, so keep them unique. Sizes and radii must stay above 0.
- DM Sans 500 is included. Put other fonts in `film/media/` and use their family name.
- Blur and shadow filters on moving parts are slow. Use gradients or stacked translucent shapes.

| Only when the video needs | Read |
| --- | --- |
| text wrapped or fitted to a box, Lottie, more of the API | `python3 "$SKILL/scripts/ref" api text` (or another heading) |
| pixels computed in code, solid objects | [cpu.md](references/cpu.md) |
| a local engine, prebuilt dependencies, footage, changed audio | [build-and-render.md](references/build-and-render.md) |
| a palette, type or motion recipe | `python3 "$SKILL/scripts/ref" design` lists the headings |

## Follow live preview comments

For interactive work use the Skia workflow. Unless the user opts out, open the first cut
and [follow review comments](references/full-guide.md#follow-live-preview-comments)
until the window closes. Use a strip if a window cannot open.
