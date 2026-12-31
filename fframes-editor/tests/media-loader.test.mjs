import assert from "node:assert/strict";
import { test } from "node:test";
import { build } from "esbuild";
import { fileURLToPath } from "node:url";

// Each renderer owns its media. Include the real loader and renderer in the same bundle.
const bundle = await build({
  stdin: {
    contents: `
      export { createRenderer } from "./src/renderer";
      export { assets } from "./src/services/FrameRenderer";
      export { VideoFrameDecoder } from "./src/services/VideoFrameDecoder";
    `,
    resolveDir: fileURLToPath(new URL("../", import.meta.url)),
  },
  bundle: true,
  platform: "node",
  format: "esm",
  write: false,
});
const { createRenderer, assets, VideoFrameDecoder } = await import(
  `data:text/javascript;base64,${Buffer.from(bundle.outputFiles[0].text).toString("base64")}`
);

test("video seeks resolve to the same source tick as native playback", () => {
  const decoder = new VideoFrameDecoder();
  // The Rust editor bridge supplies positions in project frames.
  for (const [seconds, ticks, expected] of [
    [2 / 30, 10_000_000, 666_667],
    [1.001 / 60, 90_000, 1502],
    [288.2500000005, 1_000_000_000, 288_250_000_001],
  ]) {
    decoder.ticks = ticks;
    assert.equal(decoder.frameKey(seconds * 30, 30), expected);
  }
});

function bridge() {
  return {
    populate_static_fonts_db_with_static_fonts() {},
    get_static_font_data_by_index() {},
    get_static_audio_data_by_index() {},
    add_subtitles_source: () => 2,
    add_json_subtitles_source(name) {
      if (name === "invalid.json") throw new Error("invalid cue timing");
      if (name === "transcript.json") return 0;
    },
    add_lottie_source: name => (name === "broken.json" ? undefined : 3.5),
    prepare: () => ({ width: 640, height: 360, fps: 30, durationInFrames: 30 }),
  };
}

test(
  "offline video metadata cannot retry indefinitely",
  { timeout: 3000 },
  async t => {
    const controller = bridge();
    const offline = new TypeError("offline");
    const request = t.mock.method(globalThis, "fetch", async () => {
      throw offline;
    });
    const renderer = createRenderer(controller, {
      dynamicMediaFolder: { "clip.webm": "https://example.test/clip.webm" },
    });
    t.after(() => renderer.dispose());
    await renderer.ready;
    assert.equal(request.mock.callCount(), 2);
    assert.equal(assets(controller).media.get("clip.webm").tag, "Error");
  }
);

test("failed assets leave preview usable and block incomplete renders", async t => {
  const controller = bridge();
  t.mock.method(globalThis, "fetch", async url => {
    const status =
      url === "/missing" ? 404 : url === "/unavailable" ? 503 : 200;
    return new Response("subtitle data", { status });
  });
  const renderer = createRenderer(controller, {
    dynamicMediaFolder: {
      "./missing.vtt": "/missing",
      "./voice.mp3": "/unavailable",
      "./font.ttf": "/missing",
      "./captions.json": "/unavailable",
      "./invalid.json": "/invalid",
      "./broken.json": "/broken",
      "./good.vtt": "/good",
    },
  });
  t.after(() => renderer.dispose());
  await renderer.ready;
  const { media } = assets(controller);
  for (const [file, message] of [
    ["missing.vtt", /HTTP 404/],
    ["voice.mp3", /HTTP 503/],
    ["font.ttf", /HTTP 404/],
    ["captions.json", /HTTP 503/],
    ["invalid.json", /invalid cue timing/],
    ["broken.json", /Lottie/],
  ]) {
    const asset = media.get(file);
    assert.equal(asset.tag, "Error");
    assert.match(asset.value, message);
  }
  assert.deepEqual(media.get("good.vtt"), { tag: "Subtitles", value: 2 });
  await assert.rejects(
    renderer.render({}),
    /HTTP (404|503)|invalid cue timing|Lottie/
  );
  renderer.dispose();
  const retry = createRenderer(controller, {
    dynamicMediaFolder: { "./missing.vtt": "/good" },
  });
  t.after(() => retry.dispose());
  await retry.ready;
  assert.deepEqual(assets(controller).media.get("missing.vtt"), {
    tag: "Subtitles",
    value: 2,
  });
});

