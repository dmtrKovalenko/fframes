// A single host application loads independently compiled video projects.
import * as React from "react";
import { createRoot } from "react-dom/client";
import { loadRenderer, Player, renderEditor } from "@fframes/editor";
import { skiaShaders } from "@fframes/editor/skia";
import "@fframes/editor/dist/fframes-editor.css";
import CanvasKitInit from "canvaskit-wasm";

let kit;
let renderer;
let player;

window.checkMissingBackend = async () => {
  const url = "/shaders/index.js";
  const video = await loadRenderer(import(url), { lockFps: 1 });
  try {
    const ui = renderEditor(video);
    const error = await ui.ready.then(() => "", String);
    if (!error.includes("skiaShaders"))
      throw Error("Missing shader setup was hidden: " + error);
    ui.dispose();
    const output = await video
      .render({}, { format: "webm" })
      .then(() => "", String);
    if (!output.includes("skiaShaders"))
      throw Error("Render accepted a missing backend: " + output);
  } finally {
    video.dispose();
  }
};

window.checkUniforms = () => {
  const create = skiaShaders(kit);
  const backend = create();
  const canvas = document.createElement("canvas");
  canvas.width = 64;
  canvas.height = 32;
  const ctx = canvas.getContext("2d");
  const draw = {
    shader: `uniform int iFrame; uniform int index; uniform float3 iResolution;
      uniform float iTime; uniform float iTimeDelta;
      uniform/* child inputs */shader photo, overlay;
      half4 main(float2 p) {
        if (iFrame != 7 || index != 3 || iTime != 2.0 || iTimeDelta != 0.5 ||
            iResolution.x != 64.0 || iResolution.y != 32.0) return half4(1, 0, 0, 1);
        return mix(photo.eval(p), half4(1, 0, 0, 1), overlay.eval(p).a);
      }`,
    uniforms: [
      ["index", 3],
      ["photo", "source"],
    ],
    frame: 7,
    time: 2,
    time_delta: 0.5,
  };
  ctx.fillStyle = "lime";
  ctx.fillRect(0, 0, 64, 32);
  try {
    const result = backend.draw(
      draw,
      64,
      32,
      0.5,
      new Map([["source", canvas]])
    );
    ctx.drawImage(result, 0, 0);
    if (result.width !== 32 || ctx.getImageData(0, 0, 1, 1).data[1] < 245)
      throw Error("Incorrect shader uniforms or child image");
    const narrow = document.createElement("canvas");
    narrow.width = 7;
    narrow.height = 3;
    const readChannels = extra => {
      const frame = backend.draw(
        {
          ...draw,
          shader: `uniform float3 iChannelResolution[4];
            uniform shader iChannel2, iChannel1, iChannel0;
            half4 main(float2 p) {
              float3 a = iChannelResolution[0], b = iChannelResolution[2];
              return half4(a == float3(64, 32, 1) ? 1 : 0,
                           b == float3(7, 3, 1) ? 1 : 0,
                           iChannelResolution[1].x + iChannelResolution[3].y, 1);
            }`,
          uniforms: [
            ["iChannel0", "wide"],
            ["iChannel2", "narrow"],
            ["iChannel3", "wide"], // undeclared
            ...extra,
          ],
        },
        16,
        8,
        0.5,
        new Map([
          ["wide", canvas],
          ["narrow", narrow],
        ])
      );
      const output = document.createElement("canvas").getContext("2d");
      output.drawImage(frame, 0, 0);
      return output.getImageData(0, 0, 1, 1).data.join();
    };
    if (readChannels([]) !== "255,255,0,255")
      throw Error("Incorrect shader channel dimensions");
    if (readChannels([["iChannelResolution", [64, 32, 1]]]) !== "255,0,0,255")
      throw Error("Incorrect first-channel override");
    const manual = [0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0];
    if (readChannels([["iChannelResolution", manual]]) !== "0,0,255,255")
      throw Error("Overwrote explicit channel dimensions");

    const other = create();
    const images = new Map([["source", canvas]]);
    const shared = other.draw(draw, 64, 32, 0.5, images);
    other.dispose();
    if (shared !== result)
      throw Error("Projects created separate WebGL contexts");
    const loss = result.getContext("webgl2").getExtension("WEBGL_lose_context");
    if (loss) {
      loss.loseContext();
      let error;
      try {
        backend.draw(draw, 64, 32, 0.5, images);
      } catch (e) {
        error = e;
      }
      if (error?.name !== "WebGLContextLostError")
        throw Error("Lost WebGL context produced a blank frame");
      const fresh = backend.draw(draw, 64, 32, 0.5, images);
      ctx.clearRect(0, 0, 32, 16);
      ctx.drawImage(fresh, 0, 0);
      if (ctx.getImageData(0, 0, 1, 1).data[1] < 245)
        throw Error("WebGL context did not recover");
    }
  } finally {
    backend.dispose();
  }
};

window.openProject = async (name, fps, dynamicMediaFolder) => {
  const options = { lockFps: fps, dynamicMediaFolder };
  if (name === "shaders" || name === "neon-triangle") {
    kit ??= await CanvasKitInit({ locateFile: () => "/canvaskit.wasm" });
    options.shaders = skiaShaders(kit);
  }
  renderer = await loadRenderer(import(`/${name}/index.js`), options);
  player = renderEditor(renderer);
  return player.ready;
};

window.closeProject = () => renderer.dispose();
window.seek = frame => player.seek(frame);
window.edit = changes => player.update(changes);
window.resetProject = () => player.reset();

window.renderProject = async () => {
  const data = player.getValues();
  player.dispose();
  try {
    let progress = 0;
    const blob = await renderer.render(data, {
      format: "webm",
      onProgress(fraction) {
        if (fraction <= progress || fraction > 1)
          throw Error("Invalid progress");
        progress = fraction;
      },
    });
    if (progress !== 1) throw Error("Unfinished render");
    const link = document.createElement("a");
    link.href = URL.createObjectURL(blob);
    link.download = "render.webm";
    link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 1000);
  } finally {
    renderer.dispose();
  }
};

// A React application that keeps the inputs in its own state.
window.mountHost = async fps => {
  const url = "/hello-world/index.js";
  const project = loadRenderer(import(url), { lockFps: fps });
  const handle = React.createRef();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  function Host() {
    const [inputs, setInputs] = React.useState({});
    const [ui, setUi] = React.useState("studio");
    Object.assign(window.host, { inputs, setInputs, setUi });
    const save = next => {
      window.host.reports++;
      // A store or a server can answer long after the next keystroke.
      if (window.host.delay)
        setTimeout(() => setInputs(next), window.host.delay);
      else setInputs(next);
    };
    return React.createElement(Player, {
      key: ui,
      ref: handle,
      renderer: project,
      ui,
      values: inputs,
      onChange: save,
      onError: error => window.host.errors.push(error.message),
      className: "host",
      fallback: "Loading",
      style: { height: 720, "--fframes-accent": "rgb(1, 2, 3)" },
    });
  }
  window.host = {
    errors: [],
    reports: 0,
    delay: 0,
    handle,
    async save() {
      const blob = await handle.current.render({ format: "webm" });
      const link = document.createElement("a");
      link.href = URL.createObjectURL(blob);
      link.download = "render.webm";
      link.click();
    },
    async close() {
      root.unmount();
      await (await project).dispose();
      host.remove();
    },
  };
  root.render(
    React.createElement(React.StrictMode, null, React.createElement(Host))
  );
};
