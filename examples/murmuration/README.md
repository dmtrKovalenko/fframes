# Seven

A 91-second film about a flock of starlings, in one continuous shot at 1920 × 1080 and 60 fps. A bird leaves a telephone wire, finds seven neighbours, and the camera backs away until ten thousand birds fill the evening. A falcon comes. Night falls, the flock pours into the reeds, and seven birds return to the wires.

The five wires are the lines of a treble staff: E G B D F♯. The birds that land on them are the notes of the tune that runs through the film, and each one plays its own note as it lands.

## Run it

Run these commands from the workspace root.

| Command                                                           | Result                                         |
| ----------------------------------------------------------------- | ---------------------------------------------- |
| `just preview murmuration`                                        | Play the film in the native preview window     |
| `just render murmuration`                                         | Render and play `examples/murmuration/out.mp4` |
| `cargo run --release -p murmuration -- strip -n 24`               | A contact sheet of the whole film              |
| `cargo run --release -p murmuration --bin murmuration-soundtrack` | Synthesize the score again (needs `ffmpeg`)    |

The first command that draws the flock simulates it, which takes about ten seconds. The result (about 330 MB) is kept as `fframes-murmuration.bin` in the temporary directory until the simulation code changes. The file can be deleted at any time.

## How it works

- [score.rs](src/score.rs) is the clock. At 84 beats per minute, a bar of seven beats lasts exactly five seconds. Picture and music use the same constants.
- [flock.rs](src/flock.rs) simulates the birds. Each one keeps its distance from its seven nearest neighbours, flies along with them and stays with them. A weak pull towards a moving, twisting ribbon gives the flock its large shapes. The news of the falcon travels from neighbour to neighbour, and a warned bird opens its wings to turn.
- [camera.rs](src/camera.rs) moves one camera from the wire to the sky and back. It never turns, it only moves and shifts its film.
- [birds.rs](src/birds.rs) draws a starling as a few flat shapes from far away, and with feathers and speckles from near.
- [scenery.rs](src/scenery.rs) prints the evening like a woodblock: graded washes, flat shapes and the grain of the wood.
- [soundtrack.rs](src/bin/soundtrack.rs) synthesizes the strings, the harp, the drums and the birds. The noise of the wings follows the simulation.

The seven neighbours come from the starlings of Rome: M. Ballerini et al., [Interaction ruling animal collective behavior depends on topological rather than metric distance](https://doi.org/10.1073/pnas.0711437105), PNAS 2008. They measured that a bird interacts with six to seven neighbours on average, however far away these are.

The font is IM FELL Double Pica by Igino Marini, under the [SIL Open Font License](OFL.txt).
