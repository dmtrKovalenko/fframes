# fframes native player

Preview a video with sound as you write it. In a project with the native player enabled, run

```sh
cargo run --release -- preview
```

Click the picture or press Space to play or pause. Use the left and right arrows to seek by a second,
or `,` and `.` to step by a frame.

## Inside the player

These windows were captured on macOS with fframes 1.5.0. From the repository root, open each example at the frame shown.

### [Introducing fframes](../examples/fframes-intro/)

Click a scene to jump to its start. The filmstrip lines up with the soundtrack and effects below.

```sh
cargo run --release -p fframes-intro -- preview --paused 24s
```

<img width="900" src="screenshots/fframes-intro.webp" alt="Introducing fframes paused on frame 1440 with scene names, thumbnails and three audio lanes" />

### [Made of Motion](../examples/made-of-motion/)

Drag the playhead to scrub. Right-click the picture to leave a note on a frame.

```sh
cargo run --release -p made-of-motion -- preview --paused 10.75s
```

<img width="720" src="screenshots/made-of-motion.webp" alt="Made of Motion paused on frame 258 with an orange playhead over the filmstrip and audio waveform" />

[Rust API and keyboard shortcuts](https://docs.rs/fframes_native_player/)

## Check a safe area

To check whether captions or other details might sit under a destination player's controls,
set four margins in **left, top, right, bottom** order. Use fractions of the picture's width
or height. For example, leave more space at the right and bottom of a portrait video.

```sh
FFRAMES_PREVIEW_SAFE_AREA=0.06,0.12,0.18,0.24 cargo run --release -p captions-example -- preview --paused
```

This example leaves 6% on the left, 12% at the top, 18% on the right and 24% at the
bottom. Choose the margins for your layout. Each margin must be nonnegative, and
opposite margins must total less than 1.

The preview dims the margins. With the comment panel closed, press `s` to hide or show
the guide. With the variable unset, no guide appears. Review PNGs and exported videos
always omit the guide.
