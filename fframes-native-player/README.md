# fframes native player

Preview a video with sound as you write it. In a project with the native player enabled, run

```sh
cargo run --release -- preview
```

Click the picture or press Space to play or pause. Use the left and right arrows to seek by a second,
or `,` and `.` to step by a frame. While paused, repeated steps count from the last requested frame
even if the picture is still catching up. Drag the timeline or the slider in focus view (`Shift+T`)
to scrub. A review comment stays pinned to the picture you see.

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

Hover over the studio time display to see the exact frame number. Scroll up to go back or down
to go forward. Scrolling pauses playback and steps one frame per scroll line.
On X11, a simulated wheel click can send two lines.

```sh
cargo run --release -p made-of-motion -- preview --paused 10.75s
```

<img width="720" src="screenshots/made-of-motion.webp" alt="Made of Motion paused on frame 258 with an orange playhead over the filmstrip and audio waveform" />

[Rust API and keyboard shortcuts](https://docs.rs/fframes_native_player/)
