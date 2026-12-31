import * as React from "react";
import {
  load_audio_wasm_callback,
  renderEditor,
} from "../dist/fframes-editor.js";
import { createRenderer, loadRenderer } from "../dist/renderer.js";
import {
  Input,
  BlobSource,
  ALL_FORMATS,
  CanvasSink,
  Output,
  BufferTarget,
  CanvasSource,
  WebMOutputFormat,
  AudioBufferSink,
} from "mediabunny";

const meta = {
  name: "Test::Studio",
  width: 640,
  height: 360,
  fps: 12,
  durationInFrames: 12,
  hasAudio: true,
  audioMap: [{ name: "tone.wav", start: 0, end: 12 }],
  scenesTimeline: [
    { name: "Intro", start: 0, end: 6 },
    { name: "Outro", start: 6, end: 12 },
  ],
};
async function makeClip() {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 64;
  const context = canvas.getContext("2d");
  const target = new BufferTarget();
  const output = new Output({ target, format: new WebMOutputFormat() });
  const source = new CanvasSource(canvas, { codec: "vp9", bitrate: 200000 });
  output.addVideoTrack(source);
  await output.start();
  // A delayed first packet, fractional milliseconds and two clips of one file.
  for (let i = 0; i < 32; i++) {
    context.fillStyle = `rgb(${i >= 12 ? 255 : 0}, ${i >= 6 && i < 12 ? 255 : 0}, ${i % 2 ? 232 : 0})`;
    context.fillRect(0, 0, 64, 64);
    await source.add(i ? i / meta.fps : 0.04, 1 / meta.fps);
  }
  source.close();
  await output.finalize();
  return URL.createObjectURL(new Blob([target.buffer], { type: "video/webm" }));
}

function render(frame) {
  const clip = window.__fframes_get_video_frame(
    bridge.clipName,
    Number(frame),
    false
  );
  const inset = window.__fframes_get_video_frame(
    bridge.clipName,
    14 + Number(frame) * 1.5,
    false
  );
  const layer = [clip, inset]
    .map((source, i) =>
      source
        ? `<image x="${200 + i * 80}" y="200" width="64" height="64" href="${source.url}"/>`
        : ""
    )
    .join("");
  // The second half needs SVG for the overlay. Both paths must retain the video.
  const opacity = Number(frame) >= 6 ? ' opacity="0.7"' : "";
  return `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360">
    ${layer}
    <rect width="640" height="180" fill="red"/>
    <text x="50" y="90" fill="white" font-family="Arial" font-size="42"${opacity}>Frame ${frame}</text>
  </svg>`;
}
const bridge = {
  prepare: async () => meta,
  render_frame: render,
  render_preview_frame: render,
  add_video_source_placeholder(_name, path) {
    // The Rust bridge requests frames by the basename of the registered path.
    this.clipName = path.split("/").pop();
  },
  populate_static_fonts_db_with_static_fonts() {},
  get_static_font_data_by_index: () => null,
  get_static_audio_data_by_index: i =>
    i
      ? null
      : {
          name: "tone.wav",
          sample_rate: 48000,
          fltp_data: Float32Array.from(
            { length: 48000 },
            (_, j) => 0.1 * Math.sin(j * 0.1)
          ),
        },
};
let clipUrl;
async function mount() {
  clipUrl = await makeClip();
  return renderEditor(bridge, {
    dynamicMediaFolder: { "./clip.webm": clipUrl },
    initialValues: { color: "red" },
    Controls({ update }) {
      const [label] = React.useState("Blue");
      return (
        <button type="button" onClick={() => update({ color: "blue" })}>
          {label}
        </button>
      );
    },
    transformFrame: (svg, { color }) => `\n  ${svg.replace("red", color)}\n`,
  });
}
const mounted = mount();
// Load a separately bundled SDK, as another widget on the same page would.
const otherSdk = () => import(new URL("renderer.js", location.href).href);
window.testReady = mounted.then(async editor => {
  await editor.ready;
  window.editor = editor;
  // Both standalone bridges and the mounted editor use the same filename.
  const other = await otherSdk();
  await Promise.all(
    [createRenderer, other.createRenderer].map(async (create, index) => {
      const seconds = index + 2;
      const renderer = create({
        ...bridge,
        get_static_audio_data_by_index: i =>
          i
            ? null
            : {
                name: "tone.wav",
                sample_rate: 48000,
                fltp_data: new Float32Array(48000 * seconds),
              },
        async prepare() {
          await Promise.resolve();
          if ((await load_audio_wasm_callback("tone.wav")) !== seconds)
            throw Error("Used another project's audio");
          return meta;
        },
      });
      try {
        await renderer.ready;
      } finally {
        renderer.dispose();
      }
    })
  );
});
window.pixelAtSource = async (x = 200, channel = 1) => {
  const url = document
    .querySelector(`#editor-preview image[x="${x}"]`)
    ?.getAttribute("href");
  if (!url) return -1;
  const picture = new Image();
  picture.src = url;
  await picture.decode();
  const context = document.createElement("canvas").getContext("2d");
  context.drawImage(picture, 0, 0);
  return context.getImageData(20, 20, 1, 1).data[channel];
};
window.testRender = async (format, renderer = "auto") => {
  const editor = await mounted;
  const pending = editor.render({ format, renderer });
  editor.update({ color: "red" });
  const blob = await pending;
  editor.update({ color: "blue" });
  const input = new Input({
    source: new BlobSource(blob),
    formats: ALL_FORMATS,
  });
  try {
    const video = await input.getPrimaryVideoTrack();
    const audio = await input.getPrimaryAudioTrack();
    const sound = await new AudioBufferSink(audio).getBuffer(0.2);
    if (!sound?.buffer.getChannelData(0).some(value => Math.abs(value) > 0.01))
      throw Error("Missing audio samples");
    const frames = [];
    for await (const item of new CanvasSink(video).canvases()) {
      const pixel = item.canvas.getContext("2d").getImageData(2, 2, 1, 1).data;
      if (pixel[2] < 200) throw Error("Wrong color");
      const ctx = item.canvas.getContext("2d");
      const [, green, blue] = ctx.getImageData(220, 220, 1, 1).data;
      const [red, , insetBlue] = ctx.getImageData(300, 220, 1, 1).data;
      if (
        green > 150 !== frames.length >= 6 ||
        blue > 120 !== Boolean(frames.length % 2) ||
        red < 220 ||
        insetBlue > 120 !== Boolean(Math.ceil(frames.length * 1.5) % 2)
      )
        throw Error("Wrong video source frame " + frames.length);
      frames.push(item.timestamp);
      if (Math.abs(item.timestamp - (frames.length - 1) / meta.fps) > 0.002)
        throw Error("Unexpected timestamp at frame " + frames.length);
    }
    return [video.codec, audio.codec, frames.length, frames.at(-1)];
  } finally {
    input.dispose();
  }
};
window.testDecoderCancel = async () => {
  const original = window.fetch;
  const controller = new AbortController();
  let request;
  window.fetch = (url, init) => {
    if (String(url) !== clipUrl) return original(url, init);
    request = init.signal;
    return new Promise((_, reject) => {
      request.addEventListener("abort", () => reject(request.reason), {
        once: true,
      });
      queueMicrotask(() => controller.abort());
    });
  };
  try {
    const render = window.editor.render({
      format: "webm",
      signal: controller.signal,
    });
    const error = await Promise.race([
      render.catch(reason => reason),
      new Promise(resolve => setTimeout(resolve, 3000)),
    ]);
    if (!request?.aborted || error !== controller.signal.reason)
      throw Error("Cancellation left a video request pending");
  } finally {
    window.fetch = original;
  }
};

