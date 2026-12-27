# Pelican on a bicycle

A pelican rides along the sea, rings the bell, catches a fish in the air and leaves on the rear wheel. One continuous shot, 12 seconds, 1920 × 1080 at 60 fps, made twice: with fframes, and [without it](without-fframes) on a plain 2D canvas in headless Chromium piped to the `ffmpeg` command. Drawing, timing and sounds are the same.

## Run it

From the workspace root:

| Command                                                      | Result                              |
| ------------------------------------------------------------ | ----------------------------------- |
| `just preview pelican-bicycle`                               | Play it in the native preview       |
| `just render pelican-bicycle`                                | Render `out.mp4` and play it        |
| `node examples/pelican-bicycle/without-fframes/render.mjs`   | Render the canvas version           |

The canvas version needs Node.js with `playwright` and `ffmpeg` on the `PATH`.

## How it works

- [lib.rs](src/lib.rs) holds the events of the story, the camera and the audio tracks. Picture and sound use the same constants.
- [pelican.rs](src/pelican.rs) draws the bird and the bicycle. The knees come from two-bone inverse kinematics between the hip and the turning pedal; springs move the beak, the pouch and the wheelie.
- [seaside.rs](src/seaside.rs) draws the layers around them. Each follows the camera by its depth.
- [make-sounds.py](without-fframes/make-sounds.py) synthesises the sounds in `media/`.
