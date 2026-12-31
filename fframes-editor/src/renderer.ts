import { BrowserRenderer, releaseBridge } from "./services/Renderer";
import { registry } from "./services/ProjectRegistry";

/** A named interval of zero-based frames. Includes start and excludes end. */
export interface TimelineRange {
  readonly name: string;
  readonly start: number;
  readonly end: number;
}

/** Start and end can be fractional frames. Older bridges use zero offset and normal speed. */
export interface AudioRange extends TimelineRange {
  /** Seconds skipped in the source before the clip starts. */
  readonly offset?: number;
  /** Source seconds played per second of timeline. */
  readonly rate?: number;
}

/** The complete project timeline, including scenes hidden in the player. */
export interface VideoMeta {
  /** Rust video type name. */
  readonly name: string;
  /** Frame width and height in pixels. */
  readonly width: number;
  readonly height: number;
  /** CSS color behind the SVG. Older bridges default to black. */
  readonly backgroundColor?: string;
  /** Output frames per second, including any lockFps override. */
  readonly fps: number;
  /** Source frame rate when lockFps changes it. */
  readonly originalFps?: number | undefined;
  /** Total frames. The last valid index is durationInFrames - 1. */
  readonly durationInFrames: number;
  readonly hasAudio: boolean;
  /** Audio source filenames and their intervals on the video timeline. */
  readonly audioMap: AudioRange[] | null | undefined;
  /** Changes with any setting of the audio mix, including levels and effects. */
  readonly audioKey?: string | undefined;
  /** Scene names and their intervals, which can overlap. */
  readonly scenesTimeline: TimelineRange[] | null | undefined;
}

/** Font properties used to register a face in the browser. */
export interface FontInfo {
  readonly name: string;
  readonly style: string;
  readonly weight: number;
}

/** One stateful Rust audio mix. Blocks use absolute sample offsets at 48 kHz. */
export interface AudioMixer {
  mix(start: number, left: Float32Array, right: Float32Array): void;
  free(): void;
}

/**
 * Implemented by the Rust project's generated WasmBridge. Pass the result of
 * create_wasm_bridge() after initializing the WASM module.
 */
interface Bridge {
  /** Prepare the timeline after all media is registered. */
  prepare(fps?: number): Promise<VideoMeta>;
  /** Return the full-resolution SVG markup for a frame. */
  render_frame(frame: bigint): string;
  /** Resolved parameter values as JSON, including conditional defaults, when available. */
  parameter_values?(): string | undefined;
  /** Original text for numeric controls with custom parsers, as a JSON object. */
  parameter_text?(): string | undefined;
  /** Draw a preview. A moving preview can use cheaper 3D sampling than a paused frame. */
  render_player_frame?(frame: bigint, playing?: boolean): string;
  /** Return an SVG for a filmstrip sample at this frame. */
  render_preview_frame(frame: bigint): string;
  /** Consume the shader layers referenced by the last SVG, in draw order. */
  take_shader_draws?(): ShaderDraw[];
  populate_static_fonts_db_with_static_fonts(): void;
  /** Return the original image bytes for a marker emitted by this WASM module. */
  get_static_image?(href: string): Uint8Array | undefined;
  get_static_font_data_by_index(index: number):
    | {
        readonly name: string;
        readonly data: Uint8Array;
        readonly info: FontInfo;
        free?(): void;
      }
    | null
    | undefined;
  get_static_audio_data_by_index(index: number):
    | {
        readonly name: string;
        readonly sample_rate: number;
        readonly fltp_data: Float32Array;
        free?(): void;
      }
    | null
    | undefined;
  /** Display samples only. Stereo peaks survive even if the channels cancel in mono. */
  get_static_audio_waveform_by_index?: Bridge["get_static_audio_data_by_index"];
  ingest_font(data: Uint8Array): FontInfo | undefined;
  add_audio_source(
    name: string,
    sampleRate: number,
    samples: Float32Array,
    right?: Float32Array
  ): void;
  /** Allocate a fresh mixer for this bridge's current timeline. */
  create_audio_mixer?(skipMissing?: boolean): AudioMixer;
  /** Supply a data URL or the original file bytes for synchronous Rust image reads. */
  add_image_source(
    name: string,
    url: string,
    width: number,
    height: number,
    dataUrl?: string,
    bytes?: Uint8Array
  ): void;
  /** Register a movie with its source clock, when known, for frame-accurate loops. */
  add_video_source_placeholder(
    name: string,
    path: string,
    width: number,
    height: number,
    durationSeconds: number,
    ticksPerSecond?: number
  ): void;
  /** Register VTT or explicitly named caption JSON and return its cue count. */
  add_subtitles_source(name: string, content: string): number;
  /** Register recognized caption JSON. Return undefined for animation JSON. */
  add_json_subtitles_source?(name: string, content: string): number | undefined;
  add_lottie_source(name: string, content: string): number | undefined;
}

