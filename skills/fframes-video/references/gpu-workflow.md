# GPU and native preview

## Project

For a new video, run [cargo-fframes](full-guide.md#2-create-a-project) from
outside the engine checkout. For an existing project, skip creation.

```sh
cargo fframes new my-video --yes
cd my-video
```

For a local engine, append `--fframes-path "/absolute/path/to/fframes"` to
`cargo fframes new`. Keep the default Skia backend and native player. The CLI
selects Metal on macOS and Vulkan on Linux and Windows. Add `--format`, `--fps`
or [template options](full-guide.md#project-options) as needed.

In a new single-scene project, replace the example in `src/lib.rs`. Set
`duration` and draw each frame in `render_frame` with `svgr!`. Keep the
`.preview(fframes_native_player::cli_preview)` registration in `src/main.rs`.

## Live review

On the desktop, launch the first cut and revisions in your own session unless
the user opts out. On headless GPU jobs, keep Skia and skip to file checks.

```sh
cargo run --release -- preview --json
```

Tell the user they can right-click to comment, right-drag to draw and press
Enter to submit. Handle each `fframes.review` line immediately, even on the
same frame. Inspect any `image_path` and use the zero-based frame. Read through
exit, including final lines. Apply requested edits and reopen just before the
change, for example `cargo run --release -- preview 1.5s --json`.

If startup fails, [diagnose and retry](full-guide.md#follow-live-preview-comments).
If a window remains unavailable, explain why and share a strip.

## Check and export

Check the timing, text and movement. Recheck after edits. Skip the last two
commands for preview-only work.

```sh
cargo run --release -- inspect
cargo run --release -- strip -n 12
cargo run --release -- render -o out.mp4
ffprobe -v error -show_streams out.mp4
```

Verify the streams and duration. In a workspace, add `-p <package>` and any
required `--bin <name>` before Cargo's `--`.
