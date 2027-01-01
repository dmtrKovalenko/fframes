# A single scene without a GPU

For a **new** CPU project, [install the prerequisites](../SKILL.md#1-install)
and run `cargo install --locked cargo-fframes`. Start outside the engine
checkout for a standalone project. For existing projects keep their renderer
and build commands.

```sh
cargo fframes new my-video --backend cpu --yes
cd my-video
F() { cargo run --release -- "$@"; }
F timeline
```

Add `--format portrait` for vertical video or `--fframes-path /path/to/fframes`
for a local checkout on the `new` command. The generated project keeps the
scene in `src/lib.rs`, the CLI in `src/main.rs` and embedded assets in `media/`.

## Try a timed edit

To highlight a tap in a demo, copy [cue.rs](../assets/cue.rs) to `src/cue.rs`.
Add `mod cue;` at module scope in `src/lib.rs`. Inside `render_frame`, insert
this child just before the closing `</svg>` so it draws over the scene.

```rust
{cue::ring(&frame, "tap", (0.25, 0.30), 0.25)}
```

The ring expands and fades over one second, starting at 0.25 seconds. Its
center is 25% across and 30% down the canvas. Give each cue a unique ID.
Adapt the artwork to the brief and remove the template greeting and decoration
before delivery.

## Review without a player

The CPU template has no native player even if `--help` lists `preview`.

```sh
F inspect
F strip -n 8 --width 400 -o proof.png
F frame start,0.5s,1s,1.5s
F render 0..2s --draft -o sample.mp4
```

Use fresh paths for outputs you want to keep. Check `proof.png` for layout and
the PNGs in `frames/` for timing. The ring should appear in the two middle
frames only. Review the half-size draft, repeat the checks after edits and
follow [delivery](../SKILL.md#6-deliver) for the full export.
