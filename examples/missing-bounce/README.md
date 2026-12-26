# The Missing Bounce

The dot crosses its target while it still has speed. fframes calculates a time after which even the largest remaining swing is too small to change the stored progress.

## Record a new voice

The [recording script](RECORDING.md) gives the spoken lines and their times in the [reference video](The-Missing-Bounce.mp4). The picture runs for 2 minutes 36.283 seconds at 60 fps. You can replace the voice without compiling Rust.

1. Run the following from this directory with FFmpeg and ffprobe installed. Open the music-only picture in your editor. Skip this step if you already have the file.

   ```sh
   mkdir -p output
   ./revoice.sh --music-only output/Music-only.mp4
   ```

2. Record to the picture with headphones. Export only your voice as a WAV starting at video time zero, including all pauses. Mono or stereo at 48 kHz works well. For separate takes, line them up at the scene starts in the script before exporting. Keep your recordings in the ignored output directory.
3. If you change the words or their timing, edit The-Missing-Bounce.srt before mixing. Then run

   ```sh
   ./revoice.sh output/voice.wav output/Final.mp4
   ```

The script copies the original video stream, drops the guide audio, and mixes your recording with the original score. It embeds the SRT as optional English captions. It accepts a shorter recording, leaves the ending music intact, and refuses longer takes or an existing destination. For an editor-only workflow, mute the reference audio and add your recording and media/score.wav at time zero.

## Edit the animation

