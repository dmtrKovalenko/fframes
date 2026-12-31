# @fframes/editor

Render MP4 or WebM from a JavaScript object. Add a player to preview edits, try presets or build your own controls.

## Preview an example

From the repository root with [development tools](../README.md#working-on-fframes) installed, run `rustup target add wasm32-unknown-unknown` and `pnpm install` once.

```sh
just preview-web         # Hello World
just preview-web shaders
just preview-web arm
```

This builds the SDK and the selected Rust video before opening Vite. Use `just run hello-world` for live Rust and editor rebuilds.

## Render without a player

Install `@fframes/editor` and build your project's [WASM bridge](../examples/hello-world/editor/editor-bridge/lib.rs). Use a browser with WebCodecs on HTTPS or localhost. The `/renderer` entry point needs no React or CSS.

```ts
import { loadRenderer } from "@fframes/editor/renderer";
import type { HelloWorldData } from "./renderer";

const renderer = await loadRenderer<HelloWorldData>(import("./editor-bridge/pkg"));
const mp4 = await renderer.render({ slug: "Ada!" });
const webm = await renderer.render({ square: "#03b5b0" }, { format: "webm" });
```

Each call returns a `Blob`. A renderer loads media once and snapshots the inputs for each job. Editing the player or starting another render leaves running jobs unchanged. Use `await renderer.dispose()` when you finish with the project.

### Load the Rust implementation on demand

Compile each Rust video once. From its `editor/editor-bridge` directory run `wasm-pack build --target web --release --out-name index`. Deploy the generated JavaScript and `index_bg.wasm` together under a versioned URL. Serve WASM as `application/wasm` and enable CORS if the application lives on another origin.

The host can select a project at runtime without rebuilding the app or shipping Rust source. Import only trusted project URLs because the JavaScript runs with the application's permissions. This Vite example loads one version of Hello World.

```ts
import {
  loadRenderer,
  type ParameterizedController,
  type VideoModule,
} from "@fframes/editor/renderer";
import type { HelloWorldData } from "./renderer";

async function renderGreeting(slug: string) {
  const url = "/videos/hello/v1/index.js";
  const project: Promise<VideoModule<ParameterizedController>> =
    import(/* @vite-ignore */ url);
  const renderer = await loadRenderer<HelloWorldData>(project);
  try {
    return await renderer.render({ slug });
  } finally {
    await renderer.dispose();
  }
}
```

`loadRenderer` initializes the module, owns its bridge and waits for media registration. Parameterized projects resolve the timeline with each job's data, so you can register just the uploaded file and call `renderer.render({ file: "upload.mp4" })` even when the default file is absent. Await `player.ready` for the timeline with `initialValues`. Reading `renderer.ready` before mounting requests the default timeline.

To supply a bridge you already initialized, call `createRenderer(bridge, options)`. Before calling `bridge.free()`, use `await renderer.dispose()` to let any pending WASM update finish. A helper that accepts both plain (`WasmController`) and parameterized (`ParameterizedController`) bridges can use `VideoController`.

### Define the inputs in Rust

Enable `params` on `fframes` and `fframes-editor-controller`. Derive `clap::Args` on a [struct with defaults](../examples/hello-world/src/hello_world.rs). Pass `params = HelloWorldArgs, build = build_video` to `impl_wasm_bridge_for!`, create the bridge with `WasmBridge::from_params(&MEDIA)` and rebuild it.

[TypeScript keys](../examples/hello-world/editor/renderer.ts) match long CLI names without `--`. Pass strings, finite numbers and booleans. Use decimal strings for integers outside JavaScript's safe range. The SDK sends overrides to Rust in memory. Rust validates each edit or render and resolves omitted fields, including conditional defaults. Read `renderer.defaults` and `renderer.parameters` for initial values, choices and slider bounds.

## Add a player

Install `react@19` and `react-dom@19`. Call `renderEditor(renderer)` for a form generated from the schema, or supply your own controls. The default player fills `#root`. To embed several players, give each its own container with a defined height and its own renderer. You can reuse the same imported WASM module.

Clearing a text field sends an empty string. Use the field's **Unset** action to omit an optional input without changing other fields. In custom controls, call `update({ greeting: undefined })` to restore the Rust default.

The first type argument describes the **resolved Rust values** in `defaults`, `editFrame` and `transformFrame`. Most projects only need this type. If a parser accepts different inputs, give `createRenderer` or `loadRenderer` a second type for render calls, presets, updates and `onChange`. For example, a Rust argument with `#[arg(long, value_parser = seconds, text())]` can accept `"2s"` and resolve to `2`. Import `fframes::params::ArgExt` to use `text()`.

```ts
type Values = { delay: number };
type Inputs = { delay: string };
const timer = createRenderer<Values, Inputs>(bridge, {
  editFrame(svg, values) {
    svg.setAttribute("data-seconds", values.delay.toFixed(2));
  },
});
const clip = await timer.render({ delay: "2s" });
```

Parameterized frame hooks require a current WASM bridge with `parameter_values()` on both the live video and render snapshots. Rebuild older bridges before using these hooks.

Keep the concrete renderer type when passing a project to a helper. `ParameterizedRenderer<Values, Inputs>` accepts partial overrides, while `VideoRenderer<Values>` expects complete data from the host. Drafts returned by `getValues()` and shown in controls can contain either the parsed default or the spelling being edited.

```tsx
import { renderEditor, type ControlsProps } from "@fframes/editor";
import "@fframes/editor/dist/fframes-editor.css";

function Controls({ values, update }: ControlsProps<HelloWorldData>) {
  return (
    <div className="ff-parameters">
      <label>
        Name
        <input type="text" value={values.slug}
          onChange={event => update({ slug: event.target.value })} />
      </label>
    </div>
  );
}

const player = renderEditor(renderer, {
  title: "Hello World",
  presets: [
    { label: "Original", values: renderer.defaults },
    { label: "Ocean", values: { slug: "Ocean!", square: "#03b5b0" } },
  ],
  Controls,
  onChange: values => localStorage.setItem("draft", JSON.stringify(values)),
  onError: error => console.error(error.message),
});
await player.ready;
player.update({ size: 120 });
const edited = await player.render();
```

- `ff-parameters` opts custom fields into the built-in styles. Pass a React element as `logo` to replace the player logo or `false` to hide it.
- To preselect a preset, pass its `values` object as `initialValues`. Choosing a preset replaces prior edits. `update(patch)` merges fields and `reset()` restores the initial values. Invalid edits keep the last valid preview and block rendering.
- Use `play()`, `pause()` and `seek(frame)` after `ready`. Frames start at zero. Press `E` or `⌘B` to toggle the project panel and `?` for shortcuts. Zoom the timeline from the playback toolbar, which also shows measured and target FPS.
- Pass `onFrame`, `onPlay`, `onPause` and `onEnded` to sync your own transport. Use `onRenderProgress` for progress from 0 to 1. A failed frame pauses playback and calls `onError`. Correct the input and call `play()` to resume.
- `seek(frame)` moves the playhead immediately. While `player.buffering` is true, the preview is waiting for a video frame or shader image and may show the previous one. After a paused seek, wait for it to clear and for the browser to paint. Check `onError` for decode failures. Render jobs always wait for the exact frame.
- Set `volume` (0 to 100), `muted`, `loop` and `playbackRate` at mount or call `setVolume`, `setMuted`, `setLoop` and `setPlaybackRate` during playback. These affect only the preview.
- `player.getValues()` returns a copy of the current draft, including resolved defaults. Rust edits may coalesce during validation. Persist the accepted overrides from `onChange` and pass them back as `initialValues` so omitted fields keep following Rust's conditional defaults. Rejected edits stay in the panel for correction. A parser that accepts `"2s"` and produces `2` keeps `"2s"` for replay and supplies `2` to frame hooks after validation.
- `player.render(options?)` and `player.renderTo(stream, options?)` capture the current inputs immediately. See [player types](src/Studio.tsx) for all options.

Call `player.dispose()` to unmount the UI and cancel its jobs immediately. A renderer passed to `renderEditor` can keep rendering independently. Dispose it when the project closes. If you passed a bridge directly to `renderEditor`, use `await player.dispose()` before freeing that bridge.

To isolate CSS and SVG IDs from your page, mount inside a shadow root. Load the stylesheet in that root too. This example uses Vite's inline CSS import.

```ts
import css from "@fframes/editor/dist/fframes-editor.css?inline";

const container = document.querySelector("#preview")!.attachShadow({ mode: "open" });
const style = document.createElement("style");
style.textContent = css;
container.append(style);
const player = renderEditor(renderer, { container, loop: false });
```

## Rendering options

[RenderOptions](src/renderer.ts) apply to the player and standalone renderer. Mediabunny uses WebCodecs to encode MP4 with H.264 and AAC or WebM with VP9 and Opus. The browser must support the required encoders. Use WebM to preserve a transparent or translucent background. MP4 composites it over black. The default Canvas path falls back to browser SVG decoding for complex frames. Set `renderer: "svg"` to force SVG.

Rebuilt bridges use the Rust audio mixer for playback and render, including per-track effects and the limiter. Each job has its own 48 kHz stereo mix, independent of preview volume. Older bridges use the Web Audio fallback.

For large files use `renderTo(data, stream, options?)` from a click handler in a browser with the File System Access API.

```js
const file = await window.showSaveFilePicker({ suggestedName: "hello.mp4" });
const job = new AbortController();
await renderer.renderTo({ slug: "Ada!" }, await file.createWritable(), {
  signal: job.signal,
  onProgress: fraction => console.log(Math.round(fraction * 100)),
});
```

Call `job.abort()` to cancel. Progress reaches 1 after finalization. Custom `WritableStream<VideoWrite>` sinks must support writes at absolute byte offsets. The encoder closes the stream on success and aborts active writes on cancellation or failure.

## Use a media file at runtime

Map the filename used by `frame.get_synced_video_frame` in Rust to a browser-readable URL. For a local MP4 from a file picker, use an object URL.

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

For a preview, pass the renderer to `renderEditor` and keep the URL alive until you dispose of both. To switch between registered files, use a filename parameter in your video. Create a new renderer and bridge to load a new set of files.

## Shaders and 3D

For projects using `Shader::sksl` or `Shader::shadertoy`, install `canvaskit-wasm@^0.42.0`. The optional [Skia adapter](src/skia.ts) requires WebGL 2. Initialize CanvasKit once per application. With Vite, import the WASM asset as a URL.

```ts
import { loadRenderer } from "@fframes/editor/renderer";
import { skiaShaders } from "@fframes/editor/skia";
import CanvasKitInit from "canvaskit-wasm";
import wasmUrl from "canvaskit-wasm/bin/canvaskit.wasm?url";

const kit = await CanvasKitInit({ locateFile: () => wasmUrl });
const video = await loadRenderer<{ title: string; speed: number; tint: string }>(
  import("./editor-bridge/pkg"),
  { shaders: skiaShaders(kit) }
);
const mp4 = await video.render({ tint: "#007fff", speed: 1.5 });
await video.dispose();
```

Rust provides SkSL, frame timing and uniforms. The adapter sets `iResolution`, `iTime`, `iTimeDelta` and `iFrame`, then draws each shader into its SVG image layer. Bind image or video inputs with `ShaderUniforms::image`. Unbound image inputs are transparent. Automatic `uBackdrop` sampling is native-only. An absent backend or a compilation failure reports an error.

The [Arm](../examples/arm) and [SVG in 3D](../examples/svg-in-3d) projects use the Rust software rasterizer in the browser. Playback and thumbnails reduce 3D detail. Pause for a sharper still. Encoded frames use the requested resolution and full shutter sampling. Complex 3D scenes can play below the project frame rate.

## Other projects

- For a plain bridge use `createRenderer(bridge)` and `render({})`. To edit SVG in JavaScript, pass `editFrame(svg, data, frame)` or `transformFrame(markup, data, frame)` to `createRenderer<T>`. Supply complete data and `initialValues` for the player. Keep callbacks deterministic because frames may be requested out of order. Assign user text through `textContent`.
- Pass a path-to-URL map as `dynamicMediaFolder` when creating the renderer. Filenames must be unique. A failed download or decode appears in the media list so you can still preview with the remaining assets. Rendering rejects incomplete projects. Fix the file or exclude it with `ignoreMediaRegex` before creating a new renderer.

## Verification

Run `just e2e-web` with the Rust `wasm32-unknown-unknown` target, the `wasm-bindgen-cli` version in Cargo.lock, Python 3.11 or newer, Playwright, Chromium, FFmpeg and ffprobe. It loads real projects in one host, checks playback, renders WebM at 4 FPS and compares decoded frames with native snapshots. Set `CHROMIUM_PATH` to select an installed browser.

After building the editor, run `pnpm --dir fframes-editor test:types` for the public API and `pnpm --dir fframes-editor test:browser` for the playback and encoder tests.
