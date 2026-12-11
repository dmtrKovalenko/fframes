# Ripple

Two butterfly koi swim a 12-second loop at 1080 × 1350 and 48 fps. When a petal touches the water, an expanding circle reveals the Bézier handles on the fish. A second petal restores the color.

<img alt="Koi swimming in a jade pond" src="../../e2e/snapshots/ripple/0.png" width="270" /> <img alt="A ripple reveals the handles on the koi outlines" src="../../e2e/snapshots/ripple/192.png" width="270" />

## Run it

Run these commands from the workspace root.

| Command                                                              | Result                                     |
| -------------------------------------------------------------------- | ------------------------------------------ |
| `just preview ripple`                                                | Play the loop in the native preview window |
| `just run ripple`                                                    | Start the web editor with live reload      |
| `just render ripple`                                                 | Render and play `examples/ripple/out.mp4`  |
| `cargo run --release -p ripple -- render -o examples/ripple/out.mp4` | Render without opening a player            |
| `cargo run --release -p ripple -- svg 8.19s -o frame.svg`            | Export the second ripple as editable SVG   |

## How it works

- [lib.rs](src/lib.rs) times the two splashes. During each reveal, a circular clip shows a second view of the same moving fish.
- [koi.rs](src/koi.rs) maps points from nose to tail along a turning spine. The fins, scales and markings follow its motion.
- [pond.rs](src/pond.rs) draws the water and lilies, then switches to a drafting grid for the ink view.
- [drawing.rs](src/drawing.rs) converts the curves to typed path segments for native rendering. All elements are composed with `svgr!`.

The example embeds the original synthesized stereo score. It generates the water in Rust, replacing the separate [Unlimited SVG Works](https://unlimited-svg.github.io/) gallery image used in the original. fframes encodes the video and audio together in one pass, without the original film-grain filter.