window.testCancel = async () => {
  const editor = await mounted;
  const controller = new AbortController();
  try {
    await editor.render({
      format: "webm",
      signal: controller.signal,
      onProgress: () => controller.abort(),
    });
  } catch (error) {
    return error.name;
  }
};

window.disposeWhileLoading = () => {
  const url = URL.createObjectURL(
    new Blob(["WEBVTT\n\n"], { type: "text/vtt" })
  );
  const pending = renderEditor(
    {
      ...bridge,
      add_subtitles_source() {
        throw Error("Used a disposed bridge");
      },
    },
    { dynamicMediaFolder: { "./late.vtt": url } }
  );
  pending.dispose();
  return pending.ready
    .then(
      () => "ready",
      error => error.name
    )
    .finally(() => URL.revokeObjectURL(url));
};

function gradient() {
  return '<svg xmlns="http://www.w3.org/2000/svg" width="180" height="320" viewBox="0 0 180 320"><defs><linearGradient id="ramp"><stop stop-color="red"/><stop offset="1" stop-color="blue"/></linearGradient></defs><rect width="180" height="320" fill="url(#ramp)"/></svg>';
}

// A custom snapshot can use the legacy audio renderer even when its parent
// has a mixer. Its export must use the original PCM and never the waveform.
window.testStaticAudio = async () => {
  let reads = 0;
  const renderer = createRenderer({
    ...bridge,
    parameter_schema: () => '{"params":[]}',
    update_params: bridge.prepare,
    snapshot_params: () => ({ ...bridge, render_frame: gradient, free() {} }),
    create_audio_mixer() {
      throw Error("Used the live mixer for a snapshot");
    },
    get_static_audio_data_by_index(i) {
      if (!i) reads++;
      return bridge.get_static_audio_data_by_index(i);
    },
    get_static_audio_waveform_by_index(i) {
      const audio = bridge.get_static_audio_data_by_index(i);
      audio?.fltp_data.fill(0);
      return audio;
    },
  });
  try {
    await renderer.ready;
    if (reads) throw Error("Loaded playback samples before they were needed");
    const blob = await renderer.render({}, { format: "webm" });
    const input = new Input({
      source: new BlobSource(blob),
      formats: ALL_FORMATS,
    });
    try {
      const track = await input.getPrimaryAudioTrack();
      const sound = await new AudioBufferSink(track).getBuffer(0.2);
      if (reads !== 1 || !sound?.buffer.getChannelData(0).some(v => v < -0.05))
        throw Error("Export lost the original signed audio");
    } finally {
      input.dispose();
    }
  } finally {
    await renderer.dispose();
  }
};

window.testPlayers = async () => {
  const host = document.createElement("main");
  host.style.cssText = "width:700px;height:520px";
  document.body.append(host);
  const shadow = host.attachShadow({ mode: "open" });
  shadow.append(document.querySelector("style").cloneNode(true));
  const events = [];
  let mixers = 0;
  let released = 0;
  let fail = true;
  const source = {
    ...bridge,
    render_frame: gradient,
    render_preview_frame: gradient,
    create_audio_mixer() {
      mixers++;
      return {
        mix() {},
        free() {
          released++;
        },
      };
    },
  };
  const player = renderEditor(source, {
    container: shadow,
    initialValues: { title: "First" },
    volume: 30,
    muted: true,
    hideDock: true,
    transformFrame(svg, values, i) {
      if (fail && i > 0) throw Error("Broken frame");
      return svg;
    },
    onFrame: i => events.push(i),
    onPlay: () => events.push("play"),
    onPause: () => events.push("pause"),
    onEnded: () => events.push("ended"),
    onError: error => events.push(error.message),
    onChange: values => events.push(values.title),
  });
  await player.ready;
  window.other = {
    events,
    shadow,
    player,
    get mixers() {
      return mixers;
    },
    get released() {
      return released;
    },
    recover() {
      fail = false;
      player.update({ title: "Edited" });
      player.setMuted(false);
      player.setPlaybackRate(2);
      player.setLoop(false);
      player.seek(4);
      player.play();
    },
  };
};

const streamErrors = [];
window.testEmbed = async () => {
  const host = document.createElement("main");
  host.style.cssText = "width:800px;height:640px";
  document.body.append(host);
  document.documentElement.dataset.theme = "light";
  const embedded = renderEditor(
    {
      ...bridge,
      render_frame: gradient,
      render_preview_frame: gradient,
      prepare: async () => ({
        ...meta,
        width: 180,
        height: 320,
        backgroundColor: "transparent",
        durationInFrames: 30,
        name: "Test::Portrait",
        scenesTimeline: [{ name: "Only scene", start: 0, end: 30 }],
        audioMap: [
          { name: "tone.wav", start: 6, end: 18 },
          { name: "tone.wav", start: 12, end: 24 },
        ],
      }),
    },
    {
      container: host,
      theme: "dark",
      logo: <span>Custom mark</span>,
      initialValues: { blank: false },
      onError: error => streamErrors.push(error),
      transformFrame: (svg, data) => (data.blank ? "" : svg),
    }
  );
  await embedded.ready;
  embedded.seek(15);
  window.embedded = embedded;
};

