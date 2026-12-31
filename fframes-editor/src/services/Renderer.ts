import type {
  RendererOptions,
  ParameterizedController,
  VideoParameter,
  VideoRenderer,
  VideoMeta,
  VideoController,
  RenderOptions,
  VideoWrite,
} from "../renderer";
import { encode, encodeToStream, type JobOptions } from "./Encoder";
import { abortable } from "./abortable";
import { assets, disposeAssets, parseSvg } from "./FrameRenderer";
import { loadProjectMedia, prepareProject } from "./MediaResolvers";
import { registerMixer } from "./AudioMixer";
import { registry } from "./ProjectRegistry";

const { inUse } = registry;
const emptySvg = '<svg xmlns="http://www.w3.org/2000/svg"/>';

// wasm-bindgen can reject with a Rust message. Normalize it before a stream
// sees the failure, while leaving the caller's cancellation reason intact.
function renderError(error: unknown) {
  return typeof error === "string" ? new Error(error) : error;
}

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
  bridge: VideoController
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

export class BrowserRenderer<T extends object> implements VideoRenderer<T, T> {
  readonly loaded: Promise<VideoMeta | undefined>;
  readonly signal: AbortSignal;
  readonly parameters: readonly VideoParameter[];
  readonly defaults?: Readonly<T>;
  private readonly parameterBridge?: ParameterizedController;
  private timeline?: Promise<VideoMeta>;
  private pending?: Promise<void>;

  constructor(
    readonly bridge: VideoController,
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
    this.loaded = this.load();
    // A renderer can be disposed before the first timeline is requested.
    this.loaded.catch(() => {});
  }

  private async load() {
    const { bridge, options } = this;
    if (
      options.lockFps !== undefined &&
      !(Number.isSafeInteger(options.lockFps) && options.lockFps > 0)
    ) {
      throw new RangeError("lockFps must be a positive integer");
    }
    await loadProjectMedia(bridge, options);
    // The default file may not exist in an upload-only project. Resolve the
    // timeline only once the player or render job supplies its parameters.
    if (!this.parameterBridge) return this.prepareTimeline();
  }

  private prepareTimeline() {
    return this.readProject(() =>
      prepareProject(this.bridge, this.options.lockFps)
    );
  }

  get ready() {
    return (this.timeline ??= this.loaded.then(
      meta => meta ?? this.prepareTimeline()
    ));
  }

  // Older WASM bridges borrow the live video across an await. A replacement
  // player and disposal both have to wait for that borrow to end.
  private async readProject(read: () => Promise<VideoMeta>) {
    while (this.pending) await this.pending;
    this.signal.throwIfAborted();
    let finish!: () => void;
    this.pending = new Promise(resolve => {
      finish = resolve;
    });
    try {
      return this.readMeta(await read());
    } catch (error) {
      throw panicError(error);
    } finally {
      this.pending = undefined;
      finish();
    }
  }

  /** Keep only supplied inputs. An explicit value can override a conditional default. */
  inputs(data: Partial<T>): Partial<T> {
    if (!this.defaults) return structuredClone(data);
    if (Object.prototype.toString.call(data) !== "[object Object]")
      throw new TypeError("Pass parameter overrides as a JavaScript object");
    return Object.fromEntries(
      Object.entries(data).filter(([, value]) => value !== undefined)
    ) as Partial<T>;
  }

  /** Controls and frame hooks see the values of the accepted video, including omitted fields. */
  snapshot(data: Partial<T>, bridge?: VideoController): T {
    if (!this.defaults) return data as T;
    const json = bridge?.parameter_values?.();
    if (
      bridge &&
      !json &&
      (this.options.transformFrame || this.options.editFrame)
    )
      throw new Error(
        "Rebuild the WASM bridge to use parsed parameters in frame hooks."
      );
    return json ? JSON.parse(json) : { ...this.defaults, ...data };
  }

  private parametersJson(data: Partial<T>) {
    const overrides: Record<string, unknown> = Object.create(null);
    for (const [name, value] of Object.entries(data)) {
      // Older bridges cannot replay parsed defaults (such as 3 from "3s").
      // Boolean flags already resolve their effective defaults in clap.
      if (
        !this.parameterBridge?.parameter_values &&
        typeof value !== "boolean" &&
        value === this.defaults?.[name as keyof T]
      )
        continue;
      // Reject non-finite numbers before JSON.stringify turns them into null.
      if (
        typeof value !== "string" &&
        typeof value !== "boolean" &&
        !Number.isFinite(value)
      )
        throw new TypeError(`Invalid value for parameter "${name}"`);
      if (
        typeof value === "number" &&
        !Number.isSafeInteger(value) &&
        Number.isInteger(value) &&
        this.parameters.some(p => p.name === name && p.type === "integer")
      )
        throw new TypeError(
          `Pass the large integer "${name}" as a decimal string`
        );
      overrides[name] = value;
    }
    return JSON.stringify(overrides);
  }

