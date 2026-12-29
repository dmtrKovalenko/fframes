# CPU starter

Use this starter for headless shorts or explicit CPU-only requests. It always
passes `--backend cpu`, even with `--fframes-path`. On a desktop,
[create a Skia project](full-guide.md#2-create-a-project) and
[launch live review](full-guide.md#follow-live-preview-comments) by default.

## Setup

Follow [installation](full-guide.md#1-install), then run
`cargo install --locked cargo-fframes --version 1.5.0`. Use Python 3.8 or newer and
a POSIX shell. FFmpeg measures audio levels and ffprobe reads footage dimensions.
ImageMagick is optional for the smaller review image.

Set `SKILL` to the absolute path of the installed `fframes-video` directory. Run these
commands in a fresh directory outside the engine repository.

```sh
python3 "$SKILL/scripts/start" 30 4 landscape
# Replace the empty art function in film/src/scene.rs with the scene.
sh "$SKILL/scripts/check"
# Inspect check.jpg or proof.png and repeat the check after edits.
./render.sh
ffprobe -v error -show_entries stream=codec_name,width,height,r_frame_rate,nb_frames,duration out.mp4
```

The CLI supplies the manifest, build script, font and release profile. By default it
uses the published engine matching its version. Append `--fframes-path /path/to/fframes`
to `start` to build against a specific checkout, including unreleased changes.

## Inputs

Pass one file after the format. A WAV, MP3, FLAC, OGG, M4A or AAC file is copied to
`film/media/`. `VOL[i]` holds normalized RMS amplitude for each frame, padded with zeros.
Use it for motion intensity. Check actual cue times for speech. Replacing the recording
or changing the frame rate requires recomputing the levels in `film/src/config.rs`.

For MP4, MOV, MKV, M4V or WebM, keep `film/assets/` with the project. The starter fits
the silent clip by display aspect ratio, with black bars if needed. Use the
[full guide](full-guide.md) for cuts, multiple files, rotation or a synchronized soundtrack.

## Build reuse

`start` creates a project lockfile. To reuse prebuilt dependencies, use the same engine
source, Rust toolchain, features, target, profile and native libraries. On Cargo versions
that support `build.build-dir`, set `CARGO_BUILD_BUILD_DIR` to the warm build directory
and pass `--lockfile /path/to/previous/film/Cargo.lock` to `start`. Use a matching
starter project. A lockfile alone does not provide compiled dependencies.

`check` runs a locked release build into `film/target` and renders a strip with that
binary. Optional arguments set the frame count and cell width, for example
`sh "$SKILL/scripts/check" 12 320`. After deliberately changing dependencies, run
`(cd film && cargo build --release --target-dir target)` once to update the lockfile.

`./render.sh` uses the last checked binary directly. Keep its shared libraries in place.
Recheck after changing source or embedded media. Move `out.mp4` before rendering again.
Each render draws new frames. To save drawing time, put one expensive, invariant layer
in `backdrop(ctx, || vec![...])`. Leave moving objects and camera-dependent layers outside.

The [encoder defaults](../SKILL.md#new-headless-cpu-short) use one libx264 segment. This favors turnaround for short clips and can increase file size.
For overrides, edit `EncoderOptions` in `film/src/main.rs` and recheck. Its fields
include `gop_size`, `qmin`, `qmax`, `color_matrix`, `pixel_format` and `bitrate`.
Set x264 options such as `crf` in `codec_params`.