/** A plain project takes all its editable data from the host application. */
export interface WasmController extends Bridge {
  readonly parameter_schema?: never;
}

/** A generated bridge for either a plain or a Rust-parameterized project. */
export type VideoController = WasmController | ParameterizedController;

/** Scalar inputs accepted by the Rust Parameters API. Omit optional fields without a value. */
export type ParameterValue = string | number | boolean;
export type ParameterValues = Record<string, ParameterValue>;

/** Omit a parameter or pass undefined to use its Rust default. */
export type ParameterOverrides<T extends object> = {
  [K in keyof T]?: T[K] | undefined;
};

// Distribute over unions, including named inputs covered by a string index.
type InputValue<Inputs, Key> = Inputs extends object
  ? Inputs[Key & keyof Inputs]
  : never;

// Keep explicit keys from both sides when one model is a dictionary.
type DraftFields<T, Other> = { [K in keyof T]: T[K] | InputValue<Other, K> };

/** An edit can still contain parser input while the player displays resolved defaults. */
export type ParameterDraft<
  Values extends object,
  Inputs extends object,
> = DraftFields<Values, Inputs> & Partial<DraftFields<Inputs, Values>>;

/** Description of one Rust argument, using its CLI name (for example, "square-size"). */
export interface VideoParameter {
  readonly name: string;
  readonly help: string;
  readonly type: "integer" | "number" | "string" | "boolean";
  readonly control:
    | "slider"
    | "number"
    | "checkbox"
    | "color"
    | "text"
    | "select";
  readonly default: ParameterValue | null;
  readonly value: ParameterValue | null;
  readonly choices: readonly string[];
  /** Inclusive minimum and maximum for a slider. */
  readonly range: readonly [number, number] | null;
  readonly step: number | null;
}

/** Generated by impl_wasm_bridge_for!(...; params = Args, build = build_video). */
export interface ParameterizedController extends Bridge {
  /** JSON with the same params array as the CLI's --params --json. */
  parameter_schema(): string;
  /** Validate and replace the live video, returning its updated timeline. */
  update_params(json: string, fps?: number): Promise<VideoMeta>;
  /** Allocate an independent video sharing the project's loaded media. */
  snapshot_params(json: string): VideoController & { free(): void };
}

/** Exports of a project built with wasm-bindgen or wasm-pack --target web. */
export interface VideoModule<C extends VideoController = WasmController> {
  /** Initialize the adjacent WASM binary. */
  default(): Promise<unknown>;
  /** Each call creates a new project instance. */
  create_wasm_bridge(): C & { free(): void };
}

/** Encoding options for a single call to render or renderTo, with or without a player. */
export interface RenderOptions {
  /** MP4 uses H.264/AAC (default). WebM uses VP9/Opus and preserves transparency. */
  format?: "mp4" | "webm";
  /** Force browser SVG rasterization instead of the automatic Canvas fast path. */
  renderer?: "auto" | "svg";
  /** Target bits per second. When omitted Mediabunny picks a high-quality bitrate. */
  videoBitrate?: number;
  /** Seconds between video keyframes. */
  keyFrameInterval?: number;
  /** WebCodecs acceleration hint. Defaults to the browser’s choice. */
  hardwareAcceleration?:
    | "prefer-hardware"
    | "prefer-software"
    | "no-preference";
  /** Cancel this render without disposing the project. */
  signal?: AbortSignal;
  /** Fraction completed in (0, 1]. The final 1 is sent after the file is complete. */
  onProgress?: (fraction: number) => void;
}