window.testStream = async cancel => {
  const data = new Uint8Array(2_000_000);
  let length = 0;
  let state = "open";
  const failure = new Error(cancel === "frame" ? "Frame failed" : "Disk full");
  const blocked = cancel === "pending" || cancel === "frame";
  let interrupted = false;
  const stream = new WritableStream({
    write(chunk, sink) {
      if (cancel === "failure") throw failure;
      if (blocked) {
        return new Promise((_, reject) => {
          sink.signal.addEventListener(
            "abort",
            () => {
              interrupted = true;
              reject(sink.signal.reason);
            },
            { once: true }
          );
          if (cancel === "pending") queueMicrotask(() => controller.abort());
          setTimeout(
            () => reject(Error("Write never received cancellation")),
            3000
          );
        });
      }
      data.set(chunk.data, chunk.position);
      length = Math.max(length, chunk.position + chunk.data.length);
    },
    close() {
      state = "closed";
    },
    abort() {
      state = "aborted";
    },
  });
  const controller = new AbortController();
  const progress = [];
  const broken =
    cancel === "frame" &&
    createRenderer({
      ...bridge,
      render_frame() {
        // Rust errors cross wasm-bindgen as strings.
        throw failure.message;
      },
    });
  try {
    const options = {
      format: "webm",
      signal: controller.signal,
      onProgress: fraction => {
        if (fraction <= (progress.at(-1) ?? 0))
          throw Error("Progress went backwards");
        progress.push(fraction);
        if (cancel === true) {
          controller.abort("superseded");
          options.signal = new AbortController().signal;
        }
      },
    };
    if (broken) await broken.renderTo({}, stream, options);
    else await window.embedded.renderTo(stream, options);
  } catch (error) {
    if (stream.locked || (blocked && !interrupted)) throw error;
    if (broken && error instanceof Error && error.message === failure.message)
      return "failed";
    if (error === failure && streamErrors.pop() === failure) return "failed";
    if (error === controller.signal.reason && cancel && !streamErrors.length)
      return state;
    throw error;
  } finally {
    if (broken) await broken.dispose();
  }
  if (stream.locked || state !== "closed" || progress.at(-1) !== 1)
    throw Error("Incomplete stream");
  const input = new Input({
    source: new BlobSource(new Blob([data.subarray(0, length)])),
    formats: ALL_FORMATS,
  });
  try {
    const video = await input.getPrimaryVideoTrack();
    const audio = await input.getPrimaryAudioTrack();
    const sound = new AudioBufferSink(audio);
    for (const seconds of [0.2, 0.65, 1.25, 1.85, 2.25]) {
      const sample = await sound.getBuffer(seconds);
      const audible = sample?.buffer
        .getChannelData(0)
        .some(value => Math.abs(value) > 0.01);
      if (audible !== (seconds > 0.5 && seconds < 2))
        throw Error("Incorrect audio at " + seconds);
    }
    let frames = 0;
    for await (const item of new CanvasSink(video).canvases()) {
      const ctx = item.canvas.getContext("2d");
      if (
        ctx.getImageData(5, 100, 1, 1).data[0] < 200 ||
        ctx.getImageData(170, 100, 1, 1).data[2] < 200
      )
        throw Error("Missing SVG gradient");
      frames++;
    }
    return frames;
  } finally {
    input.dispose();
  }
};

async function checkColor(blob, channel, expected = meta.durationInFrames) {
  const input = new Input({
    source: new BlobSource(blob),
    formats: ALL_FORMATS,
  });
  try {
    const track = await input.getPrimaryVideoTrack();
    let count = 0;
    for await (const { canvas } of new CanvasSink(track).canvases()) {
      const pixel = canvas.getContext("2d").getImageData(1, 1, 1, 1).data;
      if (
        pixel[channel] < 220 ||
        pixel[(channel + 1) % 3] > 20 ||
        pixel[(channel + 2) % 3] > 20
      )
        throw Error("Leaked data between jobs at frame " + count);
      count++;
    }
    if (count !== expected) throw Error("Incomplete render");
  } finally {
    input.dispose();
  }
}

window.testWaveform = async () => {
  const host = document.createElement("main");
  host.style.cssText = "width:900px;height:600px";
  document.body.append(host);
  // At this scale, sampling every nth value misses the impulse at index 1.
  const samples = new Float32Array(32 * 48000);
  samples[1] = 0.9;
  samples[samples.length - 1] = -0.9;
  const end = 32 * meta.fps;
  const frame = () => '<svg xmlns="http://www.w3.org/2000/svg"/>';
  const player = renderEditor(
    {
      ...bridge,
      prepare: async () => ({
        ...meta,
        durationInFrames: end,
        scenesTimeline: [],
        audioMap: [{ name: "peaks.wav", start: 0, end }],
      }),
      render_frame: frame,
      render_preview_frame: frame,
      get_static_audio_data_by_index: i =>
        i
          ? null
          : { name: "peaks.wav", sample_rate: 48000, fltp_data: samples },
    },
    { container: host }
  );
  try {
    await player.ready;
    for (let i = 0; i < 120; i++) {
      await new Promise(requestAnimationFrame);
      const canvas = host.querySelector(".ff-clip canvas");
      if (!canvas?.width || !canvas.height) continue;
      const { width, height } = canvas;
      const pixels = canvas
        .getContext("2d")
        .getImageData(0, Math.floor(height / 4), width, 1).data;
      if (pixels[3] && pixels.at(-1) && !pixels[4 * Math.floor(width / 2) + 3])
        return;
    }
    throw Error(
      "Timeline lost a peak at the start or end of a zoomed-out clip"
    );
  } finally {
    player.dispose();
    host.remove();
  }
};