  async updatePreview(data: Partial<T>) {
    this.signal.throwIfAborted();
    const bridge = this.parameterBridge;
    if (!bridge) return this.ready;
    const json = this.parametersJson(data);
    const { lockFps } = this.options;
    let metadata = await this.readProject(() =>
      bridge.update_params(json, lockFps)
    );
    // Older bridges only accept the frame rate in prepare(). Reused bridges
    // can also retain the previous player's override until prepared again.
    const fps = lockFps ?? metadata.originalFps;
    if (fps && metadata.fps !== fps) metadata = await this.prepareTimeline();
    this.timeline = Promise.resolve(metadata);
    return metadata;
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
    // Svgr::empty() leaves only the project background. Hooks still get an SVG.
    if (source === "") source = emptySvg;
    const { transformFrame, editFrame } = this.options;
    // Only touch attributes. Authored text may contain literal marker URLs.
    let prepared: SVGSVGElement | undefined;
    if (
      source.includes("fframes:asset-") ||
      /font-family=["'][^"']*\d/.test(source)
    ) {
      prepared = parseSvg(source);
      const project = assets(this.bridge);
      for (const image of Array.from(
        prepared.querySelectorAll("image, feImage")
      )) {
        const href =
          image.getAttributeNode("href") ??
          image.getAttributeNode("xlink:href");
        if (href?.value.startsWith("fframes:asset-"))
          href.value = project.imageUrl(href.value);
      }
      // A word of an unquoted CSS family cannot start with a digit, as in "Inter 18pt".
      for (const element of Array.from(
        prepared.ownerDocument.querySelectorAll("[font-family]")
      )) {
        const name = element.getAttribute("font-family")!;
        if (/^(?:[a-z_][\w-]*\s+)*\d[\w -]*$/i.test(name))
          element.setAttribute("font-family", "'" + name + "'");
      }
      if (transformFrame) {
        source = new XMLSerializer().serializeToString(prepared);
        prepared = undefined;
      }
    }
    const transformed = transformFrame
      ? transformFrame(source, data, index)
      : source;
    const svg = transformed === "" ? emptySvg : transformed;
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
    if (!editFrame && !shaders && !blends) return prepared ?? svg;
    const root = prepared ?? parseSvg(svg);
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
    data: Partial<T>,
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
    const inputs = this.inputs(data);
    const cancel = (event: Event) =>
      job.abort((event.target as AbortSignal).reason);
    for (const signal of signals) signal?.addEventListener("abort", cancel);
    let fork:
      | ReturnType<ParameterizedController["snapshot_params"]>
      | undefined;
    let preparing: Promise<VideoMeta> | undefined;
    try {
      const options = {
        ...config,
        signal: job.signal,
        abort: (reason: unknown) => job.abort(renderError(reason)),
      };
      let video = await abortable(this.loaded, job.signal);
      job.signal.throwIfAborted();
      // A preview may use fallback media. Never deliver an incomplete file.
      for (const [name, item] of assets(this.bridge).media) {
        if (item.tag === "Error") throw new Error(`${name}: ${item.value}`);
      }
      if (!video) {
        // A parameter can change the timeline. Resolve it on the job's own
        // video so preview edits and other jobs cannot change its frames.
        const json = this.parametersJson(inputs);
        try {
          const snapshot = this.parameterBridge!.snapshot_params(json);
          fork = snapshot;
          preparing = prepareProject(
            snapshot,
            this.options.lockFps,
            this.bridge,
            job.signal
          ).then(meta => this.readMeta(meta, snapshot));
          video = await abortable(preparing, job.signal);
          preparing = undefined;
        } catch (error) {
          throw panicError(error);
        }
        job.signal.throwIfAborted();
      }
      const snapshot = this.snapshot(inputs, fork);
      const result = await encodeJob(
        video,
        index => this.frame(index, snapshot, "render", fork),
        options
      );
      options.onProgress?.(1);
      return result;
    } catch (error) {
      throw job.signal.aborted ? error : renderError(error);
    } finally {
      for (const signal of signals)
        signal?.removeEventListener("abort", cancel);
      if (fork) {
        const free = fork.free.bind(fork);
        // Abort the writer immediately. A legacy prepare can still be borrowing
        // this independent snapshot, so release it only once that call settles.
        if (preparing) {
          const release = () => releaseBridge(free);
          void preparing.then(release, release);
        } else releaseBridge(free);
      }
    }
  }

  readonly render = (
    data: Partial<T>,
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
    data: Partial<T>,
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

  readonly dispose = async () => {
    const first = !this.signal.aborted;
    if (first) disposeAssets(this.bridge);
    if (this.pending) await this.pending;
    if (first) {
      inUse.delete(this.bridge);
      releaseBridge(this.releaseBridge);
    }
  };
}
