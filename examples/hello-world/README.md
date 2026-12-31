# Hello World

Run `just run hello-world` to open the [editor](editor/main.tsx). Choose a preset, edit the greeting, colors or sizes during playback, then click **Render**.

The [CLI](src/main.rs) and [WASM bridge](editor/editor-bridge/lib.rs) share [`HelloWorldArgs`](src/hello_world.rs). `slug` supplies the name after “Hello”. `greeting` replaces the whole line.

```sh
cargo run -p hello-world-example -- --params --json
cargo run -p hello-world-example -- --set 'slug=Ocean!' --set 'square=#03b5b0' preview
cargo run -p hello-world-example -- --set 'greeting=Good evening!' --set size=120 frame 5s
```

The [typed renderer](editor/renderer.ts) accepts the same fields as a JavaScript object. For example, `await renderer.render({ slug: "Ocean!", square: "#03b5b0" })` creates an MP4 without mounting a player. See the [SDK guide](../../fframes-editor/README.md) for setup, streaming and custom controls.

When running Vite separately, use `just build-editor` after switching branches and rebuild the WASM bridge after Rust changes.