// A mixer that makes sound, whose level is a parameter, in a bridge that can panic.
window.testMix = async () => {
  const host = document.createElement("main");
  host.style.cssText = "width:700px;height:520px";
  document.body.append(host);
  let gain = 0.5;
  let title = "";
  let mixers = 0;
  const metadata = () => ({
    ...meta,
    durationInFrames: 1200,
    audioMap:
      title === "Silent" ? [] : [{ name: "tone.wav", start: 0, end: 1200 }],
    audioKey: String(gain),
  });
  function apply(json) {
    const data = { gain: 0.5, title: "", ...JSON.parse(json) };
    // A WASM trap leaves a synchronous export as an exception.
    if (data.gain < 0) throw new WebAssembly.RuntimeError("unreachable");
    ({ gain, title } = data);
    return Promise.resolve(metadata());
  }
  const source = {
    ...bridge,
    get_static_audio_data_by_index: () => null,
    parameter_schema: () =>
      JSON.stringify({
        params: [
          { name: "gain", control: "number", type: "number", default: 0.5 },
          { name: "title", control: "text", type: "string", default: "" },
          { name: "size", control: "number", type: "number", default: 500 },
        ].map(p => ({ ...p, value: p.default, choices: [] })),
      }),
    prepare: async () => metadata(),
    render_frame: () =>
      `<svg xmlns="http://www.w3.org/2000/svg"><text>${title}</text></svg>`,
    render_preview_frame: gradient,
    update_params: apply,
    snapshot_params(json) {
      return { ...source, prepare: () => apply(json), free() {} };
    },
    create_audio_mixer(skipMissing) {
      if (!skipMissing) throw Error("The preview must skip missing files");
      mixers++;
      const level = gain;
      const constant = title === "Constant";
      return {
        mix(start, left, right) {
          // Effects take time, so a block can be ready after it was due.
          const ready = performance.now() + 15;
          while (performance.now() < ready);
          for (let i = 0; i < left.length; i++)
            left[i] = right[i] =
              level * (constant ? 1 : Math.sin((start + i) / 20));
        },
        free() {},
      };
    },
  };
  const player = renderEditor(source, { container: host, volume: 100 });
  await player.ready;
  window.mix = {
    host,
    player,
    get mixers() {
      return mixers;
    },
    // Overlapping blocks add up, also when resampled at another speed.
    async loudest(seconds) {
      const context = clocks.at(-1);
      const recorder = context.createScriptProcessor(1024, 1, 1);
      let max = 0;
      recorder.onaudioprocess = event => {
        max = Math.max(max, ...event.inputBuffer.getChannelData(0));
      };
      context.analyser.connect(recorder);
      recorder.connect(context.destination);
      await new Promise(resolve => setTimeout(resolve, seconds * 1000));
      context.analyser.disconnect(recorder);
      recorder.disconnect();
      return max;
    },
    get peak() {
      const samples = new Float32Array(2048);
      clocks.at(-1).analyser.getFloatTimeDomainData(samples);
      return Math.max(...samples);
    },
  };
};

// StrictMode and pages with several players load one module at the same time.
window.testParallelLoad = async () => {
  let instances = 0;
  const project = {
    async default() {
      await new Promise(resolve => setTimeout(resolve, 5));
      instances++;
    },
    create_wasm_bridge: () => ({ ...bridge, free() {} }),
  };
  const other = await otherSdk();
  if (other.loadRenderer === loadRenderer) throw Error("Expected two bundles");
  const module = Promise.resolve(project);
  const renderers = await Promise.all([
    loadRenderer(module),
    loadRenderer(module),
    other.loadRenderer(module),
  ]);
  renderers.forEach(renderer => renderer.dispose());
  if (instances !== 1) throw Error("Started " + instances + " WASM instances");
};

// Reapplying the rate or refreshing the mix must preserve elapsed subframes.
window.testPlaybackEdits = async () => {
  const host = document.createElement("main");
  document.body.append(host);
  let frame = 0;
  let released = 0;
  let finish;
  const video = { ...meta, audioMap: [], durationInFrames: 120 };
  const renderer = await loadRenderer(
    Promise.resolve({
      async default() {},
      create_wasm_bridge: () => ({
        ...bridge,
        render_frame: gradient,
        render_preview_frame: gradient,
        prepare: async () => video,
        parameter_schema: () => '{"params":[]}',
        async update_params(json) {
          if (JSON.parse(json).hold)
            await new Promise(resolve => {
              finish = resolve;
            });
          return { ...video, audioKey: json };
        },
        snapshot_params() {},
        free() {
          released++;
        },
      }),
    })
  );
  const player = renderEditor(renderer, {
    container: host,
    onFrame: n => {
      frame = n;
    },
  });
  await player.ready;
  const original = performance.now;
  let time = performance.now();
  try {
    performance.now = () => time;
    player.play();
    time += 1010;
    await new Promise(requestAnimationFrame);
    player.setPlaybackRate(1);
    await new Promise(requestAnimationFrame);
    if (frame !== 12)
      throw Error("Reapplying the same rate jumped to " + frame);
    for (let gain = 1; gain <= 10; gain++) {
      time += 25;
      player.update({ gain });
      await new Promise(requestAnimationFrame);
    }
    if (frame !== 15) throw Error("Playback jumped or stalled at " + frame);
    player.update({ hold: true });
    const done = renderer.dispose();
    if (host.childElementCount || released)
      throw Error("Disposed during a WASM borrow");
    finish();
    await done;
    if (released !== 1) throw Error("Did not release the bridge exactly once");
  } finally {
    performance.now = original;
    finish?.();
    await renderer.dispose();
    host.remove();
  }
};

// A valid family name for the native renderer, but not for an SVG attribute.
window.testFontFamily = async () => {
  const host = document.createElement("main");
  host.style.cssText = "width:700px;height:520px";
  document.body.append(host);
  const draw = () => '<svg font-family="Inter 18pt"><text>a</text></svg>';
  const player = renderEditor(
    { ...bridge, render_frame: draw, render_preview_frame: draw },
    { container: host }
  );
  await player.ready;
  const family = getComputedStyle(host.querySelector(".ff-preview text"));
  if (family.fontFamily !== '"Inter 18pt"')
    throw Error("Wrong family: " + family.fontFamily);
  player.dispose();
  host.remove();
};

