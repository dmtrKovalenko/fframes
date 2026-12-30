import type {
  RendererOptions,
  ParameterizedController,
  VideoParameter,
  VideoRenderer,
  VideoMeta,
  WasmController,
  RenderOptions,
  VideoWrite,
} from "../renderer";
import { encode, encodeToStream, type JobOptions } from "./Encoder";
import { abortable, assets, disposeAssets, parseSvg } from "./FrameRenderer";
import { loadProjectMedia, prepareProject } from "./MediaResolvers";
import { registerMixer } from "./AudioMixer";

const inUse = new WeakSet<WasmController>();

// A WASM trap does not unwind wasm-bindgen's borrow guard. A second error
// during cleanup must not replace the frame error or break player disposal.
export function releaseBridge(free?: () => void) {
  try {
    free?.();
  } catch (error) {
    if (
      !(
        error instanceof Error &&
        error.message.includes("while it was borrowed")
      )
    )
      throw error;
  }
}

// The trap itself only says "unreachable". The panic hook logs the real message.
function panicError(error: unknown) {
  return error instanceof WebAssembly.RuntimeError
    ? new Error("The video panicked. See the browser console for details.", {
        cause: error,
      })
    : error;
}

function hasParameters(
  bridge: WasmController
): bridge is ParameterizedController {
  return (
    "parameter_schema" in bridge &&
    typeof bridge.parameter_schema === "function" &&
    "update_params" in bridge &&
    typeof bridge.update_params === "function" &&
    "snapshot_params" in bridge &&
    typeof bridge.snapshot_params === "function"
  );
}

function readParameters(
  bridge: ParameterizedController
): readonly VideoParameter[] {
  const { params }: { params: VideoParameter[] } = JSON.parse(
    bridge.parameter_schema()
  );
  for (const parameter of params) {
    if (parameter.range) Object.freeze(parameter.range);
    Object.freeze(parameter.choices);
    Object.freeze(parameter);
  }
  return Object.freeze(params);
}

export class BrowserRenderer<T extends object> implements VideoRenderer<T> {
  readonly ready: Promise<VideoMeta>;
  readonly signal: AbortSignal;
  readonly parameters: readonly VideoParameter[];
  readonly defaults?: Readonly<T>;
  private readonly parameterBridge?: ParameterizedController;

  constructor(
    readonly bridge: WasmController,
    private readonly options: RendererOptions<T>,
    private readonly releaseBridge?: () => void
  ) {
    if (inUse.has(bridge)) {
      throw new Error(
        "This bridge already has a renderer. Reuse that renderer or dispose it first."
      );
    }
    if (hasParameters(bridge)) {
      this.parameterBridge = bridge;
      this.parameters = readParameters(bridge);
      this.defaults = Object.freeze(
        Object.fromEntries(
          this.parameters
            .filter(p => p.value !== null)
            .map(p => [p.name, p.value])
        )
      ) as Readonly<T>;
    } else if ("parameter_schema" in bridge) {
      throw new Error(
        "This parameterized bridge lacks render snapshots. Rebuild it with the current fframes-editor-controller."
      );
    } else {
      this.parameters = [];
    }
    inUse.add(bridge);
    assets(bridge).shaders.create = options.shaders;
    this.signal = assets(bridge).lifetime.signal;
    this.ready = this.prepare();
    // A caller may dispose a renderer without ever awaiting ready or starting a render.
    this.ready.catch(() => {});
  }

  private async prepare(): Promise<VideoMeta> {
    const { bridge, options, signal } = this;
    if (
      options.lockFps !== undefined &&
      !(Number.isSafeInteger(options.lockFps) && options.lockFps > 0)
    ) {
      throw new RangeError("lockFps must be a positive integer");
    }
    await loadProjectMedia(bridge, options);
    signal.throwIfAborted();
    return this.readMeta(await prepareProject(bridge, options.lockFps));
  }

