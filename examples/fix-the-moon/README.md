# Fix the moon

A two-minute film about a swarm of agents, 1920 × 1080 at 30 fps. Someone types `> fix the moon`. The cursor falls out of the terminal and becomes a small glowing bird, which finds the moon in 69 pieces over a flooded plain. The pieces are too heavy for one bird, so it calls seven others, and each of them calls seven more. In the end 117,649 birds put the moon back together.

| In the film                                              | In a swarm of agents                                  |
| -------------------------------------------------------- | ----------------------------------------------------- |
| One prompt, one bird                                     | A request starts one agent                            |
| The bird pulls at a giant stone until its thread snaps   | The task is too big for one context                   |
| Seven birds, and each of them calls seven more           | Agents start subagents, and those start their own     |
| 53 teams, and one small piece for every bird             | A plan with parts that one agent can do               |
| A light goes out, and its neighbours take the thread     | An agent fails, and others take over its work         |
| Stones fall into place, beat after beat                  | Results are merged one after the other                |
| The first bird sets the last pebble, and the moon shines | The agent that got the request finishes it            |
| `done.`, and then `> nice. now the sun`                  | There is always a next request                        |

## Run it

Run these commands from the workspace root.

| Command                                                              | Result                                           |
| -------------------------------------------------------------------- | ------------------------------------------------ |
| `just render fix-the-moon`                                           | Render and play `examples/fix-the-moon/out.mp4`  |
| `cargo run --release -p fix-the-moon -- frame 52s,94s`               | Two single frames                                |
| `MOON_HEIGHT=360 cargo run --release -p fix-the-moon -- strip -n 24` | A contact sheet of the whole film, painted small |
| `MOON_HEIGHT=360 just preview fix-the-moon`                          | The native preview window, painted small         |

Every pixel is computed on the CPU. A frame takes about a second on four cores, and the whole film about an hour. `MOON_HEIGHT` paints smaller pictures for a quick look.

The first run also computes the clouds, the milky way and the stones of the moon, which takes one to two minutes. The result (about 490 MB) is kept in the folder `fframes-fix-the-moon` in the temporary directory until the code for it changes. The folder can be deleted at any time.

## How it works

- [clock.rs](src/clock.rs) is the clock that picture and sound share. At 96 beats per minute, a bar lasts exactly 2.5 seconds. Every cut, key press and falling stone reads its time from this file.
- [shots](src/shots) directs the film: who does what in each shot, and where the camera looks.
- [plan.rs](src/plan.rs) is the flight plan. It decides which bird carries which piece, and gives the place of every bird and every stone at any time. Nothing is simulated, so the frames can be painted in any order.
- [swarm.rs](src/swarm.rs) grows the tree of light. It has six levels with seven branches each, and a bird at every tip.
- [moon.rs](src/moon.rs) breaks the moon. It is a hollow shell, cracked from one point, and its stones fit back together exactly.
- [bird.rs](src/bird.rs) builds a bird from thousands of overlapping feathers. Its wings have the joints and the feathers of real ones.
- [light](src/light) is the renderer. Clouds, water, stones, feathers and threads add their light in linear HDR. The shutter is open for 1/60 of a second: a bird that moves is painted at up to 32 moments of that time, so its wings blur as they do on film. The glow, the depth of field and the film curve come last.
- [captions.rs](src/captions.rs) writes the log in the corner. Its numbers come from the plan.
- [soundtrack](soundtrack) is a crate of its own that plays the music and the sound effects from recorded samples. The tune is the call of the bird: seven notes, and a rest where the eighth belongs. That note comes when the last pebble clicks into the moon. Its [README](soundtrack/README.md) lists the sources and their licenses.

The font is JetBrains Mono, under the [SIL Open Font License](OFL.txt).
