import type { FontInfo, VideoMeta, WasmController } from "../renderer";
import type { processedMedia } from "./mediaLoader.gen";
import {
  applyViewBox,
  CanvasPainter,
  clearFrame,
  definitions,
} from "./CanvasFrame";
import { VideoFrameDecoder } from "./VideoFrameDecoder";
import { type VideoSource, withVideoResolver } from "./VideoFrameBufferManager";
import { ShaderFrames } from "./ShaderFrames";

export type FrameSource = (index: number) => string | SVGSVGElement;

/** Stop waiting even if a media source ignores cancellation. */
export function abortable<T>(
  task: Promise<T>,
  signal: AbortSignal,
  dispose?: () => void
) {
  return new Promise<T>((resolve, reject) => {
    const cancel = () => {
      reject(signal.reason);
      dispose?.();
    };
    if (signal.aborted) cancel();
    else signal.addEventListener("abort", cancel, { once: true });
    task
      .then(resolve, reject)
      .finally(() => signal.removeEventListener("abort", cancel));
  });
}

const projects = new WeakMap<WasmController, Assets>();
export class Assets {
  constructor(private readonly controller: WasmController) {}

  images = new Map<string, string>();
  shaders = new ShaderFrames(url => this.imageUrl(url));
  lifetime = new AbortController();
  media = new Map<string, processedMedia>();
  faces = new Set<FontFace>();
  fonts = new Map<string, { info: FontInfo; data: ArrayBuffer }>();
  audio = new Map<string, AudioBuffer>();
  videos = new Map<string, VideoSource>();

  // A scene may create its own media after prepare(). Transfer each embedded
  // image when first referenced, including in shaders and render snapshots.
  imageUrl(href: string) {
    if (!href.startsWith("fframes:asset-")) return href;
    const cached = this.images.get(href);
    if (cached) return cached;
    const bytes = this.controller.get_static_image?.(href);
    if (!bytes) throw new Error("Missing embedded image " + href);
    const url = URL.createObjectURL(new Blob([bytes]));
    this.images.set(href, url);
    return url;
  }
}

export function assets(controller: WasmController) {
  let project = projects.get(controller);
  if (!project) {
    project = new Assets(controller);
    projects.set(controller, project);
  }
  return project;
}

export function disposeAssets(controller: WasmController) {
  const project = projects.get(controller);
  if (!project) return;
  project.lifetime.abort();
  project.shaders.dispose();
  for (const url of project.images.values()) URL.revokeObjectURL(url);
  project.images.clear();
  for (const face of project.faces) document.fonts.delete(face);
  projects.delete(controller);
}

function dataUrl(blob: Blob) {
  return new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result));
    reader.onerror = () => reject(reader.error);
    reader.readAsDataURL(blob);
  });
}

// SVG images decoded outside the document cannot see its fonts or load subresources.
async function fontCss(project: Assets) {
  // Like the native renderer, select the closest available face without
  // synthesizing bold or italic glyphs. Match the player at fractional sizes.
  const rules = [
    ":where(:root){font-synthesis:none;text-rendering:geometricPrecision}",
  ];
  for (const { info, data } of project.fonts.values()) {
    const url = await dataUrl(new Blob([data], { type: "font/ttf" }));
    rules.push(
      `@font-face{font-family:${JSON.stringify(info.name)};font-weight:${info.weight};font-style:${info.style.toLowerCase()};src:url(${url})}`
    );
  }
  const style = document.createElementNS("http://www.w3.org/2000/svg", "style");
  style.textContent = rules.join("\n");
  return new Blob([new XMLSerializer().serializeToString(style)]);
}

export function parseSvg(svg: string) {
  const doc = new DOMParser().parseFromString(svg, "image/svg+xml");
  const root = doc.documentElement;
  if (!(root instanceof SVGSVGElement)) throw new Error("Invalid SVG frame");
  return root;
}

