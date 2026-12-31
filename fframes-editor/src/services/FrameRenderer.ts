import type { FontInfo, VideoMeta, VideoController } from "../renderer";
import type { processedMedia } from "./mediaLoader.gen";
import {
  applyViewBox,
  CanvasPainter,
  clearFrame,
  definitions,
} from "./CanvasFrame";
import { VideoFrameDecoder } from "./VideoFrameDecoder";
import { type VideoSource, withVideoResolver } from "./VideoFrameBufferManager";
import { abortable } from "./abortable";
import { ShaderFrames } from "./ShaderFrames";

export type FrameSource = (index: number) => string | SVGSVGElement;

const projects = new WeakMap<VideoController, Assets>();
export class Assets {
  constructor(private readonly controller: VideoController) {}

  images = new Map<string, string>();
  shaders = new ShaderFrames(url => this.imageUrl(url));
  lifetime = new AbortController();
  media = new Map<string, processedMedia>();
  fontFamilies = new Map<string, string>();
  fonts = new Map<
    string,
    { info: FontInfo; data: ArrayBuffer; face: FontFace }
  >();
  audio = new Map<string, AudioBuffer>();
  videos = new Map<string, VideoSource>();

  addAudio(name: string, buffer: AudioBuffer) {
    this.audio.set(name, buffer);
    this.media.set(name, { tag: "Audio", value: buffer });
  }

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

export function assets(controller: VideoController) {
  let project = projects.get(controller);
  if (!project) {
    project = new Assets(controller);
    projects.set(controller, project);
  }
  return project;
}

export function disposeAssets(controller: VideoController) {
  const project = projects.get(controller);
  if (!project) return;
  project.lifetime.abort();
  project.shaders.dispose();
  for (const url of project.images.values()) URL.revokeObjectURL(url);
  project.images.clear();
  for (const { face } of project.fonts.values()) document.fonts.delete(face);
  projects.delete(controller);
}

export function dataUrl(blob: Blob) {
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
  const parser = new DOMParser();
  let root = parser.parseFromString(svg, "image/svg+xml").documentElement;
  // Chromium can insert an error element into a partial, unqualified tree.
  if (root.querySelector("parsererror")) throw new Error("Invalid SVG frame");
  // svgr! also emits inline SVG without xmlns. Give the entire tree its SVG
  // namespace, after XML parsing has excluded comments and malformed input.
  if (
    root.tagName === "svg" &&
    !root.namespaceURI &&
    !root.hasAttribute("xmlns")
  ) {
    const xml = new XMLSerializer().serializeToString(root);
    root = parser.parseFromString(
      xml.replace(/^<svg/, '<svg xmlns="http://www.w3.org/2000/svg"'),
      "image/svg+xml"
    ).documentElement;
  }
  if (!(root instanceof SVGSVGElement)) throw new Error("Invalid SVG frame");
  return root;
}

// These tie elements to each other or to the picture behind them, so the frame
// cannot be split into layers.
const inseparable =
  "style, use, textPath, feImage, animate, animateMotion, animateTransform, set, [mix-blend-mode], [style*=blend]";

export function createRasterizer(
  controller: VideoController,
  video: VideoMeta,
  ctx: CanvasRenderingContext2D,
  render: FrameSource,
  mode: "auto" | "svg" = "auto"
) {
  const project = assets(controller);
  const images = new Map<string, string>();
  let fonts: Promise<Blob> | undefined;
  const decoders = new Map<string, VideoFrameDecoder>();
  const slots = new Map<string, number>();
  const requests = new Map<
    string,
    { name: string; pts: number; slot: number }
  >();
  const frames = new Map<string, HTMLCanvasElement>();
  const painter = new CanvasPainter(frames, project.fonts);
  /** Keep only images and decoded SVG layers used by the previous frame. */
  const layers = new Map<string, HTMLImageElement>();
  const usedLayers = new Set<string>();
  const usedImages = new Set<string>();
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
      () => render(index),
      slots
    );
    signal.throwIfAborted();
    frames.clear();
    // A montage should retain decoders only for its visible clips.
    for (const [name, decoder] of decoders) {
      const count = slots.get(name);
      if (count) decoder.trim(count);
      else {
        decoder.dispose();
        decoders.delete(name);
      }
    }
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
    // One decoded frame may occur in several isolated SVG layers. Reuse its
    // PNG only for this draw. Frame URLs and decoder canvases are reused.
    const pngs = new Map<string, string>();
    clearFrame(ctx, video.backgroundColor);
    const { width: boxWidth, height: boxHeight } = root.viewBox.baseVal;
    const connected = mode === "auto" && root.querySelector(inseparable);
    if (
      mode === "svg" ||
      !(boxWidth > 0 && boxHeight > 0) ||
      connected ||
      !painter.supported(root)
    ) {
      reason = connected ? `<${connected.localName}>` : painter.reason;
      await drawSvg(root, signal, pngs);
    } else {
      ctx.save();
      try {
        applyViewBox(ctx, root.viewBox.baseVal);
        await compose(root, root, signal, pngs);
      } finally {
        ctx.restore();
      }
    }
    for (const key of layers.keys())
      if (!usedLayers.has(key)) layers.delete(key);
    for (const url of images.keys())
      if (!usedImages.has(url)) images.delete(url);
    usedLayers.clear();
    usedImages.clear();
  }

  // Draw the children in order. What the canvas cannot draw becomes an SVG
  // layer of its own, so it does not force the video through an SVG image.
  async function compose(
    parent: Element,
    root: SVGSVGElement,
    signal: AbortSignal,
    pngs: Map<string, string>
  ) {
    const children = Array.from(parent.children);
    async function drawLayer(nodes: Element[]) {
      if (nodes.every(node => painter.check(ctx, node)))
        for (const node of nodes) painter.paint(ctx, node);
      else if (parent === root && nodes.length === children.length)
        await drawSvg(root, signal, pngs);
      else await drawSvg(isolate(root, parent, nodes), signal, pngs);
    }
    // Without video or shader layers the whole SVG can be reused directly.
    if (!frames.size) return drawLayer(children);
    let run: Element[] = [];
    const isFrame = (node: Element) =>
      node.localName === "image" &&
      frames.has(
        node.getAttribute("href") ?? node.getAttribute("xlink:href") ?? ""
      );
    for (const node of children) {
      const video =
        !node.matches(definitions) &&
        (isFrame(node) ||
          Array.from(node.querySelectorAll("image")).some(isFrame));
      if (!video) {
        run.push(node);
        continue;
      }
      await drawLayer(run);
      run = [];
      if (painter.check(ctx, node)) painter.paint(ctx, node);
      else if (painter.isPlainGroup(node)) {
        ctx.save();
        try {
          painter.transform(ctx, node);
          await compose(node, root, signal, pngs);
        } finally {
          ctx.restore();
        }
      } else {
        reason = painter.reason;
        await drawSvg(isolate(root, parent, [node]), signal, pngs);
      }
    }
    await drawLayer(run);
  }

  /** The SVG of some elements alone, with everything they can refer to. */
  function isolate(root: SVGSVGElement, parent: Element, nodes: Element[]) {
    const svg = root.cloneNode(false) as SVGSVGElement;
    // Keep the inherited presentation attributes of both the layer and
    // definitions it uses, such as a gradient using an ancestor's color.
    const groups = new Map<Element, Element>([[root, svg]]);
    function copyGroup(element: Element): Element {
      const existing = groups.get(element);
      if (existing) return existing;
      const copy = element.cloneNode(false) as Element;
      copyGroup(element.parentElement!).appendChild(copy);
      groups.set(element, copy);
      return copy;
    }
    for (const definition of Array.from(root.querySelectorAll(definitions)))
      if (
        !definition.parentElement?.closest(definitions) &&
        !nodes.some(node => node.contains(definition))
      )
        copyGroup(definition.parentElement!).appendChild(
          definition.cloneNode(true)
        );
    const layer = copyGroup(parent);
    for (const node of nodes) layer.appendChild(node.cloneNode(true));
    return svg;
  }

  async function drawSvg(
    root: SVGSVGElement,
    signal: AbortSignal,
    pngs: Map<string, string>
  ) {
    let moving = false;
    for (const image of Array.from(root.querySelectorAll("image, feImage"))) {
      const attr =
        image.getAttributeNode("href") ?? image.getAttributeNode("xlink:href");
      if (!attr || /^(data:|#)/.test(attr.value)) continue;
      const url = attr.value;
      const frame = frames.get(url);
      let data = frame ? pngs.get(url) : images.get(url);
      if (frame) {
        moving = true;
        if (!data) {
          data = frame.toDataURL();
          pngs.set(url, data);
        }
        if (!warned && mode === "auto") {
          warned = true;
          console.warn(
            `[fframes] Slow render: ${reason || "this SVG"} cannot be drawn on a canvas together with a video or shader, so each of its frames is encoded as PNG. Move it to an element that does not contain the video.`
          );
        }
      } else usedImages.add(url);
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
      usedLayers.add(serialized);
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
    images.clear();
  }
  return { draw, dispose };
}