// React cannot create an element with an invalid name.
window.testBrokenMarkup = async () => {
  const host = document.createElement("main");
  host.style.cssText = "width:700px;height:520px";
  document.body.append(host);
  const errors = [];
  const player = renderEditor(
    { ...bridge, render_frame: gradient, render_preview_frame: gradient },
    {
      container: host,
      initialValues: { name: "good" },
      transformFrame: (svg, { name }) =>
        svg.replace("</svg>", `<${name}/></svg>`),
      onError: error => errors.push(error.name),
    }
  );
  await player.ready;
  const settle = () => new Promise(resolve => setTimeout(resolve, 50));
  const shown = () => host.querySelector(".ff-preview svg")?.lastChild.nodeName;
  player.play();
  player.update({ name: "3" });
  await settle();
  if (shown() !== "good" || errors.join() !== "InvalidCharacterError")
    throw Error(`Broken markup replaced the player: ${shown()} ${errors}`);
  if (!host.querySelector("button[aria-label=Play]"))
    throw Error("Playback continued without a picture");
  player.update({ name: "fixed" });
  await settle();
  if (shown() !== "fixed") throw Error("The player did not recover");
  player.dispose();
  host.remove();
};

// A render starts an image load shared with a paused player.
window.testShaderHold = async () => {
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = 4;
  const images = [canvas.toDataURL(), "/pending.png"];
  const host = document.createElement("main");
  host.style.cssText = "width:700px;height:520px";
  document.body.append(host);
  let last = 0;
  const pending = Promise.withResolvers();
  const player = renderEditor(
    {
      ...bridge,
      prepare: async () => ({ ...meta, hasAudio: false, audioMap: [] }),
      render_frame(i) {
        last = Number(i);
        if (last === 1) pending.resolve();
        return '<svg xmlns="http://www.w3.org/2000/svg"><image href="fframes:shader-0" width="640" height="360"/></svg>';
      },
      render_preview_frame: gradient,
      take_shader_draws: () => [
        {
          shader: last < 2 ? "one" : "two",
          uniforms: [["photo", images[Math.min(last, 1)]]],
        },
      ],
    },
    {
      container: host,
      shaders: () => ({ draw: () => canvas, dispose() {} }),
    }
  );
  await player.ready;
  const layer = () => host.querySelector(".ff-preview image");
  const settle = () => new Promise(resolve => setTimeout(resolve, 100));
  player.seek(0);
  await settle();
  if (layer()?.getAttribute("preserveAspectRatio") !== "none")
    throw Error("The rasterized shader must fill its original bounds");
  const job = new AbortController();
  const stream = new WritableStream();
  const rendering = player
    .renderTo(stream, { format: "webm", signal: job.signal })
    .catch(e => e);
  await pending.promise;
  player.seek(1);
  await settle();
  if (!layer()) throw Error("Shader layer vanished while its image loads");
  if (!player.buffering) throw Error("The paused shader is still loading");
  player.seek(2);
  await settle();
  if (layer()) throw Error("Another shader's picture was reused");
  job.abort();
  if (
    (await Promise.race([rendering, settle()])) !== job.signal.reason ||
    stream.locked
  )
    throw Error("Pending shader input blocked cancellation");
  window.shader = { player, host, layer };
};

// Text painted directly on the canvas must look like the browser's SVG text.
window.testCanvasText = async () => {
  const font = async url =>
    new Uint8Array(await fetch(url).then(response => response.arrayBuffer()));
  const data = await font("/font.ttf");
  const other = await font("/other.ttf");
  const info = { name: "DM Sans", weight: 500, style: "Normal" };
  for (const weight of [400, 500, 700]) {
    const project = createRenderer({
      ...bridge,
      get_static_audio_data_by_index: () => null,
      get_static_font_data_by_index: i =>
        i ? undefined : { data, info, name: "DMSans-Medium.ttf" },
      prepare: async () => ({
        ...meta,
        durationInFrames: 1,
        hasAudio: false,
        audioMap: [],
      }),
      render_frame: () =>
        `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360"><text x="40" y="200" fill="white" font-family="DM Sans" font-size="120" font-weight="${weight}">Hamburg</text></svg>`,
    });
    const container = document.createElement("main");
    document.body.append(container);
    const player = renderEditor(project, { container });
    await player.ready;
    const width = () =>
      container.querySelector(".ff-preview text").getComputedTextLength();
    const before = width();
    const text = container.querySelector(
      '.ff-preview text[font-family="DM Sans"]'
    );
    if (!text || !getComputedStyle(text).fontFamily.startsWith("fframes-"))
      throw Error("The preview lost its font or the original SVG selector");
    // A second video can ship a different file with exactly the same family name.
    const second = (await otherSdk()).createRenderer({
      ...bridge,
      get_static_font_data_by_index: i =>
        i
          ? undefined
          : { data: other, info: { ...info, weight: 700 }, name: "other.ttf" },
    });
    await second.ready;
    if (!before || width() !== before)
      throw Error("The other project changed preview text");
    const ink = [];
    for (const renderer of ["auto", "svg"]) {
      const blob = await project.render(
        {},
        { format: "webm", renderer, videoBitrate: 8_000_000 }
      );
      const input = new Input({
        source: new BlobSource(blob),
        formats: ALL_FORMATS,
      });
      const track = await input.getPrimaryVideoTrack();
      const { canvas } = await new CanvasSink(track).getCanvas(0);
      const pixels = canvas.getContext("2d").getImageData(0, 0, 640, 360).data;
      ink.push(pixels.reduce((sum, v, i) => (i % 4 ? sum : sum + v), 0));
      input.dispose();
    }
    await second.dispose();
    await project.dispose();
    container.remove();
    if (Math.abs(ink[0] / ink[1] - 1) > 0.03)
      throw Error(`Text at weight ${weight} has ${ink[0] / ink[1]}x the ink`);
  }
};

