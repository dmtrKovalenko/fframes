import type { FontInfo, VideoMeta, WasmController } from "../renderer";
import type { processedMedia } from "./mediaLoader.gen";
import { clearFrame, paintCanvasFrame } from "./CanvasFrame";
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

// Keep the decoded video on Canvas when only the overlay needs SVG. An ID,
// stylesheet or filter can tie the image to the rest of the document.
function paintVideoBackground(
  ctx: CanvasRenderingContext2D,
  root: SVGSVGElement,
  frames: Map<string, HTMLCanvasElement>,
  backgroundColor?: string
) {
  const first = root.firstElementChild;
  if (
    !frames.size ||
    !(first instanceof SVGImageElement) ||
    first.id ||
    root.querySelector(
      "style, [style], filter, animate, animateMotion, animateTransform, set"
    )
  )
    return false;
  const background = root.cloneNode(false) as SVGSVGElement;
  background.appendChild(first.cloneNode(true));
  if (!paintCanvasFrame(ctx, background, frames, backgroundColor)) return false;
  first.remove();
  return true;
}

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
    if (
      mode === "auto" &&
      paintCanvasFrame(ctx, root, frames, video.backgroundColor, project.fonts)
    )
      return;
    const hasBackground =
      mode === "auto" &&
      paintVideoBackground(ctx, root, frames, video.backgroundColor);
    for (const image of Array.from(root.querySelectorAll("image"))) {
      const attr =
        image.getAttributeNode("href") ?? image.getAttributeNode("xlink:href");
      if (!attr || /^(data:|#)/.test(attr.value)) continue;
      const url = attr.value;
      let data = frames.get(url)?.toDataURL() ?? images.get(url);
      if (!data) {
        const response = await fetch(url, { signal });
        if (!response.ok) throw new Error("Cannot load image: " + url);
        data = await dataUrl(await response.blob());
        images.set(url, data);
      }
      attr.value = data;
    }
    const serialized = new XMLSerializer().serializeToString(root);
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
      signal.throwIfAborted();
      if (!hasBackground) clearFrame(ctx, video.backgroundColor);
      ctx.drawImage(image, 0, 0, width, height);
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  function dispose() {
    for (const decoder of decoders.values()) decoder.dispose();
    decoders.clear();
    frames.clear();
  }
  return { draw, dispose };
}