/** Positioned writes, compatible with a FileSystemWritableFileStream. */
export interface VideoWrite {
  type: "write";
  /** Absolute byte offset in the output file. */
  position: number;
  /** Encoded bytes to write at this offset. */
  data: Uint8Array;
}

export interface MediaOptions {
  /**
   * Map media paths to URLs when creating the renderer. Rust looks up each
   * file by basename, including the extension. Keep blob URLs alive until disposal.
   */
  dynamicMediaFolder?: Readonly<Record<string, string>>;
  /** Skip matching paths before loading dynamic media. */
  ignoreMediaRegex?: RegExp;
  /** Inline thumbnail images up to this size in bytes. Larger images use blob URLs and binary data. Defaults to 512 KiB. */
  dynamicImageSizeLimitBytes?: number;
  /** Override the project's frames per second for both preview and rendering. */
  lockFps?: number;
}

type ShaderTileMode = "Clamp" | "Repeat" | "Mirror" | "Decal";

/** A Rust shader with resolved source, local time and user uniforms. */
export interface ShaderDraw {
  /** SkSL source, including the translated entry point for a Shadertoy shader. */
  readonly shader: string;
  /** Image uniforms use URLs. Vectors are arrays of components. */
  readonly uniforms: readonly [string, number | number[] | string][];
  /** Optional sampling by image uniform name. Defaults to linear filtering and clamped edges. */
  readonly samplers?: readonly [
    string,
    {
      filter: "Linear" | "Nearest";
      tile_x: ShaderTileMode;
      tile_y: ShaderTileMode;
    },
  ][];
  readonly time: number;
  readonly time_delta: number;
  readonly frame: number;
}

/** One shader backend per project. The caller consumes the canvas synchronously. */
export interface ShaderRenderer {
  draw(
    layer: ShaderDraw,
    width: number,
    height: number,
    scale: number,
    images: ReadonlyMap<string, CanvasImageSource>
  ): HTMLCanvasElement;
  dispose(): void;
}

/** Project configuration shared by the player and every render made with this renderer. */
export interface RendererOptions<T extends object> extends MediaOptions {
  /** Create a shader backend on first use. See skiaShaders in @fframes/editor/skia. */
  shaders?: () => ShaderRenderer;
  /** Synchronously edit each SVG in place. Frame indices start at zero. */
  editFrame?: (svg: SVGSVGElement, data: Readonly<T>, frame: number) => void;
  /** Optional string transform. Runs before editFrame, including for thumbnails. */
  transformFrame?: (svg: string, data: Readonly<T>, frame: number) => string;
}

/** One prepared WASM project. Each job receives its own snapshot of the supplied data. */
export interface VideoRenderer<
  T extends object,
  Defaults extends object = never,
> {
  /** Only projects with Rust parameters supply defaults. */
  readonly defaults?: Readonly<Defaults>;
  /** Rust controls in declaration order. Empty for bridges without parameters. */
  readonly parameters: readonly VideoParameter[];
  /** Last accepted live timeline. Reading this before mounting a player requests the defaults.
   * Use player.ready for initialValues. Independent render jobs resolve their own data. */
  readonly ready: Promise<VideoMeta>;
  /** Encode a complete MP4 (default) or WebM in memory. Pass structured-cloneable data. */
  readonly render: (data: T, options?: RenderOptions) => Promise<Blob>;
  /** Encode directly to a seekable destination. Writes can revisit earlier positions. */
  readonly renderTo: (
    data: T,
    stream: WritableStream<VideoWrite>,
    options?: RenderOptions
  ) => Promise<void>;
  /** Cancel jobs and detach the player immediately. Await before freeing a caller-owned bridge. */
  readonly dispose: () => Promise<void>;
}

// The player both emits and accepts inputs. Keep their types invariant even
// for optional keys, without adding a field to the runtime API.
declare const parameterInputs: unique symbol;