test("caption documents, including empty tracks, stay distinct from Lottie", async t => {
  const controller = bridge();
  t.mock.method(globalThis, "fetch", async () => new Response("{}"));
  const renderer = createRenderer(controller, {
    dynamicMediaFolder: {
      "./track.CAPTIONS.JSON": "/explicit",
      "./subtitles.json": "/named",
      "./transcript.json": "/detected",
      "./intro.json": "/animation",
    },
  });
  t.after(() => renderer.dispose());
  await renderer.ready;
  const { media } = assets(controller);
  assert.deepEqual(media.get("track.CAPTIONS.JSON"), {
    tag: "Subtitles",
    value: 2,
  });
  assert.deepEqual(media.get("subtitles.json"), { tag: "Subtitles", value: 2 });
  assert.deepEqual(media.get("transcript.json"), {
    tag: "Subtitles",
    value: 0,
  });
  assert.deepEqual(media.get("intro.json"), { tag: "Lottie", value: 3.5 });
});

test("slow shader frames advance and a seek discards only pending draws", t => {
  const { shaders } = assets(bridge());
  const loads = new Map();
  globalThis.Image = class extends EventTarget {
    complete = false;
    naturalWidth = 1;
    set src(url) {
      loads.set(Number(url), () => {
        this.complete = true;
        this.dispatchEvent(new Event("load"));
      });
    }
  };
  t.after(() => {
    shaders.dispose();
    delete globalThis.Image;
  });
  shaders.create = () => ({
    draw: ({ frame }) => ({ toDataURL: () => String(frame) }),
    dispose() {},
  });
  const size = { baseVal: { value: 8 } };
  const image = {
    href: {},
    width: size,
    height: size,
    hasAttribute: () => true,
    remove() {},
  };
  const root = { querySelectorAll: () => [image] };
  function show(frame, inputs = [frame]) {
    image.href.baseVal = "fframes:shader-0";
    const draw = {
      shader: "test",
      frame,
      uniforms: inputs.map((input, i) => ["channel" + i, String(input)]),
    };
    shaders.capture(root, { take_shader_draws: () => [draw] });
    shaders.preview(root, true, () => {});
    return image.href.baseVal;
  }
  // All these inputs have left the shared image cache before decoding.
  for (let i = 0; i < 160; i++) show(i);
  loads.get(1)();
  assert.equal(show(160), "1");
  loads.get(51)();
  loads.get(31)();
  assert.equal(show(161), "51");
  shaders.seek();
  loads.get(102)();
  assert.equal(show(500), "51");
  loads.get(500)();
  assert.equal(show(501), "500");
  // A stalled input shared by newer draws must not hide a complete pair.
  show(502, [600, 601]);
  show(503, [600, 602]);
  show(504, [601, 602]);
  loads.get(600)();
  loads.get(601)();
  assert.equal(show(505), "502");
});

test("only a bridge with a mixer loads display-only audio", async t => {
  for (const mixer of [false, true]) {
    const controller = bridge();
    const reads = [];
    controller.get_static_audio_data_by_index = () => void reads.push("pcm");
    controller.get_static_audio_waveform_by_index = () =>
      void reads.push("waveform");
    if (mixer) controller.create_audio_mixer = () => {};
    const renderer = createRenderer(controller);
    t.after(() => renderer.dispose());
    await renderer.ready;
    assert.deepEqual(reads, [mixer ? "waveform" : "pcm"]);
  }
});