// The canvas must draw what the browser's SVG draws, and a video frame may
// pass through a PNG only where the SDK warns about it.
window.testCanvasFrames = async () => {
  const picture = document.createElement("canvas");
  picture.width = 320;
  picture.height = 240;
  const paint = picture.getContext("2d");
  const sky = paint.createLinearGradient(0, 0, 320, 240);
  sky.addColorStop(0, "#0af");
  sky.addColorStop(1, "#f50");
  paint.fillStyle = sky;
  paint.fillRect(0, 0, 320, 240);
  paint.fillStyle = "#fff";
  paint.fillRect(40, 30, 60, 60);
  const video = (attributes = "") =>
    `<image href="fframes:shader-0" width="640" height="360" ${attributes}/>`;
  const outlined =
    'font-family="DM Sans" font-size="90" font-weight="500" fill="#fff" stroke="#c00" stroke-width="12"';
  const cases = {
    fit: video('preserveAspectRatio="xMidYMid meet"'),
    slice: video('preserveAspectRatio="xMinYMax slice"'),
    stretch: video('preserveAspectRatio="none"'),
    align: video('preserveAspectRatio="xMaxYMid"'),
    inherited: `<g color="red"><defs><linearGradient id="red"><stop stop-color="currentColor"/></linearGradient></defs></g>${video('preserveAspectRatio="xMidYMid meet"')}<rect width="80" height="360" opacity=".5" fill="url(#red)"/>`,
    rounded: `<defs><clipPath id="c"><rect x="100" y="40" width="400" height="280" rx="60"/></clipPath></defs>${video('clip-path="url(#c)" opacity="0.7"')}`,
    opacity: `<rect width="300" height="300" opacity="0.5" fill="white" stroke="white" stroke-opacity="0.5"/><rect x="320" width="300" height="300" opacity="0.5" fill="white" stroke="white"/>`,
    root: `${video()}<rect width="300" height="300"/>`,
    clip: `<defs><clipPath id="u"><path d="M0 0H400V360H0Z"/><path d="M200 0V360H640V0Z"/></clipPath></defs>${video('clip-path="url(#u)"')}`,
    textPath: `<path id="p" d="M20 200H640"/>${video()}<text fill="white" font-size="95"><textPath href="#p">Hello</textPath></text>`,
    outline: `${video()}<text x="40" y="200" ${outlined} stroke-linejoin="round" paint-order="stroke">Way</text><text x="340" y="200" ${outlined}>MW</text>`,
    group: `${video()}<g opacity="0.5" transform="rotate(8)"><rect x="60" y="40" width="300" height="160" rx="30" ry="50" fill="#093" stroke="#fff" stroke-width="14"/><circle cx="330" cy="150" r="80" fill="#fff"/></g><rect x="420" y="220" width="160" height="90" opacity="0.5" fill="#00f" stroke="#ff0" stroke-width="20"/>`,
    strokes: `${video()}<path d="M60 300L160 60L260 300" fill="none" stroke="#fff" stroke-width="30"/><path d="M330 300L430 60L530 300" fill="none" stroke="#ff0" stroke-opacity="0.6" stroke-width="30" stroke-linecap="round" stroke-linejoin="bevel"/><path d="M565 340L590 120L615 340" fill="none" stroke="#fff" stroke-width="16"/><ellipse cx="320" cy="60" rx="90" ry="30" fill-opacity="0.4" fill="#000"/>`,
    // The canvas cannot draw these. They become layers around the video.
    layers: `<defs><linearGradient id="g"><stop stop-color="#f0f"/><stop offset="1" stop-color="#0f0"/></linearGradient></defs><rect width="640" height="360" fill="url(#g)"/><g transform="translate(120 60) scale(.6)"><g transform="rotate(5)">${video()}<rect x="40" y="40" width="200" height="100" fill="url(#g)"/></g></g><text x="40" y="330" font-family="DM Sans" font-size="60" fill="url(#g)">Over</text>`,
    slow: `<filter id="b"><feGaussianBlur stdDeviation="6"/></filter>${video('filter="url(#b)"')}`,
  };
  const data = new Uint8Array(
    await fetch("/font.ttf").then(response => response.arrayBuffer())
  );
  const info = { name: "DM Sans", weight: 500, style: "Normal" };
  const { toDataURL } = HTMLCanvasElement.prototype;
  const { warn } = console;
  const report = [];
  for (const [name, markup] of Object.entries(cases)) {
    const alpha = name === "inherited";
    const project = createRenderer(
      {
        ...bridge,
        get_static_audio_data_by_index: () => null,
        get_static_font_data_by_index: i =>
          i ? undefined : { data, info, name: "DMSans-Medium.ttf" },
        prepare: async () => ({
          ...meta,
          backgroundColor: alpha ? "transparent" : "black",
          durationInFrames: 1,
          hasAudio: false,
          audioMap: [],
        }),
        render_frame: () =>
          `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360" viewBox="0 0 640 360"${name === "root" ? ' fill="white"' : ""}>${markup}</svg>`,
        take_shader_draws: () => [{ shader: "picture", uniforms: [] }],
      },
      { shaders: () => ({ draw: () => picture, dispose() {} }) }
    );
    const pictures = [];
    let encoded = 0;
    const warnings = [];
    for (const renderer of ["auto", "svg"]) {
      if (renderer === "auto") {
        HTMLCanvasElement.prototype.toDataURL = function (...options) {
          encoded++;
          return toDataURL.apply(this, options);
        };
        console.warn = message => warnings.push(message);
      }
      const blob = await project
        .render({}, { format: "webm", renderer, videoBitrate: 20_000_000 })
        .finally(() => {
          HTMLCanvasElement.prototype.toDataURL = toDataURL;
          console.warn = warn;
        });
      const input = new Input({
        source: new BlobSource(blob),
        formats: ALL_FORMATS,
      });
      const track = await input.getPrimaryVideoTrack();
      const { canvas } = await new CanvasSink(track, { alpha }).getCanvas(0);
      const pixels = canvas.getContext("2d").getImageData(0, 0, 640, 360).data;
      if (alpha && (Math.abs(pixels[3] - 128) > 2 || pixels[639 * 4 + 3] > 2))
        throw Error(`Lost WebM transparency in ${renderer}`);
      pictures.push(pixels);
      input.dispose();
    }
    project.dispose();
    // Antialiasing may differ by a step along an edge, a misplaced part does not.
    const [auto, svg] = pictures;
    let wrong = 0;
    for (let i = 0; i < svg.length; i += 4)
      if (
        Math.max(...[0, 1, 2].map(c => Math.abs(auto[i + c] - svg[i + c]))) > 48
      )
        wrong++;
    report.push(`${name}: ${wrong} pixels, ${encoded} PNG`);
    if (wrong > 230) throw Error("Different picture. " + report.join("; "));
    const slow = ["root", "clip", "textPath", "slow"].includes(name);
    if (
      encoded !== Number(slow) ||
      warnings.length !== Number(slow) ||
      (name === "slow" && !warnings[0].includes('<image filter="url(#b)">'))
    )
      throw Error(`Slow path in ${name}: ${encoded} PNG, ${warnings}`);
  }
  return report.join("; ");
};

