// Compile against the published declarations, including calls that must fail.
import {
  createRenderer,
  loadRenderer,
  type ParameterizedController,
  type ParameterizedRenderer,
  type RenderOptions,
  type VideoRenderer,
  type VideoModule,
  type VideoWrite,
  type WasmController,
} from "@fframes/editor/renderer";
import {
  renderEditor,
  type ControlsProps,
  type ParameterizedPlayerOptions,
  type Preset,
} from "@fframes/editor";
import { skiaShaders } from "@fframes/editor/skia";
import type { CanvasKit } from "canvaskit-wasm";

interface Data {
  title: string;
  size: number;
}

declare const bridge: WasmController;
declare const destination: WritableStream<VideoWrite>;
const defaults: Data = { title: "Original", size: 60 };
const presets: Preset<Data>[] = [{ label: "Original", values: defaults }];

const renderer: VideoRenderer<Data> = createRenderer<Data>(bridge, {
  editFrame(svg, data, frame) {
    const label = svg.getElementById("title");
    if (label) label.textContent = data.title + frame.toFixed();
    // @ts-expect-error Callers cannot mutate a renderer's data.
    data.title = "changed";
  },
});
const video: Promise<Blob> = renderer.render(defaults, { format: "mp4" });
const done: Promise<void> = renderer.renderTo(defaults, destination, {
  format: "webm",
});
// @ts-expect-error All fields of Data are required for a render.
renderer.render({ title: "Missing size" });
// @ts-expect-error Container names are checked.
renderer.render(defaults, { format: "mov" });
// @ts-expect-error All arguments have named, distinct types.
renderer.renderTo(destination, defaults);
// @ts-expect-error Passing a URL in place of a stream is an error.
renderer.renderTo(defaults, "/movie.mp4");

const player = renderEditor(renderer, {
  initialValues: defaults,
  presets,
  container: document.createElement("div").attachShadow({ mode: "open" }),
  onChange: values => values.title.toUpperCase(),
  onError: error => error.message,
  onFrame: frame => frame.toFixed(),
  onRenderProgress: fraction => fraction.toFixed(2),
  Controls({ values, update, reset, seek, frame, video }) {
    update({ title: values.title.toUpperCase() });
    seek(frame + video.fps);
    reset();
    // @ts-expect-error Controls inherit the data model.
    update({ size: "42" });
    return null;
  },
});
const data: Data = player.getValues();
const buffering: boolean = player.buffering;
player.setVolume(35);
player.setMuted(true);
player.setPlaybackRate(1.5);
player.setLoop(false);
// @ts-expect-error Playback rate is a numeric multiplier.
player.setPlaybackRate("2x");
const renderOptions: RenderOptions = {
  format: "mp4",
  onProgress: fraction => fraction.toFixed(2),
};
const current: Promise<Blob> = player.render(renderOptions);
const streamed: Promise<void> = player.renderTo(destination, renderOptions);
player.update({ size: 80 });
renderer.render(data);
// @ts-expect-error Player edits are typed partial data.
player.update({ colour: "blue" });
// @ts-expect-error A renderer never infers initial preview data from its last job.
renderEditor(renderer, {});
// @ts-expect-error A preset needs the same complete data as a render.
renderEditor(renderer, {
  initialValues: defaults,
  presets: [{ label: "Bad", values: { size: 4 } }],
});
// @ts-expect-error Frame transforms belong to renderer configuration.
renderEditor(renderer, { initialValues: defaults, editFrame: () => {} });

renderEditor(bridge);
renderEditor(bridge, { loop: false, theme: "system" });
// @ts-expect-error Branding must be a React element or false.
renderEditor(bridge, { logo: "icon.svg" });
renderEditor(bridge, {
  initialValues: defaults,
  Controls({ values }: ControlsProps<Data>) {
    values.size.toFixed();
    return null;
  },
  editFrame(svg, values) {
    svg.setAttribute("aria-label", values.title);
  },
});

declare const typedBridge: ParameterizedController;
declare const kit: CanvasKit;
declare const videoModule: Promise<VideoModule<ParameterizedController>>;
const loaded: ParameterizedRenderer<Data> = await loadRenderer<Data>(
  videoModule,
  {
    shaders: skiaShaders(kit),
  }
);
loaded.render({ title: "Runtime" });
// @ts-expect-error Dynamically loaded projects retain the declared input types.
loaded.render({ title: 40 });
declare const plainModule: Promise<VideoModule>;
const plain = await loadRenderer<Data>(plainModule);
renderEditor(await loadRenderer(plainModule));
renderEditor(await loadRenderer(plainModule), { title: "Clip" });
// @ts-expect-error Only parameterized projects have Rust defaults.
plain.render({ title: "No size" });
loadRenderer(
  // @ts-expect-error A renderer must own and be able to free its module's bridge.
  Promise.resolve({ default: async () => {}, create_wasm_bridge: () => bridge })
);
const rust: ParameterizedRenderer<Data> = createRenderer<Data>(typedBridge);
const args: Data = { ...rust.defaults, size: 10 };
rust.render(args, renderOptions);
rust.render({ size: 12 });
rust.renderTo({ title: "A" }, destination);
// @ts-expect-error Parameter overrides still require the correct type.
rust.render({ size: "small" });
// @ts-expect-error Unknown overrides are caught at the call site.
rust.render({ unknown: 1 });
// @ts-expect-error A Rust default belongs to the project and cannot be changed.
rust.defaults.size = 42;
const automatic = renderEditor(rust);
const settings: ParameterizedPlayerOptions<Data> = {
  initialValues: { title: "Test" },
  presets: [{ label: "Large", values: { size: 90 } }],
  onChange(overrides) {
    rust.render(overrides);
    // @ts-expect-error Omitted fields still follow Rust defaults.
    overrides.size.toFixed();
  },
};
renderEditor(rust, settings);
const completeOnly = {
  initialValues: defaults,
  onChange: (data: Data) => data.size.toFixed(),
};
renderEditor(renderer, completeOnly);
// @ts-expect-error A complete initial value does not require all overrides on every edit.
renderEditor<Data>(rust, completeOnly);
// @ts-expect-error A parameterized bridge can pass a partial set of overrides too.
renderEditor<Data>(typedBridge, completeOnly);
// @ts-expect-error Preset fields must belong to the Rust data model.
renderEditor(rust, {
  presets: [{ label: "Unknown", values: { color: "orange" } }],
});
automatic.update({ title: "Preview" });
automatic.update({ size: undefined });
rust.render({ title: undefined });
// @ts-expect-error The generated form preserves the renderer's type.
automatic.update({ size: false });
renderEditor(rust, {
  logo: false,
  initialValues: { size: 10 },
  presets: [{ label: "Short", values: { title: "A" } }],
  Controls({ values, parameters, update }) {
    values.size.toFixed();
    values.title.toUpperCase();
    const size = parameters.find(p => p.name === "size");
    if (size?.range) update({ size: Math.min(values.size, size.range[1]) });
    update({ size: undefined });
    return null;
  },
});
renderEditor<Data>(typedBridge, { logo: false }).update({ size: 12 });
// @ts-expect-error Project values are scalars unless a different type is declared.
createRenderer(typedBridge).render({ title: { invalid: true } });
