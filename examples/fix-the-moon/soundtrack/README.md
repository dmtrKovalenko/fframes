# The soundtrack of "Fix the moon"

This crate plays the score and the sound effects of the film from recorded samples. It writes `music.flac` and `effects.flac`, which the film mixes together.

- [score.rs](src/score.rs) is the music. Its tune is the call of the bird: seven notes, and a rest where the eighth belongs. The eighth note comes when the last pebble clicks into the moon.
- [effects](src/effects) places every sound on the picture. Times come from the [clock](../src/clock.rs) of the film, so a key, a wing beat or a falling stone sounds in the frame that shows it.
- [mix.rs](src/mix.rs) has the faders: how loud music and effects are at every moment.
- [master.rs](src/master.rs) measures the loudness like ITU-R BS.1770 and keeps the peaks below the ceiling.

Reverb, a soft layer of air in the wing strokes and low sine tones under the heaviest hits are computed. All other sounds are recordings.

## Play it again

```sh
cargo run --release -p fix-the-moon-soundtrack -- SAMPLES examples/fix-the-moon/media
```

This takes one to three minutes and gives the same two files bit for bit. It needs `ffmpeg`, `fluidsynth` and the two soundfonts below. `SAMPLES` is a folder with these packages, which are not part of this repository:

| Folder in `SAMPLES` | Package                                                                                  | License                       | Used for                                  |
| ------------------- | ---------------------------------------------------------------------------------------- | ----------------------------- | ----------------------------------------- |
| `vsco-1`, `vsco-2`  | npm `@minicut/music-samples-1` and `-2`, 1.0.0 (VSCO 2 CE and VCSL by Versilian Studios) | CC0                           | Strings, winds, brass, bass drum          |
| `piano`             | npm `@kition/resource-instruments-piano` 1.0.0, folder `instruments/piano` (VCSL)        | CC0                           | Piano                                     |
| `tiny-orchestra`    | npm `tiny-orchestra` 0.2.0, folder `samples` (VSCO 2 CE)                                 | CC0                           | Plucked strings, timpani, cymbals         |
| `clackety`          | npm `clackety` 0.2.2, folder `dist/generated`                                            | MIT                           | Keyboards                                 |
| `game-sounds`       | npm `game-sound-effects` 0.2.6, folder `public/sounds`                                   | Package MIT, sounds CC0       | Birds, water, stones, cloth, paper        |
| `asset-library`     | npm `com.mavrodiev.asset-library` 1.4.0, folder `Sounds`                                 | CC0 (the 16 files used)       | Thunder, wind, rain, creaks, room tone    |
| `earshot`           | npm `@storytype/sounds-earshot` 1.6.1, folder `files`                                    | MIT, made from CC0 recordings | Wings, whooshes, leather, glass, footfall |
| `sonic-pi`          | Debian `sonic-pi-samples` 3.2.2                                                          | CC0                           | Rubbed glass, two drums, one boom         |
| (installed)         | Debian `musescore-general-soundfont` 0.2.1                                               | MIT                           | Choir, harp, bells, celesta               |
| (installed)         | Debian `fluid-soundfont-gm` 3.1                                                          | MIT                           | Choir, harp, bells, celesta               |

## Who recorded the sounds

CC0 does not require credit. These people recorded what you hear.

- **Music:** Sam Gossner, Simon Dalzell and Elan Hickler (VSCO 2 CE, VCSL).
- **`game-sounds`:** Kenney (chip-lay-1, impactMining, bookFlip2, cloth1 to cloth4, handleSmallLeather2), OpenGameArt (bird-1, forest-1, breath-2, bubbles, ground_slam, ice-2, leaves, ocean_wave-3, page_turn, pop, sawing-1, splash, swim-1, thunder-1, wing_flap-1) and Freesound (drip, gasp-2, matchstick).
- **`asset-library`,** with the numbers on Freesound: JarredGibb 219499, xkeril 703247, utsuru 183450, beskhu 273870, elliott.klein 189630, NenadSimic 149966, rubberduckie 219836, loganzsound 840628, Kragnour 473864, Fission9 534023, joseph.larralde 352421, Sheyvan 570015, ahriik 508110, ftpalad 119910, LudwigMueller 202612, soundrecorder7 167034.
- **`earshot`:** Joseph Sardin (BigSoundBank), Kinoton, EpicSoundEffects, swidmark, zapsplat.com, egomassive, Electroviolence, CJspellsfish, thatkellytrna, shelbyshark, lorenzgillner, rombart, richwise, qubodup, Fission9, dslrguide, Sadiquecat, Churrumaki, Gee-Jay, martian, Capashen and DJT4NN3R (Freesound), Kenney, Versilian Studios and Karoryfer Samples.

## Notices

The MIT license covers these parts of the soundtrack:

- Mechvibes, Copyright (c) 2026 Hải Nguyễn: Cherry MX Brown, Cherry MX Blue and Topre Purple Hybrid keys
- kbsim, Copyright (c) Thomas Lai: NovelKeys Cream keys
- Clackety, Copyright (c) 2026 Ronan Berder
- earshot, Copyright (c) 2026 Leon Lin
- Fluid (R3) GM SoundFont, Copyright (c) 2000-2002, 2008 Frank Wen, Copyright (c) 2008 Toby Smithe
- MuseScore General SoundFont, Copyright (c) 2018-2021 S. Christian Collins, Copyright (c) 2014-2017 Michael Cowgill, Copyright (c) 2002 Ethan Winer, Copyright (c) 2016 Michael Schorsch

> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
