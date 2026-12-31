import type { ShaderDraw, ShaderRenderer, VideoController } from "../renderer";
import { abortable } from "./abortable";

const marker = "fframes:shader-";
const imageCacheSize = 32;
const missingBackend =
  "This video requires Skia. Pass shaders: skiaShaders(kit) from @fframes/editor/skia.";

interface Layer {
  element: SVGImageElement;
  draw: ShaderDraw;
}

interface PreviewDraw {
  draw: ShaderDraw;
  images: Map<string, HTMLImageElement>;
  order: number;
  missing: HTMLImageElement[];
}

interface PlaybackLayer {
  shader: string;
  url?: string;
  pending?: PendingDraws;
}

// A video can change URLs faster than images decode. Let the load event
// promote a completed draw even after its inputs leave the shared cache.
// Only draws waiting for the same inputs can supersede one another.
class PendingDraws {
  private waiting = new WeakMap<HTMLImageElement, Set<PreviewDraw>>();
  private order = 0;
  private newest = 0;
  private ready?: PreviewDraw;

  next(draw: ShaderDraw, images: Map<string, HTMLImageElement>) {
    this.track({ draw, images, order: ++this.order, missing: [] });
    const ready = this.ready;
    this.ready = undefined;
    return ready;
  }

  settled(image: HTMLImageElement) {
    const frames = this.waiting.get(image);
    if (!frames) return;
    this.waiting.delete(image);
    for (const frame of frames) {
      this.forget(frame);
      this.track(frame);
    }
  }

  private forget(frame: PreviewDraw) {
    for (const image of frame.missing) this.waiting.get(image)?.delete(frame);
    frame.missing.length = 0;
  }

  private track(frame: PreviewDraw) {
    if (frame.order <= this.newest) return;
    const { missing } = frame;
    for (const image of frame.images.values()) {
      if (!image.complete) missing.push(image);
      else if (!image.naturalWidth) return;
    }
    if (!missing.length) {
      this.ready = frame;
      this.newest = frame.order;
      return;
    }
    const candidates = this.waiting.get(missing[0]);
    if (candidates) {
      for (const other of candidates) {
        if (
          other.missing.length !== missing.length ||
          !other.missing.every(image => missing.includes(image))
        )
          continue;
        if (other.order > frame.order) return;
        this.forget(other);
        break;
      }
    }
    for (const image of missing) {
      let frames = this.waiting.get(image);
      if (!frames) this.waiting.set(image, (frames = new Set()));
      frames.add(frame);
    }
  }
}

function watchInput(image: HTMLImageElement, layers: PlaybackLayer[]) {
  function settled() {
    image.removeEventListener("load", settled);
    image.removeEventListener("error", settled);
    for (const layer of layers) layer.pending?.settled(image);
  }
  image.addEventListener("load", settled);
  image.addEventListener("error", settled);
}

/** Resolve the Rust markers before DOM playback, thumbnail drawing or encoding. */
export class ShaderFrames {
  constructor(private readonly imageUrl: (href: string) => string) {}

  create?: () => ShaderRenderer;
  private backend?: ShaderRenderer;
  private layers = new WeakMap<SVGSVGElement, Layer[]>();
  private images = new Map<string, HTMLImageElement>();
  // Keep the visible frame alive even if a concurrent render fills the cache.
  private visible = new Map<string, HTMLImageElement>();
  private held: PlaybackLayer[] = [];

  capture(root: SVGSVGElement, bridge: VideoController) {
    const draws = bridge.take_shader_draws?.();
    const layers: Layer[] = [];
    for (const element of Array.from(root.querySelectorAll("image"))) {
      const href = element.href.baseVal;
      if (!href.startsWith(marker)) continue;
      const draw = draws?.[Number(href.slice(marker.length))];
      if (!draw)
        throw new Error("Missing shader draw. Rebuild the WASM bridge.");
      // Rounded raster dimensions must still fill the original layer bounds.
      if (!element.hasAttribute("preserveAspectRatio"))
        element.setAttribute("preserveAspectRatio", "none");
      layers.push({ element, draw });
    }
    if (layers.length && !this.create) throw new Error(missingBackend);
    if (layers.length) this.layers.set(root, layers);
  }

  private image(url: string) {
    const cached = this.visible.get(url) ?? this.images.get(url);
    if (cached) return cached;
    const image = new Image();
    image.crossOrigin = "anonymous";
    watchInput(image, this.held);
    image.src = this.imageUrl(url);
    this.images.set(url, image);
    // Playback video URLs change every frame.
    if (this.images.size > imageCacheSize)
      this.images.delete(this.images.keys().next().value);
    return image;
  }

