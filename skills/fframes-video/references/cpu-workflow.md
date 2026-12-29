# CPU rendering

## Project

**Existing video** — skip creation. Use its own build, review and export commands.

**Multiple scenes or native Windows** — use the [standard CLI](full-guide.md#project-options)
with `--backend cpu`.

**New short** — set `SKILL` to the absolute directory containing `SKILL.md`.
Use cargo-fframes 1.5.0, Python 3.8+ and a POSIX shell in a fresh directory
outside the engine checkout.

```sh
python3 "$SKILL/scripts/start" 30 4 landscape
```

Arguments are fps, whole seconds, format (landscape, portrait, square or uhd)
and optional [audio or silent footage](build-and-render.md#inputs). Append
`--fframes-path "/absolute/path/to/fframes"` for a local engine and
`--lockfile "/path/to/film/Cargo.lock"` for [matching prebuilt dependencies](build-and-render.md#build-reuse).

## Scene

For the starter, write `film/src/scene.rs` with the helpers printed by `start`.
Return layers back to front. Use `backdrop` for one fixed layer. Put Rust
expressions in braces in [SVG](cpu.md#svg-example), as in
`svgr!(<circle cx={x} cy="120" r="30" fill="#fc0"/>)`. Use unique IDs,
positive sizes and `.to_string()` for numeric text. DM Sans 500 is bundled.
Put other fonts in `film/media/`. Read [pixel costs](cpu.md#pixels) before
using `rgba_layer` or `soft_layer`.

## Check and export the starter

From the directory containing `film/`, run `sh "$SKILL/scripts/check"`.
Inspect `check.jpg` or `proof.png` for legibility, contact and timing.
Recheck after edits. For an export, move any existing `out.mp4` aside, then run
`./render.sh` and verify duration and streams with `ffprobe -v error -show_streams out.mp4`.

## Encoder defaults

The starter writes one H.264 MP4 segment with libx264, CRF 16, ultrafast,
animation tuning, 4 threads, GOP 24, qmin 15, qmax 60, yuv420p, limited range
and smpte170m matrix. Optional audio is AAC 192 kb/s stereo at 44.1 kHz.
Change `EncoderOptions` in `film/src/main.rs` only when requested.
