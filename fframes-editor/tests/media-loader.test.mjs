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
    `,
    resolveDir: fileURLToPath(new URL("../", import.meta.url)),
  },
  bundle: true,
  platform: "node",
  format: "esm",
  write: false,
});
const { createRenderer, assets } = await import(
  `data:text/javascript;base64,${Buffer.from(bundle.outputFiles[0].text).toString("base64")}`
);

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
    add_lottie_source: () => 3.5,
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
  ]) {
    const asset = media.get(file);
    assert.equal(asset.tag, "Error");
    assert.match(asset.value, message);
  }
  assert.deepEqual(media.get("good.vtt"), { tag: "Subtitles", value: 2 });
  await assert.rejects(
    renderer.render({}),
    /HTTP (404|503)|invalid cue timing/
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
