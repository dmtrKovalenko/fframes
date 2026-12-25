# fframes vs Remotion

```sh
./render-bench/vs-remotion/run.sh
```

One scene, four pipelines: fframes CPU (tiny-skia), fframes + Skia GPU,
Remotion + FFmpeg (`renderMedia`), and Remotion + MediaBunny (`renderMediaOnWeb`).

The scene has 99,000 overlapping circles and 1,000 changing DM Sans digits in
20 panels. Every circle moves and changes color; 10,000 radii animate between
16 and 28 SVG units. The 1000×1000 viewBox stretches to 3840×2160. No filters.
Both implementations use the same animation math. Remotion has one keyed
component with `useCurrentFrame()` per drawable and a memoized parent tree.
This is an SVG overdraw stress test, not a claim about all Remotion videos.

Each pipeline exports one complete **300-frame, 10-second H.264 MP4**, without
audio, after a three-frame warm-up. Timing includes rendering, conversion,
encoder setup, encoding, draining, muxing and writes. Build, media preparation,
browser launch, bundling and warm-up are excluded. MediaBunny writes to OPFS;
copying its completed MP4 to the host is excluded. Output checks run after timing.

Settings: 30 fps, 8 Mbps target, GOP 30, 4:2:0. CPU uses all logical cores and
x264 medium. Skia uses `MaxPerformance`. Remotion + FFmpeg uses 18 tabs, capped
by available logical cores, and its default browser graphics settings. Skia
and Remotion + FFmpeg require hardware VideoToolbox on macOS; elsewhere they
use x264. Native codecs use one thread per segment. MediaBunny uses WebCodecs
`prefer-hardware`, which does not guarantee hardware encoding. Equal bitrate
targets do not guarantee equal quality.

Both fframes backends use 100,000-entry text caches. Skia also uses 100,000
geometry entries with a 51.2 MB budget per generation. GPU runs are skipped
when hardware is unavailable.

## Apple M4 Max

One run per pipeline on the same machine with fast shapes (usvgr 0.46.1).
The final column divides each export time by the Skia GPU time before rounding.

| Pipeline                   | Complete MP4 export | Relative time |
| -------------------------- | ------------------: | ------------: |
| fframes + Skia GPU         |             4.074 s |         1.00× |
| fframes CPU (tiny-skia)    |            81.141 s |        19.92× |
| Remotion + FFmpeg, 16 tabs |           118.680 s |        29.13× |
| Remotion + MediaBunny      |           131.637 s |        32.31× |

[Raw M4 Max results](measurements/m4-max-skia-fast-shapes.json) ·
[4K benchmark chart, file sizes and CSV](https://fframes.studio/fframes-vs-remotion/)

## Apple M5 Max

In the October 2, 2026 run with a different renderer build, fframes + Skia GPU
took 7.225 s, fframes CPU took 69.740 s, Remotion + FFmpeg with 18 tabs took
109.227 s and Remotion + MediaBunny took 121.132 s.
An eight-tab FFmpeg check was faster at 98.759 s.
The FFmpeg browser used default software rasterization with hardware
encoding. MediaBunny’s Chrome reported Metal.

[Raw measurements and source hashes](measurements/m5-max-4k-circles.json)
include the separate `usvgr` optimization used by the host build. To reproduce
that dependency setup, check out the recorded `usvgr` commit beside this repo
and put this in an untracked `.cargo/config.toml` before running:

```toml
[patch.crates-io]
usvgr = { path = "../svgr/crates/usvgr" }
```

Requires Rust, Node.js, ffprobe and Chrome with H.264 WebCodecs support.
Use `--chrome PATH` for MediaBunny, `--ffmpeg-chrome PATH` for FFmpeg, and
`--out DIR` for outputs. Each pipeline has a ten-minute limit. `results.json`
records settings, versions and output metadata; `results.md` shows all four
pipelines. Generated exports are ignored. On macOS the runner prevents idle sleep.
