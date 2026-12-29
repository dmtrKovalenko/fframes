import {
  AudioBufferSource,
  BufferTarget,
  CanvasSource,
  Mp4OutputFormat,
  Output,
  StreamTarget,
  WebMOutputFormat,
  QUALITY_HIGH,
  canEncodeAudio,
  canEncodeVideo,
} from "mediabunny";
import type {
  RenderOptions,
  VideoMeta,
  VideoWrite,
  WasmController,
} from "../renderer";
import {
  assets,
  type Assets,
  createRasterizer,
  type FrameSource,
} from "./FrameRenderer";
import { mixBlock, openMixer, sampleRate } from "./AudioMixer";

export type JobOptions = RenderOptions & {
  signal: AbortSignal;
  abort: (reason: unknown) => void;
};

// A second of PCM at a time. Keep audio close to the video mux position and
// avoid allocating a second complete copy of a long soundtrack.
async function mixLegacy(meta: VideoMeta, project: Assets, frame: number) {
  const rate = sampleRate;
  const start = frame / meta.fps;
  const end = Math.min(start + 1, meta.durationInFrames / meta.fps);
  const samples = Math.ceil(
    (Math.min(meta.fps, meta.durationInFrames - frame) * rate) / meta.fps
  );
  const ctx = new OfflineAudioContext(2, samples, rate);
  for (const track of meta.audioMap ?? []) {
    const at = track.start / meta.fps;
    const from = Math.max(start, at);
    const until = Math.min(end, track.end / meta.fps);
    if (until <= from) continue;
    const buffer = project.audio.get(track.name);
    if (!buffer) throw new Error("Missing audio: " + track.name);
    if (from - at >= buffer.duration) continue;
    const source = ctx.createBufferSource();
    source.buffer = buffer;
    source.connect(ctx.destination);
    source.start(from - start, from - at, until - from);
  }
  return ctx.startRendering();
}

export async function encode(
  controller: WasmController,
  meta: VideoMeta,
  render: FrameSource,
  options: JobOptions
): Promise<Blob> {
  const target = new BufferTarget();
  await encodeInto(controller, meta, render, target, options);
  if (!target.buffer?.byteLength) throw new Error("Empty video output");
  return new Blob([target.buffer], {
    type: "video/" + (options.format ?? "mp4"),
  });
}

export async function encodeToStream(
  controller: WasmController,
  meta: VideoMeta,
  render: FrameSource,
  options: JobOptions,
  writer: WritableStreamDefaultWriter<VideoWrite>
): Promise<void> {
  // Output.cancel() also closes its target. Only commit the caller's file on
  // success. Forward each write promise to preserve encoder backpressure.
  const { signal } = options;
  const sink = new WritableStream<VideoWrite>({
    // Mediabunny waits for backpressure but does not observe each write's
    // rejection. Fail the job with the original error instead.
    write: chunk => {
      if (!signal.aborted) return writer.write(chunk).catch(options.abort);
    },
  });
  // A pending write may itself be waiting for the stream's abort signal.
  const abort = () => void writer.abort(signal.reason).catch(() => {});
  signal.addEventListener("abort", abort, { once: true });
  try {
    await encodeInto(controller, meta, render, new StreamTarget(sink), options);
    signal.throwIfAborted();
    await writer.close();
  } finally {
    signal.removeEventListener("abort", abort);
  }
}

async function encodeInto(
  controller: WasmController,
  meta: VideoMeta,
  render: FrameSource,
  target: BufferTarget | StreamTarget,
  options: JobOptions
) {
  const { signal, onProgress, format = "mp4" } = options;
  signal.throwIfAborted();
  if (format !== "mp4" && format !== "webm") {
    throw new TypeError("Render format must be mp4 or webm");
  }
  if (
    options.renderer !== undefined &&
    options.renderer !== "auto" &&
    options.renderer !== "svg"
  ) {
    throw new TypeError("Frame renderer must be auto or svg");
  }
  const { width, height, fps, durationInFrames } = meta;
  const mp4 = format === "mp4";
  const codec = mp4 ? "avc" : "vp9";
  const audioCodec = mp4 ? "aac" : "opus";
  const hasAudio = !!meta.audioMap?.length;
  const encoding = {
    bitrate: options.videoBitrate ?? QUALITY_HIGH,
    hardwareAcceleration: options.hardwareAcceleration ?? "no-preference",
    latencyMode: "quality" as const,
  };
  if (
    !(await canEncodeVideo(codec, { width, height, ...encoding })) ||
    (hasAudio &&
      !(await canEncodeAudio(audioCodec, {
        sampleRate,
        numberOfChannels: 2,
      })))
  ) {
    throw new Error(
      `Cannot encode ${format} at ${width}×${height} in this browser. Try ${mp4 ? "WebM" : "MP4"}.`
    );
  }
  signal.throwIfAborted();
  const canvas = document.createElement("canvas");
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d", { alpha: false });
  if (!ctx) throw new Error("Canvas unavailable");
  const output = new Output({
    target,
    format: mp4 ? new Mp4OutputFormat() : new WebMOutputFormat(),
  });
  const video = new CanvasSource(canvas, {
    codec,
    ...encoding,
    keyFrameInterval: options.keyFrameInterval,
  });
  output.addVideoTrack(video, { frameRate: fps });
  const audio = hasAudio
    ? new AudioBufferSource({ codec: audioCodec, bitrate: 192000 })
    : null;
  if (audio) output.addAudioTrack(audio);
  const project = assets(controller);
  const rasterizer = createRasterizer(
    controller,
    meta,
    ctx,
    render,
    options.renderer
  );
  const mixer = openMixer(meta);
  try {
    await output.start();
    for (let i = 0; i < durationInFrames; i++) {
      signal.throwIfAborted();
      if (audio && i % fps === 0) {
        const length = Math.round(
          Math.min(1, (durationInFrames - i) / fps) * sampleRate
        );
        const block = mixer
          ? mixBlock(mixer, (i / fps) * sampleRate, length)
          : await mixLegacy(meta, project, i);
        await audio.add(block);
        signal.throwIfAborted();
        if (i + fps >= durationInFrames) audio.close();
      }
      await rasterizer.draw(i, signal);
      signal.throwIfAborted();
      await video.add(i / fps, 1 / fps);
      if (i + 1 < durationInFrames) onProgress?.((i + 1) / durationInFrames);
    }
    video.close();
    signal.throwIfAborted();
    await output.finalize();
    signal.throwIfAborted();
  } catch (error) {
    if (output.state !== "finalized") await output.cancel().catch(() => {});
    signal.throwIfAborted();
    throw error;
  } finally {
    mixer?.free();
    rasterizer.dispose();
  }
}
