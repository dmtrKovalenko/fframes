import type { CanvasKit, RuntimeEffect, Shader, Surface } from "canvaskit-wasm";
import type { ShaderDraw, ShaderRenderer } from "./renderer.js";

// CanvasKit exposes uniform offsets but does not list the child shaders.
// SkSL binds these in declaration order.
function children(source: string) {
  const code = source.replace(/\/\*[\s\S]*?\*\/|\/\/[^\r\n]*/g, " ");
  const names: string[] = [];
  for (const match of code.matchAll(/\buniform\s+shader\s+([^;]+);/g))
    for (const name of match[1].split(",")) names.push(name.trim());
  return names;
}

function packFloatArray(
  slots: Float32Array,
  name: string,
  entries: ShaderDraw["uniforms"]
) {
  // Traverse in draw order so the bare name and [0] can override each other.
  for (const [key, value] of entries) {
    if (key === name) {
      if (typeof value === "number") slots[0] = value;
      else if (Array.isArray(value) && value.length === slots.length)
        slots.set(value);
    } else if (typeof value === "number" && key.startsWith(name)) {
      const index = Number(/^\[(\d+)\]$/.exec(key.slice(name.length))?.[1]);
      if (index < slots.length) slots[index] = value;
    }
  }
}

function uniforms(
  effect: RuntimeEffect,
  draw: ShaderDraw,
  width: number,
  height: number
) {
  const values = new Map(draw.uniforms);
  values.set("iTime", draw.time);
  values.set("iTimeDelta", draw.time_delta);
  values.set("iFrame", draw.frame);
  values.set("iResolution", [width, height, 1]);
  const packed = new Float32Array(effect.getUniformFloatCount());
  for (let i = 0; i < effect.getUniformCount(); i++) {
    const name = effect.getUniformName(i);
    const { slot, columns, rows, isInteger } = effect.getUniform(i);
    // CanvasKit reports a scalar array as one column with one row per element.
    if (!isInteger && columns === 1 && rows > 1) {
      packFloatArray(packed.subarray(slot, slot + rows), name, draw.uniforms);
      continue;
    }
    const value = values.get(name);
    if (value === undefined || typeof value === "string") continue;
    const parts = typeof value === "number" ? [value] : value;
    if (parts.length === columns * rows) packed.set(parts, slot);
  }
  return packed;
}

/**
 * Run Rust SkSL and Shadertoy layers on a CanvasKit WebGL surface.
 * Initialize CanvasKit once and share the factory across projects.
 * No CanvasKit code is loaded by the player or the headless renderer.
 *
 * @example
 * const kit = await CanvasKitInit({ locateFile: () => wasmUrl });
 * const renderer = await loadRenderer(import("./video.js"), { shaders: skiaShaders(kit) });
 */
export function skiaShaders(kit: CanvasKit): () => ShaderRenderer {
  let shared: ReturnType<typeof openSurface> | undefined;
  let users = 0;
  return () => {
    users++;
    let disposed = false;
    return {
      draw(...args) {
        if (disposed) throw new Error("Shader renderer has been disposed");
        const surface = (shared ??= openSurface(kit));
        try {
          if (!surface.lost()) {
            const canvas = surface.draw(...args);
            if (!surface.lost()) return canvas;
          }
        } finally {
          if (surface.lost()) {
            shared = undefined;
            surface.dispose();
          }
        }
        throw new DOMException(
          "WebGL context lost while drawing a shader",
          "WebGLContextLostError"
        );
      },
      dispose() {
        if (disposed) return;
        disposed = true;
        if (--users === 0) {
          shared?.dispose();
          shared = undefined;
        }
      },
    };
  };
}

const channelNames = ["iChannel0", "iChannel1", "iChannel2", "iChannel3"];

// The part of `packed` to fill with the input sizes, unless the video sets them itself.
function channelResolutions(
  effect: RuntimeEffect,
  packed: Float32Array,
  override?: number | number[] | string
) {
  for (let i = 0; i < effect.getUniformCount(); i++) {
    if (effect.getUniformName(i) !== "iChannelResolution") continue;
    const { slot, columns, rows, isInteger } = effect.getUniform(i);
    if (columns !== 3 || rows !== 4 || isInteger) return;
    if (override === undefined) return packed.subarray(slot, slot + 12);
    // Rust float3 sets just the first element. uniforms() handles all 12 values.
    if (Array.isArray(override) && override.length === 3)
      packed.set(override, slot);
    return;
  }
}