This is a standalone Cargo project within the fframes checkout. It uses the [spring implementation at cf41915a](https://github.com/dmtrKovalenko/fframes/tree/cf41915ab35a5349a7f4c16fceafdb5256ea5047), the portable FFmpeg build and libx264. From this directory, run

```sh
mkdir -p output
cargo run --locked --release -- render -o output/Guide.mp4
cargo run --locked --release -- subs > output/Guide.srt
```

For the native preview on macOS, use `cargo run --locked --release --features preview -- preview`.

The animation is in src/lesson.rs. It samples SpringRuntime::solve and reads get_duration. The diagrams slow down, pause, or rewind the spring. The time axis shows the spring's own clock.

The media directory includes nine synthetic British English guide takes made with Sound, the isolated score, fonts and two GitHub source screenshots. You can replace the WAV takes individually. Keep each take within its scene. Picture timing is fixed by TAKE_SECONDS in src/main.rs, independent of WAV length and header format. For a new edit, adjust those times and the scene cues in src/lesson.rs. The text and timing for the generated SRT are in lines.txt. Each row starts with the scene index and two times in the scene clock. Subtract OFFSET for that scene to get seconds from the start of its WAV. A tilde inserts a line break. The revoice script uses the checked-in MP4 and SRT, so update both after editing the picture.

## Reproduce the opening

Install Remotion and run the included script in this directory.

```sh
npm install --prefix output --workspaces=false --ignore-scripts --no-save remotion@4.0.550
NODE_PATH="$PWD/output/node_modules" node reproduce.cjs
```

The script imports the function shown on screen from animation.cjs. It runs the same spring twice at 60 fps. One run uses measureSpring with the default threshold as durationInFrames. The other omits durationInFrames. It saves 781 offsets per run in pixels. Both runs match through frame 380. The timed run holds the target from frame 381 onward, skipping a 12.09 px overshoot on frame 442. The 12.09 px is the size of the omitted bounce. The cut itself moves the dot about 4.46 px. The code graphic is included. On macOS, run python3 code.py with Pillow to regenerate it. The opening uses those samples. The later diagrams use fframes and the analytical curve for the same parameters. Remotion uses JS numbers and fframes accepts f32 parameters.

A 1,000 px move makes Remotion's default threshold of 0.005 equal to 5 px. Its estimate is frame 380. In the untimed run, all frames from 380 through 400 fall within that distance. Frame 401 is 5.28 px out and frame 442 is 12.09 px out. The spring returns within 5 px at frame 501 and stays there. This is a limitation of the duration estimate for this spring. It does not imply that Remotion renders an incorrect trajectory. The Anime.js excerpt illustrates another sampling rule. The film makes no claim of a failure in Anime.js.

- [Remotion 4.0.550 duration cutoff](https://github.com/remotion-dev/remotion/blob/v4.0.550/packages/core/src/spring/index.ts)
- [Remotion 4.0.550 measurement loop](https://github.com/remotion-dev/remotion/blob/v4.0.550/packages/core/src/spring/measure-spring.ts#L94)
- [Anime.js 5.1.0 settling loop](https://github.com/juliangarnier/anime/blob/271ec6787976305647d63cb4d406a8b3ca4fe447/src/easings/spring/index.js#L183)
- [fframes calculation](https://github.com/dmtrKovalenko/fframes/blob/cf41915ab35a5349a7f4c16fceafdb5256ea5047/fframes/src/animation/spring.rs#L67-L93)

## Where the numbers come from

For a weight starting at rest 1,000 pixels below the target, with mass 1, stiffness 2 and damping 1.2, write x for its signed offset in pixels. The restoring force is proportional to −x. The damping force is proportional to −x′, the opposite of the velocity. Newton's law gives

```text
x″ = −2x − 1.2x′
a = 1.2 / 2 = 0.6
w = sqrt(2 − a²) ≈ 1.281
x(t) = −1000 exp(−at) [cos(wt) + (a/w) sin(wt)]
```

Combining the two waves makes the maximum size easier to see.

```text
phase = atan(a/w) ≈ 0.438
A = 1000 sqrt(1 + (a/w)²) ≈ 1104.315 px
x(t) = −cos(wt − phase) × A exp(−at)
```

The first factor is always between −1 and +1. That puts x between the negative and positive versions of the second factor. Set that factor equal to 5 and solve for t. The guarantee starts at ln(A / 5) / a ≈ 8.9959 seconds, or frame 540. The actual samples entered the band for good 39 frames earlier. The 5-pixel calculation is illustrative. The runtime uses its own tighter cutoff and returns 30.201754 seconds for this slow spring. It has no 5-pixel option.

## How fframes handles other springs

For positive mass m, stiffness k and damping c, set a = c / (2m). When k / m > a², the angular frequency is ω = √(k / m − a²). The peak is √(1 + (a / ω)²). The time bound is min(ln(peak / δ), 20.5) / a. Here δ = f32::EPSILON / 8 leaves a safety margin for rounding to one.

Near critical damping the peak bound gets loose. A second bound, (1 + at) exp(−at), is already small enough for rounding when a × t = 20.5. At or above critical damping, fframes uses the critical curve with rate √(k / m) and duration 20.5 / √(k / m).

With zero damping, the spring never settles. Negative damping counts as zero. Invalid mass or stiffness, or any non-finite setting, makes the transition immediate. A final spring with no explicit end uses its natural settling time. An earlier end cuts it short. A later end holds the target after settling.

See [the spring implementation](https://github.com/dmtrKovalenko/fframes/blob/cf41915ab35a5349a7f4c16fceafdb5256ea5047/fframes/src/animation/spring.rs) and [timeline sampling](https://github.com/dmtrKovalenko/fframes/blob/cf41915ab35a5349a7f4c16fceafdb5256ea5047/fframes/src/animation/animation.rs).


## Other libraries and the earlier example

The opening is an opinion. The measured failure in this film concerns one Remotion duration estimate. Other libraries use different definitions of rest.

For the earlier example, the move was from 0 to 1 with mass 1, stiffness 109, damping 6 and zero initial velocity. These results use each library's default settings and 60 fps where relevant.

| Library | Time | Rest criterion |
| --- | ---: | --- |
| Remotion 4.0.550 | 1.68 s | Reports the beginning of a run of samples within 0.5% |
| [react-spring 10.1.2](https://github.com/pmndrs/react-spring/blob/v10.1.2/packages/core/src/SpringValue.ts#L293-L340) | 1.72 s | Position and speed, simulated with 1 ms steps |
| [Motion 15.0.3](https://github.com/motiondivision/motion/blob/v15.0.3/packages/motion-dom/src/animation/generators/spring.ts#L479-L494) | 1.87 s | First qualifying frame by position and speed |
| Anime.js 5.1.0 | 2.76 s | Samples every 20 ms until a 200 ms window falls within 0.05% |
| fframes | 6.02 s | Bounds future swings until stored progress rounds to 1 |

For that faster spring the envelope is approximately 1.044 exp(−3t). It gives 2.55 s at the Anime.js cutoff and 1.78 s at the Remotion cutoff. [Jetpack Compose](https://github.com/androidx/androidx/blob/androidx-main/compose/animation/animation-core/src/commonMain/kotlin/androidx/compose/animation/core/SpringEstimation.kt#L168-L185) also uses an envelope for bouncing springs. It uses a visibility threshold.