/**
 * Pass just the overrides to render or renderTo. Rust fills omitted arguments
 * from their declared defaults and validates the result for each job.
 */
export interface ParameterizedRenderer<
  Values extends object,
  Inputs extends object = Values,
> extends VideoRenderer<ParameterOverrides<Inputs>, Values> {
  readonly [parameterInputs]?: (inputs: Required<Inputs>) => Required<Inputs>;
  /** Frozen initial values from Rust, omitting unset optional parameters. */
  readonly defaults: Readonly<Values>;
}

/**
 * Use the Rust argument schema for both the player and independent render jobs.
 * Values describes parsed Rust values seen by frame hooks. Supply Inputs as a
 * second type when a parser expects a different representation, such as "2s".
 *
 * @example
 * const renderer = createRenderer<HelloWorldData>(bridge);
 * const mp4 = await renderer.render({ slug: "Ada!" });
 * await renderer.dispose();
 */
export function createRenderer<
  Values extends object = ParameterValues,
  Inputs extends object = Values,
>(
  bridge: ParameterizedController,
  options?: RendererOptions<Values>
): ParameterizedRenderer<Values, Inputs>;
/**
 * Prepare a reusable browser renderer. No React, stylesheet or mount point is required.
 * Use one renderer per bridge and await dispose() before freeing the bridge.
 *
 * @example
 * const renderer = createRenderer<{ title: string }>(bridge, {
 *   editFrame(svg, data) {
 *     const title = svg.getElementById("title");
 *     if (title) title.textContent = data.title;
 *   },
 * });
 * const mp4 = await renderer.render({ title: "Hello" });
 * await renderer.dispose();
 */
export function createRenderer<T extends object = Record<string, never>>(
  bridge: WasmController,
  options?: RendererOptions<T>
): VideoRenderer<T>;
export function createRenderer<T extends object>(
  bridge: VideoController,
  options: RendererOptions<T> = {}
): VideoRenderer<T, T> {
  return new BrowserRenderer(bridge, options);
}

// Overlapping calls to the generated function each start an instance and keep
// the last one. Bridges of the others would then use the wrong memory.
function start(module: VideoModule<VideoController>) {
  const { started } = registry;
  let start = started.get(module.default);
  if (!start) {
    start = module.default();
    started.set(module.default, start);
    start.catch(() => started.delete(module.default));
  }
  return start;
}

/**
 * Load a trusted project on demand. Keep the generated JavaScript and its
 * WASM next to each other. The host controls the import, including its URL.
 * Resolves after media preparation. dispose() also frees the project's bridge.
 *
 * @example
 * const video = await loadRenderer<HelloWorldData>(import("./hello/index.js"));
 * try {
 *   const mp4 = await video.render({ slug: "Ada!" });
 * } finally {
 *   await video.dispose();
 * }
 */
export function loadRenderer<
  Values extends object = ParameterValues,
  Inputs extends object = Values,
>(
  module: Promise<VideoModule<ParameterizedController>>,
  options?: RendererOptions<Values>
): Promise<ParameterizedRenderer<Values, Inputs>>;
/** Load a project with host-defined data or no editable parameters. */
export function loadRenderer<T extends object = Record<string, never>>(
  module: Promise<VideoModule>,
  options?: RendererOptions<T>
): Promise<VideoRenderer<T>>;
export async function loadRenderer<T extends object>(
  module: Promise<VideoModule<VideoController>>,
  options: RendererOptions<T> = {}
): Promise<VideoRenderer<T, T>> {
  let bridge:
    | ReturnType<VideoModule<VideoController>["create_wasm_bridge"]>
    | undefined;
  let renderer: BrowserRenderer<T> | undefined;
  try {
    const project = await module;
    await start(project);
    bridge = project.create_wasm_bridge();
    renderer = new BrowserRenderer(bridge, options, bridge.free.bind(bridge));
    await renderer.loaded;
    return renderer;
  } catch (error) {
    if (renderer) await renderer.dispose();
    else if (bridge) releaseBridge(bridge.free.bind(bridge));
    throw typeof error === "string" ? new Error(error) : error;
  }
}