  private paint(
    { element, draw }: Layer,
    scale: number,
    images: ReadonlyMap<string, CanvasImageSource>
  ) {
    this.backend ??= this.create?.();
    if (!this.backend) throw new Error(missingBackend);
    const width = element.width.baseVal.value;
    const height = element.height.baseVal.value;
    if (!(width > 0 && height > 0))
      throw new Error("Shader images need a positive width and height");
    return this.backend.draw(draw, width, height, scale, images);
  }

  clearPreview() {
    for (const image of this.visible.values())
      image.onload = image.onerror = null;
    this.visible.clear();
    this.held.length = 0;
  }

  // A loop is a seek too. Keep the displayed picture until a new one is
  // ready, but never promote a late input from the previous position.
  seek() {
    for (const layer of this.held) layer.pending = undefined;
  }

  preview(root: SVGSVGElement, playing: boolean, refresh: () => void) {
    const layers = this.layers.get(root);
    if (!layers) {
      this.clearPreview();
      return false;
    }
    let pending = false;
    const previous = this.visible;
    for (const image of previous.values()) image.onload = image.onerror = null;
    this.visible = new Map();
    this.held.length = Math.min(this.held.length, layers.length);
    for (const [index, { element, draw: current }] of layers.entries()) {
      let held = this.held[index];
      if (held?.shader !== current.shader) {
        held = { shader: current.shader };
        this.held[index] = held;
      }
      const images = new Map<string, HTMLImageElement>();
      let ready = true;
      for (const [, value] of current.uniforms) {
        if (typeof value !== "string") continue;
        const image = previous.get(value) ?? this.image(value);
        if (image.complete && !image.naturalWidth)
          throw new Error("Cannot decode shader image");
        if (!image.complete) {
          // A render or thumbnail may have started loading this image first.
          image.onload = image.onerror = refresh;
          ready = false;
        }
        images.set(value, image);
        this.visible.set(value, image);
      }
      let frame = { draw: current, images };
      if (ready || !playing) held.pending = undefined;
      if (!ready) {
        pending = true;
        // The current frame keeps its refresh callbacks even while a slower
        // playback frame is on screen. Pauses and stills use the exact frame.
        const fallback =
          playing &&
          (held.pending ??= new PendingDraws()).next(current, images);
        if (!fallback) {
          if (held.url) element.href.baseVal = held.url;
          else element.remove();
          continue;
        }
        frame = fallback;
      }
      const layer = { element, draw: frame.draw };
      try {
        held.url = this.paint(layer, 0.5, frame.images).toDataURL();
      } catch (error) {
        // The preview can redraw on a fresh surface. Never retry or deliver
        // a partially drawn frame from an encode job.
        if (
          !(
            error instanceof DOMException &&
            error.name === "WebGLContextLostError"
          )
        )
          throw error;
        held.url = this.paint(layer, 0.5, frame.images).toDataURL();
      }
      element.href.baseVal = held.url;
    }
    return pending;
  }

  async rasterize(
    root: SVGSVGElement,
    frames: Map<string, HTMLCanvasElement>,
    scale: number,
    signal: AbortSignal
  ) {
    const layers = this.layers.get(root);
    if (!layers) return;
    const sources = new Map<string, CanvasImageSource>(frames);
    for (const layer of layers) {
      for (const [, value] of layer.draw.uniforms) {
        if (typeof value !== "string" || sources.has(value)) continue;
        const image = this.image(value);
        await abortable(image.decode(), signal);
        signal.throwIfAborted();
        sources.set(value, image);
      }
      const result = this.paint(layer, scale, sources);
      // The backend reuses its drawing surface. Keep the layers independent.
      const canvas = document.createElement("canvas");
      canvas.width = result.width;
      canvas.height = result.height;
      const ctx = canvas.getContext("2d");
      if (!ctx) throw new Error("Canvas unavailable");
      ctx.drawImage(result, 0, 0);
      // One shader draw can appear at several resolutions in the same SVG.
      const href = "fframes:layer-" + frames.size;
      layer.element.href.baseVal = href;
      frames.set(href, canvas);
    }
  }

  dispose() {
    this.clearPreview();
    this.images.clear();
    this.backend?.dispose();
  }
}