window.testModules = async () => {
  let initialized = false;
  let released = 0;
  let sampleRate;
  let fail = true;
  const module = Promise.resolve({
    async default() {
      initialized = true;
    },
    create_wasm_bridge() {
      if (!initialized) throw Error("Created bridge before initialization");
      return {
        ...bridge,
        add_audio_source(_name, rate) {
          sampleRate = rate;
        },
        async prepare() {
          if (fail) throw "Missing input";
          return meta;
        },
        free() {
          released++;
        },
      };
    },
  });
  const error = await loadRenderer(module).catch(reason => reason);
  if (
    !(error instanceof Error) ||
    error.message !== "Missing input" ||
    released !== 1
  )
    throw Error(
      "Failed project did not release its bridge and report the error"
    );
  fail = false;
  const video = await loadRenderer(module, {
    dynamicMediaFolder: { "audio.mp3": "/audio.mp3" },
  });
  if (sampleRate !== 44100) throw Error("Resampled before audio analysis");
  if ((await video.ready).durationInFrames !== 12) throw Error("Wrong project");
  video.dispose();
  video.dispose();
  if (released !== 2) throw Error("Expected exactly one release per project");
};

window.testRenderer = async () => {
  const source = {
    ...bridge,
    get_static_audio_data_by_index: () => null,
    prepare: async () => ({
      ...meta,
      audioMap: [],
      scenesTimeline: [],
      width: 64,
      height: 64,
    }),
    render_frame: () => '<svg><rect width="64" height="64"/></svg>',
  };
  source.render_preview_frame = source.render_frame;
  // A failed mount must not keep ownership of the caller's bridge.
  try {
    renderEditor(source, { initialValues: { bad() {} } });
    throw Error("Accepted a function as project data");
  } catch (error) {
    if (error.name !== "DataCloneError") throw error;
  }
  const renderer = createRenderer(source, {
    editFrame(svg, data) {
      svg.querySelector("rect").setAttribute("fill", data.style.fill);
    },
  });
  const original = { style: { fill: "red" } };
  let progress = 0;
  const config = { format: "webm" };
  const initial = renderer.render(original, config);
  const player = renderEditor(renderer, {
    initialValues: original,
    onRenderProgress: value => {
      progress = value;
    },
    logo: false,
    presets: [{ label: "Red", values: original }],
  });
  original.style.fill = "blue";
  await player.ready;
  if (document.querySelector(".ff-project-logo, .ff-counter img"))
    throw Error("Logo was not hidden");
  const saved = player.getValues();
  saved.style.fill = "lime";
  if (player.getValues().style.fill !== "red")
    throw Error("Player values leaked");
  const green = renderer.render(saved, config);
  player.update(original);
  const blue = player.render(config);
  player.reset();
  if (player.getValues().style.fill !== "red")
    throw Error("Reset lost initial values");
  await Promise.all([
    initial.then(blob => checkColor(blob, 0)),
    green.then(blob => checkColor(blob, 1)),
    blue.then(blob => checkColor(blob, 2)),
  ]);
  if (progress !== 1) throw Error("Missing player render progress");

  const direct = renderer.render(original, config);
  const fromPlayer = player.render(config);
  player.dispose();
  const reason = await fromPlayer.then(
    () => "success",
    err => err.name
  );
  if (reason !== "AbortError")
    throw Error("Disposing the player did not cancel its job");
  await checkColor(await direct, 2);
  await checkColor(await renderer.render(saved, config), 1);

  const attached = renderEditor(renderer, { initialValues: original });
  await attached.ready;
  renderer.dispose();
  renderer.dispose();
  if (document.getElementById("fframes-editor"))
    throw Error("Detached UI still mounted");
  const disposed = await renderer.render(saved).then(
    () => "success",
    err => err.name
  );
  if (disposed !== "AbortError") throw Error("Disposed renderer accepted work");
  if (window.__fframes_get_video_frame) throw Error("Leaked WASM callback");
};