  /** Resolve only parameterized projects against Rust defaults. */
  snapshot(data: Partial<T>): T {
    if (!this.defaults) return structuredClone(data) as T;
    if (Object.prototype.toString.call(data) !== "[object Object]")
      throw new TypeError("Pass parameter overrides as a JavaScript object");
    const overrides = Object.entries(data).filter(
      ([, value]) => value !== undefined
    );
    return { ...this.defaults, ...Object.fromEntries(overrides) } as T;
  }

  private parametersJson(data: T) {
    const overrides: Record<string, unknown> = Object.create(null);
    for (const [name, value] of Object.entries(data)) {
      // Leave defaults implicit so clap can distinguish them from an explicit
      // argument when checking conflicts. Reject non-finite numbers before
      // JSON.stringify can silently turn them into null.
      if (value === this.defaults?.[name as keyof T]) continue;
      if (
        typeof value !== "string" &&
        typeof value !== "boolean" &&
        !Number.isFinite(value)
      )
        throw new TypeError(`Invalid value for parameter "${name}"`);
      overrides[name] = value;
    }
    return JSON.stringify(overrides);
  }

  async updatePreview(data: T) {
    this.signal.throwIfAborted();
    if (!this.parameterBridge) return this.ready;
    const json = this.parametersJson(data);
    try {
      return this.readMeta(await this.parameterBridge.update_params(json));
    } catch (error) {
      throw panicError(error);
    }
  }

  private readMeta(meta: VideoMeta, bridge = this.bridge): VideoMeta {
    // Each WASM getter deserializes the entire timeline. Read it once and
    // release the WASM wrapper promptly, including during rapid edits.
    try {
      this.signal.throwIfAborted();
      const {
        name,
        width,
        height,
        backgroundColor,
        fps,
        durationInFrames,
        originalFps,
        audioMap,
        audioKey,
        scenesTimeline,
      } = meta;
      if (
        ![width, height, fps, durationInFrames].every(
          n => Number.isSafeInteger(n) && n > 0
        )
      ) {
        throw new Error(
          "Video dimensions, frame count and fps must be positive integers"
        );
      }
      return registerMixer(
        {
          name,
          width,
          height,
          backgroundColor,
          fps,
          durationInFrames,
          originalFps,
          audioMap,
          audioKey,
          scenesTimeline,
          hasAudio: !!audioMap?.length,
        },
        bridge
      );
    } finally {
      if ("free" in meta && typeof meta.free === "function") meta.free();
    }
  }

