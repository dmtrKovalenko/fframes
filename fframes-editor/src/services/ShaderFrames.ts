import type { ShaderDraw, ShaderRenderer, WasmController } from "../renderer";

const marker = "fframes:shader-";
const missingBackend =
  "This video requires Skia. Pass shaders: skiaShaders(kit) from @fframes/editor/skia.";

interface Layer {
  element: SVGImageElement;
  draw: ShaderDraw;
}

/** Resolve the Rust markers before DOM playback, thumbnail drawing or encoding. */
export class ShaderFrames {
  constructor(private readonly imageUrl: (href: string) => string) {}

  create?: () => ShaderRenderer;
  private backend?: ShaderRenderer;
  private layers = new WeakMap<SVGSVGElement, Layer[]>();
  private images = new Map<string, HTMLImageElement>();
  // The last picture of each preview layer, shown while its next image loads.
  private held: { shader: string; url: string }[] = [];

  capture(root: SVGSVGElement, bridge: WasmController) {
    const draws = bridge.take_shader_draws?.();
    const layers: Layer[] = [];
    for (const element of Array.from(root.querySelectorAll("image"))) {
      const href = element.href.baseVal;
      if (!href.startsWith(marker)) continue;
      const draw = draws?.[Number(href.slice(marker.length))];
      if (!draw)
        throw new Error("Missing shader draw. Rebuild the WASM bridge.");
      layers.push({ element, draw });
    }
    if (layers.length && !this.create) throw new Error(missingBackend);
    if (layers.length) this.layers.set(root, layers);
  }

  private image(url: string, refresh?: () => void) {
    const cached = this.images.get(url);
    if (cached) return cached;
    const image = new Image();
    image.crossOrigin = "anonymous";
    if (refresh) image.onload = image.onerror = refresh;
    image.src = this.imageUrl(url);
    this.images.set(url, image);
    // Playback video URLs change every frame.
    if (this.images.size > 32) {
      const oldest = this.images.keys().next().value;
      const stale = this.images.get(oldest);
      if (stale) stale.onload = stale.onerror = null;
      this.images.delete(oldest);
    }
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

  preview(root: SVGSVGElement, refresh: () => void) {
    const layers = this.layers.get(root);
    if (!layers) return;
    const images = new Map<string, HTMLImageElement>();
    this.held.length = Math.min(this.held.length, layers.length);
    for (const [index, layer] of layers.entries()) {
      let ready = true;
      for (const [, value] of layer.draw.uniforms) {
        if (typeof value !== "string") continue;
        const image = this.image(value, refresh);
        if (image.complete && !image.naturalWidth)
          throw new Error("Cannot decode shader image");
        if (!image.complete) ready = false;
        images.set(value, image);
      }
      if (!ready) {
        // Video frames have a new URL each time. Removing the layer would flash.
        const held = this.held[index];
        if (held?.shader === layer.draw.shader)
          layer.element.href.baseVal = held.url;
        else layer.element.remove();
        continue;
      }
      try {
        layer.element.href.baseVal = this.paint(layer, 0.5, images).toDataURL();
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
        layer.element.href.baseVal = this.paint(layer, 0.5, images).toDataURL();
      }
      this.held[index] = {
        shader: layer.draw.shader,
        url: layer.element.href.baseVal,
      };
    }
  }

  async rasterize(
    root: SVGSVGElement,
    frames: Map<string, HTMLCanvasElement>,
    scale: number,
    signal?: AbortSignal
  ) {
    const layers = this.layers.get(root);
    if (!layers) return;
    const sources = new Map<string, CanvasImageSource>(frames);
    for (const layer of layers) {
      for (const [, value] of layer.draw.uniforms) {
        if (typeof value !== "string" || sources.has(value)) continue;
        const image = this.image(value);
        await image.decode();
        signal?.throwIfAborted();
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
      frames.set(layer.element.href.baseVal, canvas);
    }
  }

  dispose() {
    for (const image of this.images.values())
      image.onload = image.onerror = null;
    this.images.clear();
    this.held.length = 0;
    this.backend?.dispose();
  }
}