// These tie elements to each other or to the picture behind them, so the frame
// cannot be split into layers.
const inseparable =
  "style, use, feImage, animate, animateMotion, animateTransform, set, [mix-blend-mode], [style*=blend]";

export function createRasterizer(
  controller: WasmController,
  video: VideoMeta,
  ctx: CanvasRenderingContext2D,
  render: FrameSource,
  mode: "auto" | "svg" = "auto"
) {
  const project = assets(controller);
  const images = new Map<string, string>();
  let fonts: Promise<Blob> | undefined;
  const decoders = new Map<string, VideoFrameDecoder>();
  const requests = new Map<
    string,
    { name: string; pts: number; slot: number }
  >();
  const frames = new Map<string, HTMLCanvasElement>();
  const painter = new CanvasPainter(frames, project.fonts);
  /** Decoded SVG layers of the previous frame. */
  const layers = new Map<string, HTMLImageElement>();
  const used = new Set<string>();
  let reason = "";
  let warned = false;
  async function draw(index: number, signal: AbortSignal) {
    signal.throwIfAborted();
    // Collect exact source timestamps synchronously. Playback can keep using its
    // own buffer while these independent decoders await the requested frames.
    requests.clear();
    const svg = withVideoResolver(
      (name, pts, slot) => {
        const source = project.videos.get(name);
        if (!source) return null;
        const url = "fframes:frame-" + requests.size;
        requests.set(url, { name, pts, slot });
        return { ...source, url };
      },
      () => render(index)
    );
    signal.throwIfAborted();
    frames.clear();
    for (const [key, { name, pts, slot }] of requests) {
      let decoder = decoders.get(name);
      if (!decoder) {
        decoder = new VideoFrameDecoder();
        decoders.set(name, decoder);
        const url = project.videos.get(name)!.url;
        await abortable(decoder.initialize(url, signal), signal, dispose);
      }
      signal.throwIfAborted();
      const frame = await abortable(
        decoder.decodeToCanvas(pts, video.fps, slot),
        signal,
        dispose
      );
      signal.throwIfAborted();
      if (!frame) throw new Error(`Cannot decode ${name} at frame ${pts}`);
      frames.set(key, frame);
    }
    const root = typeof svg === "string" ? parseSvg(svg) : svg;
    const { width, height } = ctx.canvas;
    root.setAttribute("width", String(width));
    root.setAttribute("height", String(height));
    if (!root.hasAttribute("viewBox"))
      root.setAttribute("viewBox", "0 0 " + video.width + " " + video.height);
    await project.shaders.rasterize(root, frames, width / video.width, signal);
    clearFrame(ctx, video.backgroundColor);
    const { width: boxWidth, height: boxHeight } = root.viewBox.baseVal;
    if (mode === "svg" || !(boxWidth > 0 && boxHeight > 0))
      await drawSvg(root, signal);
    else if (root.querySelector(inseparable)) {
      reason = `<${root.querySelector(inseparable)!.localName}>`;
      await drawSvg(root, signal);
    } else {
      ctx.save();
      try {
        applyViewBox(ctx, root.viewBox.baseVal);
        await compose(root, [], root, signal);
      } finally {
        ctx.restore();
      }
    }
    for (const key of layers.keys()) if (!used.has(key)) layers.delete(key);
    used.clear();
  }

  // Draw the children in order. What the canvas cannot draw becomes an SVG
  // layer of its own, so it does not force the video through an SVG image.
  async function compose(
    parent: Element,
    ancestors: Element[],
    root: SVGSVGElement,
    signal: AbortSignal
  ) {
    let run: Element[] = [];
    const flush = async () => {
      const nodes = run;
      run = [];
      if (nodes.every(node => painter.check(ctx, node)))
        for (const node of nodes) painter.paint(ctx, node);
      else await drawSvg(isolate(root, ancestors, nodes), signal);
    };
    const isFrame = (node: Element) =>
      node.localName === "image" &&
      frames.has(
        node.getAttribute("href") ?? node.getAttribute("xlink:href") ?? ""
      );
    for (const node of Array.from(parent.children)) {
      const video =
        !node.matches(definitions) &&
        (isFrame(node) ||
          Array.from(node.querySelectorAll("image")).some(isFrame));
      if (!video) {
        run.push(node);
        continue;
      }
      await flush();
      if (painter.check(ctx, node)) painter.paint(ctx, node);
      else if (painter.isPlainGroup(node)) {
        ctx.save();
        try {
          painter.transform(ctx, node);
          await compose(node, [...ancestors, node], root, signal);
        } finally {
          ctx.restore();
        }
      } else {
        reason = painter.reason;
        await drawSvg(isolate(root, ancestors, [node]), signal);
      }
    }
    await flush();
  }

  /** The SVG of some elements alone, with everything they can refer to. */
  function isolate(
    root: SVGSVGElement,
    ancestors: Element[],
    nodes: Element[]
  ) {
    const svg = root.cloneNode(false) as SVGSVGElement;
    for (const definition of Array.from(root.querySelectorAll(definitions)))
      if (
        !definition.parentElement?.closest(definitions) &&
        !nodes.some(node => node.contains(definition))
      )
        svg.appendChild(definition.cloneNode(true));
    const parent = ancestors.reduce<Element>(
      (parent, group) => parent.appendChild(group.cloneNode(false) as Element),
      svg
    );
    for (const node of nodes) parent.appendChild(node.cloneNode(true));
    return svg;
  }

  async function drawSvg(root: SVGSVGElement, signal: AbortSignal) {
    let moving = false;
    for (const image of Array.from(root.querySelectorAll("image"))) {
      const attr =
        image.getAttributeNode("href") ?? image.getAttributeNode("xlink:href");
      if (!attr || /^(data:|#)/.test(attr.value)) continue;
      const url = attr.value;
      const frame = frames.get(url);
      let data = frame ? frame.toDataURL() : images.get(url);
      if (frame) {
        moving = true;
        if (!warned && mode === "auto") {
          warned = true;
          console.warn(
            `[fframes] Slow render: ${reason || "this SVG"} cannot be drawn on a canvas together with a video or shader, so each of its frames is encoded as PNG. Move it to an element that does not contain the video.`
          );
        }
      }
      if (!data) {
        const response = await fetch(url, { signal });
        if (!response.ok) throw new Error("Cannot load image: " + url);
        data = await dataUrl(await response.blob());
        images.set(url, data);
      }
      attr.value = data;
    }
    const serialized = new XMLSerializer().serializeToString(root);
    let image = layers.get(serialized);
    if (!image) {
      image = await decodeSvg(root, serialized);
      signal.throwIfAborted();
    }
    // A layer that does not change in the next frame is decoded once.
    if (!moving) {
      layers.set(serialized, image);
      used.add(serialized);
    }
    ctx.save();
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.drawImage(image, 0, 0, ctx.canvas.width, ctx.canvas.height);
    ctx.restore();
  }

  async function decodeSvg(root: SVGSVGElement, serialized: string) {
    const parts: BlobPart[] = [];
    if (project.fonts.size && root.querySelector("text")) {
      // Reuse one immutable font blob across frames instead of serializing
      // hundreds of kilobytes of base64 into the DOM on every render.
      fonts ??= fontCss(project);
      const end = serialized.indexOf(">") + 1;
      parts.push(serialized.slice(0, end), await fonts, serialized.slice(end));
    } else parts.push(serialized);
    const url = URL.createObjectURL(new Blob(parts, { type: "image/svg+xml" }));
    try {
      const image = new Image();
      image.src = url;
      await image.decode();
      return image;
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  function dispose() {
    for (const decoder of decoders.values()) decoder.dispose();
    decoders.clear();
    frames.clear();
    layers.clear();
  }
  return { draw, dispose };
}