window.testParameters = async () => {
  let legacyError;
  try {
    createRenderer({ ...bridge, parameter_schema: () => '{"params":[]}' });
  } catch (error) {
    legacyError = error;
  }
  if (!legacyError?.message.includes("Rebuild"))
    throw Error("An outdated bridge must not silently ignore the input");
  const defaults = {
    title: "Default",
    frames: 12,
    color: "#ff0000",
    align: "RIGHT",
  };
  const parameters = [
    { name: "title", type: "string", control: "text" },
    { name: "frames", type: "integer", control: "number" },
    { name: "color", type: "string", control: "color" },
    { name: "greeting", type: "string", control: "text" },
    {
      name: "align",
      type: "string",
      control: "select",
      choices: ["left", "right"],
    },
    { name: "dark", type: "boolean", control: "checkbox" },
    { name: "accent", type: "string", control: "color" },
    { name: "size", type: "integer", control: "slider", range: [1, 8] },
    { name: "id", type: "integer", control: "slider", range: [0, 2 ** 53] },
  ].map(p => ({
    choices: [],
    ...p,
    default: defaults[p.name] ?? null,
    value: defaults[p.name] ?? null,
  }));

  let active = defaults;
  let snapshots = 0;
  function metadata(data) {
    return {
      ...meta,
      name: "Test::Parameters",
      backgroundColor: "lime",
      hasAudio: false,
      audioMap: [],
      durationInFrames: data.frames,
      scenesTimeline: data.frames === 12 ? meta.scenesTimeline : [],
    };
  }
  function frame(data) {
    if (data.title === "Blank") return "";
    return `<svg xmlns="http://www.w3.org/2000/svg" width="640" height="360">
      <rect width="640" height="360" fill="${data.color}"/><text y="80">${data.title}</text>
    </svg>`;
  }
  function resolve(json) {
    const data = JSON.parse(json);
    const color = data.title === "Fast" ? "#0000ff" : defaults.color;
    const resolved = { ...defaults, color, ...data };
    if (data.title === "Fast" && data.align === undefined)
      delete resolved.align;
    return resolved;
  }
  const project = createRenderer({
    ...bridge,
    get_static_audio_data_by_index: () => null,
    parameter_schema: () => JSON.stringify({ params: parameters }),
    parameter_values: () => JSON.stringify(active),
    async prepare() {
      throw Error("Only the user upload exists. Apply overrides first.");
    },
    render_frame: () => frame(active),
    render_preview_frame: () => frame(active),
    async update_params(json) {
      const data = resolve(json);
      if (!Number.isInteger(data.frames) || data.frames < 1)
        throw Error("Invalid frame count");
      await new Promise(resolve => setTimeout(resolve, 8));
      active = data;
      return metadata(data);
    },
    snapshot_params(json) {
      const data = resolve(json);
      snapshots++;
      return {
        prepare: async () => metadata(data),
        render_frame() {
          if (data.title === "trap") throw new WebAssembly.RuntimeError("trap");
          return frame(data);
        },
        free() {
          snapshots--;
          if (data.title === "trap")
            throw Error(
              "attempted to take ownership of Rust value while it was borrowed"
            );
        },
      };
    },
  });
  const player = renderEditor(project, {
    onChange(values) {
      window.savedInputs = values;
      if (values.title === "Before ready") player.update({ title: "Initial" });
    },
    onFrame(frame) {
      if (frame === 4 && active.frames === 5)
        player.update({ title: "Clamped" });
    },
  });
  player.update({ title: "Before ready" });
  await player.ready;
  if (active.title !== "Initial") throw Error("Lost early edit");
  player.seek(10);
  player.update({ title: "First" });
  player.update({ title: "Second" });
  player.update({ title: "Last" });
  const config = { format: "webm" };
  await checkColor(
    await project.render({ title: "Blank", frames: 2 }, config),
    1,
    2
  );
  await checkColor(
    await project.render({ title: "Fast", frames: 2 }, config),
    2,
    2
  );
  await checkColor(
    await project.render(
      { title: "Fast", frames: 2, color: defaults.color },
      config
    ),
    0,
    2
  );
  const trap = await project
    .render({ title: "trap" }, config)
    .catch(error => error);
  if (!(trap.cause instanceof WebAssembly.RuntimeError))
    throw Error("Lost WASM frame error");
  const first = project.render(
    { ...project.defaults, frames: 6, color: "#0000ff" },
    config
  );
  const second = player.render(config);
  await Promise.all([
    first.then(blob => checkColor(blob, 2, 6)),
    second.then(blob => checkColor(blob, 0)),
  ]);
  if (active.title !== "Last" || snapshots !== 0)
    throw Error("Stale parameter snapshot");
  const controller = new AbortController();
  const error = await project
    .render(project.defaults, {
      ...config,
      signal: controller.signal,
      onProgress: () => controller.abort(),
    })
    .then(
      () => null,
      reason => reason
    );
  if (error?.name !== "AbortError" || snapshots !== 0)
    throw Error("Leaked cancelled snapshot");
  window.parameterPlayer = player;
  window.parameterProject = project;
};

window.testEarlyAbort = async () => {
  const waiting = Promise.withResolvers();
  const preparing = Promise.withResolvers();
  const snapshot = Promise.withResolvers();
  let started = 0;
  let freed = 0;
  const renderer = createRenderer({
    ...bridge,
    prepare: () => waiting.promise,
    parameter_schema: () => '{"params":[]}',
    update_params: async () => meta,
    snapshot_params: () => ({
      ...bridge,
      prepare() {
        started++;
        preparing.resolve();
        return snapshot.promise;
      },
      free() {
        freed++;
      },
    }),
  });
  const job = new AbortController();
  let aborted;
  const stream = new WritableStream({
    write() {
      throw Error("Wrote a frame before media was ready");
    },
    abort(error) {
      aborted = error;
    },
  });
  const promise = renderer.renderTo({}, stream, { signal: job.signal });
  if (!stream.locked) throw Error("File was left open for other writers");
  job.abort();
  const error = await promise.catch(reason => reason);
  if (error !== aborted || error?.name !== "AbortError" || stream.locked)
    throw Error("Cancelling before ready must abort and release the file");
  waiting.resolve(meta);
  await renderer.ready;
  const file = new WritableStream();
  const cancel = new AbortController();
  const pending = renderer
    .renderTo({}, file, { signal: cancel.signal })
    .catch(e => e);
  await preparing.promise;
  cancel.abort();
  if ((await pending) !== cancel.signal.reason || file.locked || freed)
    throw Error(
      "Cancelling a snapshot must release only the file while WASM is busy"
    );
  // The first prepare is still borrowing its snapshot. A second job that
  // never entered WASM can release its snapshot immediately.
  const queued = new AbortController();
  const next = renderer.render({}, { signal: queued.signal }).catch(e => e);
  await new Promise(requestAnimationFrame);
  queued.abort();
  if ((await next) !== queued.signal.reason || freed !== 1)
    throw Error("Cancelled snapshot remained queued");
  snapshot.resolve(meta);
  await new Promise(requestAnimationFrame);
  if (started !== 1 || freed !== 2)
    throw Error("Cancelled snapshot was prepared or leaked");
  const unsupported = await renderer
    .render({}, { format: "invalid" })
    .catch(reason => reason);
  if (!(unsupported instanceof TypeError))
    throw Error("Invalid format silently changed");
  renderer.dispose();
};
