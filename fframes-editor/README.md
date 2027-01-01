# @fframes/editor

Pass a JavaScript object to a compiled Rust video and get an MP4 or WebM. Add the player when you want to preview changes or build custom controls.

## Try it locally

Install the [development tools](../README.md#working-on-fframes), then run these commands from the repository root.

```sh
rustup target add wasm32-unknown-unknown
pnpm install
just preview-web             # Hello World
```

Choose another example with `just preview-web shaders` or `just preview-web arm`. Use `just run hello-world` for live Rust and editor rebuilds.

## Render without a player

Install `@fframes/editor` and [build the project’s WASM bridge](#load-a-project-at-runtime). The standalone renderer needs WebCodecs on HTTPS or localhost. It works without React or CSS.

```ts
import { loadRenderer } from "@fframes/editor/renderer";
import type { HelloWorldData } from "./renderer";

const renderer = await loadRenderer<HelloWorldData>(
  import("./editor-bridge/pkg")
);
const mp4 = await renderer.render({ slug: "Ada!" });
const webm = await renderer.render({ square: "#03b5b0" }, { format: "webm" });
```

Each render returns a `Blob`. The renderer loads media once and captures inputs when each job starts. Later edits leave running jobs unchanged. Call `await renderer.dispose()` when you close the project.

### Define editable inputs

Enable `params` on `fframes` and `fframes-editor-controller`. Derive `clap::Args` on a [Rust struct](../examples/hello-world/src/hello_world.rs). In the [bridge](../examples/hello-world/editor/editor-bridge/lib.rs), pass `params = HelloWorldArgs, build = build_video` to `impl_wasm_bridge_for!`, create the bridge with `WasmBridge::from_params(&MEDIA)` and rebuild.

[TypeScript keys](../examples/hello-world/editor/renderer.ts) match long CLI names without `--`. Pass strings, booleans or finite numbers. Use decimal strings for integers outside JavaScript's safe range. Rust validates overrides in memory and fills omitted fields. Inspect `renderer.defaults` and `renderer.parameters` for defaults, choices and slider bounds.

## Add a player

Install `react@19` and `react-dom@19`. In a React app, render `<Player>`.

```tsx
import * as React from "react";
import { Player, type ParameterOverrides } from "@fframes/editor";
import { loadRenderer } from "@fframes/editor/renderer";
import "@fframes/editor/dist/fframes-editor.css";

// Once per page, outside the component. It stays usable after the player unmounts.
const renderer = loadRenderer<HelloWorldData>(import("./editor-bridge/pkg"));

export function VideoEditor() {
  const [inputs, setInputs] = React.useState<
    ParameterOverrides<HelloWorldData>
  >({
    slug: "Ada!",
  });
  return (
    <Player
      renderer={renderer}
      values={inputs}
      onChange={setInputs}
      fallback="Loading…"
      style={{ height: 600 }}
    />
  );
}
```

`values` and event callbacks follow the props. Other options apply on mount, so change `key` to apply new ones. Define `Controls` outside your component and read live data from its props. A `ref` receives the handle described below. With server rendering, create the renderer in the browser only.

In an app built with another framework, install the same two packages and call `renderEditor(renderer)` to fill `#root` with a player and controls generated from the Rust schema. To embed multiple players, give each a separate renderer and a container with a defined height. They can share an imported WASM module.

```tsx
import * as React from "react";
import { renderEditor, type ControlsProps } from "@fframes/editor";
import "@fframes/editor/dist/fframes-editor.css";

function Controls({ values, update }: ControlsProps<HelloWorldData>) {
  return (
    <div className="ff-parameters">
      <label>
        Name
        <input
          value={values.slug}
          onChange={event => update({ slug: event.target.value })}
        />
      </label>
    </div>
  );
}

const player = renderEditor(renderer, {
  Controls, // Omit to use the generated form.
  presets: [
    { label: "Original", values: renderer.defaults },
    { label: "Ocean", values: { slug: "Ocean!", square: "#03b5b0" } },
  ],
  onChange: inputs => localStorage.setItem("draft", JSON.stringify(inputs)),
  onError: error => console.error(error.message),
});
await player.ready;
player.update({ size: 120 });
const edited = await player.render();
```

| Task                | API                                                                                                                                                                |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Edit                | `update(patch)` merges fields. Pass `undefined` to restore a Rust default. An empty string is a value.                                                             |
| Start from a preset | Pass its `values` object as `initialValues`. Selecting a preset replaces prior edits. `reset()` restores the initial inputs.                                       |
| Save edits          | Persist accepted overrides from `onChange`. `getValues()` includes defaults and unvalidated edits. Invalid inputs keep the last valid preview and block rendering. |
| Control playback    | Call `play()`, `pause()` or `seek(frame)` after `ready`. Frames start at zero. While `buffering` is true, the previous picture may remain visible.                 |
| Customize the panel | Use `ff-parameters` for built-in field styles. Set `logo` to a React element or `false`. Press `⌘B` to toggle the panel and `?` for shortcuts.                     |
| Close the player    | `await player.dispose()` cancels its jobs. A renderer you supplied stays usable.                                                                                   |

See [player options and callbacks](src/Studio.tsx).

### Match your product

Set colors on the player's container or any ancestor. They apply live, so your own light and dark variables work as values.

```css
.video-editor {
  --fframes-accent: var(--brand);
  --fframes-on-accent: white;
  --fframes-background: #101114;
  --fframes-panel: #181a1f;
  --fframes-border: #2b2e36;
  --fframes-text: #f4f4f5;
  --fframes-muted: #a1a1aa;
  --fframes-hover: #ffffff14;
}
```

For your own interface, pass `ui: "none"`. The player then shows only the picture, without buttons, panels or shortcuts. Drive it through the handle and follow it with `onFrame`, `onPlay` and `onPause`. `await player.ready` returns the size, frame rate and duration.

```tsx
const player = React.useRef<PlayerHandle<HelloWorldData>>(null);

<Player ref={player} renderer={renderer} ui="none" onFrame={setFrame} style={{ aspectRatio: "16 / 9" }} />
<button onClick={() => player.current?.play()}>Play</button>
```

### Isolate styles

To isolate styles and SVG IDs, mount in a shadow root and load the stylesheet there. With Vite you can import the CSS inline.

```ts
import css from "@fframes/editor/dist/fframes-editor.css?inline";

const container = document
  .querySelector("#preview")!
  .attachShadow({ mode: "open" });
const style = document.createElement("style");
style.textContent = css;
container.append(style);
const embedded = renderEditor(renderer, { container });
```

## Encode or stream

Mediabunny uses WebCodecs for MP4 (H.264/AAC) and WebM (VP9/Opus). Choose WebM for transparency. MP4 composites over black. Canvas falls back to SVG for complex layers. Set `renderer: "svg"` to force SVG. Each job gets its own 48 kHz stereo mix. Volume, mute and playback speed affect only the preview.

For large files, call `renderTo` from a click handler in a browser with the File System Access API.

```js
const file = await window.showSaveFilePicker({ suggestedName: "hello.mp4" });
const job = new AbortController();
await renderer.renderTo({ slug: "Ada!" }, await file.createWritable(), {
  signal: job.signal,
  onProgress: fraction => console.log(Math.round(fraction * 100)),
});
```

Call `job.abort()` to cancel. Progress reaches 1 after finalization. Custom `WritableStream<VideoWrite>` sinks must accept writes at absolute offsets. The encoder closes the stream on success and aborts it on failure or cancellation. The [same options](src/renderer.ts) apply to `player.render(options)` and `player.renderTo(stream, options)`.

## Load a project at runtime

Run `wasm-pack build --target web --release --out-name index` in each project's `editor/editor-bridge` directory. Deploy `index.js` and `index_bg.wasm` together. Serve WASM as `application/wasm` and enable CORS for cross-origin requests. Import only trusted modules since they run with your app's permissions.

```ts
import {
  loadRenderer,
  type ParameterizedController,
  type VideoModule,
} from "@fframes/editor/renderer";
import type { HelloWorldData } from "./renderer";

const url = "/videos/hello/v1/index.js";
const project: Promise<VideoModule<ParameterizedController>> = import(
  /* @vite-ignore */ url
);
const renderer = await loadRenderer<HelloWorldData>(project);
```

Your app can select the URL at runtime without bundling Rust source. `loadRenderer` owns the bridge and waits for media registration. If you already have a bridge, call `createRenderer(bridge, options)`. Await `renderer.dispose()` before calling `bridge.free()`. For a bridge passed directly to `renderEditor`, await `player.dispose()` first.

### Supply media

Map the filename in Rust to a URL. Keep filenames unique and object URLs alive until disposal.

```ts
async function renderClip(file: File) {
  const url = URL.createObjectURL(file);
  try {
    const video = await loadRenderer(import("./editor-bridge/pkg"), {
      dynamicMediaFolder: { "clip.mp4": url },
    });
    try {
      return await video.render({});
    } finally {
      await video.dispose();
    }
  } finally {
    URL.revokeObjectURL(url);
  }
}
```

A filename parameter can select any registered file. Create a new renderer to replace the file set. Failed assets appear in the media panel and block rendering. Fix them or exclude them with `ignoreMediaRegex`.

For upload-only projects, supply the filename to `render` or `initialValues`. Await `player.ready` for that timeline. Reading `renderer.ready` before mounting requests the default timeline, which may require a different file.

### Custom parsers and frame hooks

Use `createRenderer<Values, Inputs>` or `loadRenderer<Values, Inputs>` when Rust parses an input into a different type. For example, `#[arg(long, value_parser = seconds, text())]` accepts duration text. Import `fframes::params::ArgExt` for `text()`.

```ts
import { createRenderer } from "@fframes/editor/renderer";

type Values = { delay: number };
type Inputs = { delay: string };
const timer = createRenderer<Values, Inputs>(bridge, {
  editFrame(svg, values) {
    svg.setAttribute("data-seconds", values.delay.toFixed(2));
  },
});
const clip = await timer.render({ delay: "2s" });
```

Frame hooks receive the parsed number. Drafts can contain either form. Rebuild older bridges to expose `parameter_values()` on live and snapshot videos. Keep `ParameterizedRenderer<Values, Inputs>` when typing helpers that accept partial overrides.

For plain bridges, `VideoRenderer<T>` takes complete host data. Pass `initialValues` to the player. Use `transformFrame` for markup or `editFrame` for DOM edits. Assign user text through `textContent`. Keep hooks deterministic because frames can arrive out of order.

## Shaders and 3D

For SkSL or Shadertoy, install `canvaskit-wasm@^0.42.0` and enable WebGL 2. Initialize CanvasKit once per app.

```ts
import { loadRenderer } from "@fframes/editor/renderer";
import { skiaShaders } from "@fframes/editor/skia";
import CanvasKitInit from "canvaskit-wasm";
import wasmUrl from "canvaskit-wasm/bin/canvaskit.wasm?url";

const kit = await CanvasKitInit({ locateFile: () => wasmUrl });
const video = await loadRenderer<{
  title: string;
  speed: number;
  tint: string;
}>(import("./editor-bridge/pkg"), { shaders: skiaShaders(kit) });
const mp4 = await video.render({ tint: "#007fff", speed: 1.5 });
await video.dispose();
```

The [adapter](src/skia.ts) draws shader layers with Rust's frame timing and uniforms. Bind images or video with `ShaderUniforms::image`. Unbound inputs are transparent. Automatic `uBackdrop` sampling requires the native renderer.

The adapter uses the same `Shader::with_sampler` settings as native Skia. Each image
defaults to linear filtering and clamped edges. Use `ShaderFilter::Nearest` for pixel
art or lookup tables. Set `tile_x` and `tile_y` independently to `Clamp`, `Repeat`,
`Mirror` or `Decal` (transparent outside the image).

[Arm](../examples/arm) and [SVG in 3D](../examples/svg-in-3d) use the Rust CPU rasterizer in browsers. Playback and thumbnails reduce detail. Pause for a sharper still. Renders use full resolution and shutter sampling.

## Verification

Run `pnpm --dir fframes-editor test:types` and `pnpm --dir fframes-editor test:browser` after building. `just e2e-web` compares real WebM renders with native snapshots. It also edits Hello World through `<Player>` and expects the frames that `just e2e` renders natively from the [same inputs](../e2e/params/hello-world.json). Install the Rust WASM target, matching `wasm-bindgen-cli` from Cargo.lock, Python 3.11+, Playwright, Chromium, FFmpeg and ffprobe. Set `CHROMIUM_PATH` to choose a browser.