function openSurface(kit: CanvasKit): ShaderRenderer & { lost(): boolean } {
  const canvas = document.createElement("canvas");
  const handle = kit.GetWebGLContext(canvas, {
    majorVersion: 2,
    antialias: 0,
  });
  const context = handle > 0 ? kit.MakeWebGLContext(handle) : null;
  if (!context) {
    if (handle > 0) kit.deleteContext(handle);
    throw new Error("Skia shader rendering requires WebGL 2");
  }
  const gl = canvas.getContext("webgl2");
  let surface: Surface | null = null;
  const effects = new Map<string, RuntimeEffect>();
  function compile(source: string) {
    const cached = effects.get(source);
    if (cached) return cached;
    let message = "";
    const effect = kit.RuntimeEffect.Make(source, error => {
      message = error;
    });
    if (!effect) throw new Error("Cannot compile shader: " + message);
    effects.set(source, effect);
    return effect;
  }

  return {
    lost: () => !gl || gl.isContextLost(),
    draw(layer, width, height, scale, images) {
      const w = Math.max(1, Math.round(width * scale));
      const h = Math.max(1, Math.round(height * scale));
      if (!surface || canvas.width !== w || canvas.height !== h) {
        surface?.dispose();
        canvas.width = w;
        canvas.height = h;
        surface = kit.MakeOnScreenGLSurface(context, w, h, kit.ColorSpace.SRGB);
        if (!surface) throw new Error("Cannot create a Skia shader surface");
      }
      const effect = compile(layer.shader);
      const packed = uniforms(effect, layer, width, height);
      const inputs: Shader[] = [];
      const paint = new kit.Paint();
      let shader: Shader | undefined;
      try {
        const values = new Map(layer.uniforms);
        const samplers = new Map(layer.samplers);
        const channels = channelResolutions(
          effect,
          packed,
          values.get("iChannelResolution")
        );
        for (const name of children(layer.shader)) {
          const url = values.get(name);
          // Native Skia binds transparent black to optional image inputs.
          // Automatic backdrop sampling needs access to the native surface.
          if (url === undefined && name !== "uBackdrop") {
            inputs.push(
              kit.Shader.MakeColor(kit.TRANSPARENT, kit.ColorSpace.SRGB)
            );
            continue;
          }
          const source = typeof url === "string" && images.get(url);
          if (!source) throw new Error("Missing shader image: " + name);
          const sampler = samplers.get(name);
          const image = kit.MakeImageFromCanvasImageSource(source);
          try {
            inputs.push(
              image.makeShaderOptions(
                kit.TileMode[sampler?.tile_x ?? "Clamp"],
                kit.TileMode[sampler?.tile_y ?? "Clamp"],
                kit.FilterMode[sampler?.filter ?? "Linear"],
                kit.MipmapMode.None
              )
            );
            if (channels) {
              const index = channelNames.indexOf(name);
              if (index >= 0)
                channels.set([image.width(), image.height(), 1], index * 3);
            }
          } finally {
            image.delete();
          }
        }
        shader = inputs.length
          ? effect.makeShaderWithChildren(packed, inputs)
          : effect.makeShader(packed);
        if (!shader) throw new Error("Skia rejected the shader uniforms");
        paint.setShader(shader);
        const target = surface.getCanvas();
        target.clear(kit.TRANSPARENT);
        target.save();
        target.scale(w / width, h / height);
        target.drawRect(kit.XYWHRect(0, 0, width, height), paint);
        target.restore();
        surface.flush();
        return canvas;
      } finally {
        paint.delete();
        shader?.delete();
        for (const input of inputs) input.delete();
      }
    },
    dispose() {
      for (const effect of effects.values()) effect.delete();
      surface?.dispose();
      context.releaseResourcesAndAbandonContext();
      context.delete();
      kit.deleteContext(handle);
    },
  };
}