  frame(
    index: number,
    data: Readonly<T>,
    mode: "still" | "playback" | "thumbnail" | "render" = "still",
    bridge = this.bridge
  ) {
    this.signal.throwIfAborted();
    let source: string;
    try {
      source =
        mode === "thumbnail"
          ? bridge.render_preview_frame(BigInt(index))
          : mode !== "render" && bridge.render_player_frame
            ? bridge.render_player_frame(BigInt(index), mode === "playback")
            : bridge.render_frame(BigInt(index));
    } catch (error) {
      throw panicError(error);
    }
    // SVG attributes follow CSS, where a word of an unquoted name cannot start
    // with a digit, as in "Inter 18pt".
    source = source.replace(
      /(font-family=")((?:[a-z_][\w-]*\s+)*\d[\w -]*)(?=")/gi,
      "$1'$2'"
    );
    if (source.includes("fframes:asset-")) {
      const project = assets(this.bridge);
      source = source.replace(
        /(href=["'])(fframes:asset-[\w-]+)(?=["'])/g,
        (_, prefix, id) => prefix + project.imageUrl(id)
      );
    }
    const { transformFrame, editFrame } = this.options;
    const svg = transformFrame ? transformFrame(source, data, index) : source;
    // Older controllers replaced the entire draw with a baked-in poster.
    if (
      !bridge.take_shader_draws &&
      svg.includes("%3EGPU shader (render to preview)%3C/text%3E")
    )
      throw new Error(
        "This shader video needs a rebuilt WASM bridge with shader support."
      );
    const shaders = svg.includes("fframes:shader-");
    const blends = svg.includes("mix-blend-mode=");
    if (!editFrame && !shaders && !blends) return svg;
    const root = parseSvg(svg);
    // Native SVG accepts this as a presentation attribute. Browsers only
    // honor the CSS property, including when rasterizing the SVG as an image.
    if (blends) {
      for (const layer of Array.from(
        root.querySelectorAll<SVGElement>("[mix-blend-mode]")
      ))
        layer.style.mixBlendMode ||= layer.getAttribute("mix-blend-mode")!;
    }
    editFrame?.(root, data, index);
    if (shaders) assets(this.bridge).shaders.capture(root, bridge);
    return root;
  }

  private async run<R>(
    data: T,
    config: RenderOptions,
    encodeJob: (
      video: VideoMeta,
      source: (index: number) => string | SVGSVGElement,
      options: JobOptions
    ) => Promise<R>,
    player?: AbortSignal
  ): Promise<R> {
    const job = new AbortController();
    const signals = [this.signal, config.signal, player];
    for (const signal of signals) signal?.throwIfAborted();
    const snapshot = this.snapshot(data);
    const cancel = (event: Event) =>
      job.abort((event.target as AbortSignal).reason);
    for (const signal of signals) signal?.addEventListener("abort", cancel);
    let fork:
      | ReturnType<ParameterizedController["snapshot_params"]>
      | undefined;
    try {
      const options = {
        ...config,
        signal: job.signal,
        abort: job.abort.bind(job),
      };
      let video = await abortable(this.ready, job.signal);
      job.signal.throwIfAborted();
      // A preview may use fallback media. Never deliver an incomplete file.
      for (const [name, item] of assets(this.bridge).media) {
        if (item.tag === "Error") throw new Error(`${name}: ${item.value}`);
      }
      if (this.parameterBridge) {
        // A parameter can change the timeline. Resolve it on the job's own
        // video so preview edits and other jobs cannot change its frames.
        const json = this.parametersJson(snapshot);
        try {
          fork = this.parameterBridge.snapshot_params(json);
          video = this.readMeta(
            await prepareProject(fork, this.options.lockFps, this.bridge),
            fork
          );
        } catch (error) {
          throw panicError(error);
        }
        job.signal.throwIfAborted();
      }
      const result = await encodeJob(
        video,
        index => this.frame(index, snapshot, "render", fork),
        options
      );
      options.onProgress?.(1);
      return result;
    } catch (error) {
      // wasm-bindgen can reject with Rust's validation message as a string.
      if (typeof error === "string" && !job.signal.aborted)
        throw new Error(error);
      throw error;
    } finally {
      for (const signal of signals)
        signal?.removeEventListener("abort", cancel);
      if (fork) releaseBridge(fork.free.bind(fork));
    }
  }

  readonly render = (
    data: T,
    options: RenderOptions = {},
    player?: AbortSignal
  ) =>
    this.run(
      data,
      options,
      (video, source, config) => encode(this.bridge, video, source, config),
      player
    );

  readonly renderTo = async (
    data: T,
    stream: WritableStream<VideoWrite>,
    options: RenderOptions = {},
    player?: AbortSignal
  ) => {
    // Own the file from the moment the job starts, even if media is still loading.
    const writer = stream.getWriter();
    try {
      await this.run(
        data,
        options,
        (video, source, config) =>
          encodeToStream(this.bridge, video, source, config, writer),
        player
      );
    } catch (error) {
      await writer.abort(error).catch(() => {});
      throw error;
    } finally {
      writer.releaseLock();
    }
  };

  readonly dispose = () => {
    if (this.signal.aborted) return;
    disposeAssets(this.bridge);
    inUse.delete(this.bridge);
    releaseBridge(this.releaseBridge);
  };
}
