# Benchmarking the CPU renderer

Run from the workspace root. With `--no-default-features` the benchmark builds without
Skia, Vulkan or the native preview window and uses `CpuRenderingBackend`. Omit this
flag to include the GPU backends.

## Complete exports

Time all frames of the ten benchmark projects with the same H.264 preset and CRF.
Run this before and after a change, with the same machine, worker count and input media.

```sh
cargo run --release --locked --no-default-features -p render-bench -- --no-stages --e2e cpu \
  --e2e-frames 99999 --json before.json --out-dir /tmp/before
cargo run --release --locked --no-default-features -p render-bench -- --no-stages --e2e cpu \
  --e2e-frames 99999 --json after.json --compare before.json --out-dir /tmp/after
```

The timer includes rendering, encoding and assembling the video. It excludes the build
and media preparation. The benchmark uses libx264 ultrafast at CRF 23, omits the tracks
from `Video::audio` and keeps tracks from `Scene::audio`. To measure a project with its
own encoder settings and sound, use
`just render-cpu audio-announce --json`. To limit CPU workers, set `FFRAMES_NUM_THREADS`.

## Drawing and color conversion

```sh
cargo run --release --locked --no-default-features -p render-bench -- --stage-engines cpu --e2e none \
  --frames 240 --windows 6 --json stages.json --dump /tmp/cpu-frames
```

The stage timers measure generation, drawing and RGBA to YUV conversion on one thread.
They draw every sampled frame. Complete exports with caching enabled draw the first
two consecutive identical pictures before reusing the warmed pixels. Use
`--check /tmp/cpu-frames` in a second run to compare the first frame of each window.
Add `-e low-poly-art,marketing` to select projects. Run `just e2e cpu` to check the
repository's reference images.

## Headless project builds

`just render-cpu <example>` passes additional arguments to `render`. For the ten
benchmark projects and `ripple`, it builds with `--no-default-features --features renderer`.
For `anamorphic-video`, `captions`, `lottie` and `signal-lab`, `--no-default-features`
is enough. You can use the same build for a frame, a contact sheet or a full export.

```sh
cd examples/audio-announce
cargo run --release --no-default-features --features renderer -- frame 4s -o /tmp/audio.png
cargo run --release --no-default-features --features renderer -- render --fast -o /tmp/audio.mp4
```

Default example builds still include Skia and the player. An explicit `--renderer cpu`
keeps the project's built-in CPU worker and cache settings.

`--fast` works with libx264, libx265 and libvpx-vp9. If the selected encoder is
unsupported, run without the flag. For example, a standalone Linux build of
`low-poly-art` can fall back to MPEG-4 while the benchmark explicitly enables H.264.

## Machine-specific builds

The YUV converter selects AVX2 at runtime on supported x86-64 CPUs. To let Rust also
optimize other code for a local x86-64 Linux host, put the following in the optional,
ignored `.cargo/local.toml`. Native binaries may require instructions absent on other CPUs.

```toml
[target.x86_64-unknown-linux-gnu]
rustflags = ["-C", "target-cpu=native"]
```

The same file can contain `[patch.crates-io]` entries for local renderer checkouts.
With Cargo 1.97 or newer, put `lockfile-path = ".cargo/local/Cargo.lock"` under
`[resolver]` and copy the workspace lockfile there before building without `--locked`
once. Subsequent locked builds use the local lockfile. Moving `.cargo/local.toml`
aside restores the shared workspace configuration.
