import * as React from "react";
import { flushSync } from "react-dom";
import { createRoot } from "react-dom/client";
import { Editor } from "./ui/Editor.gen";
import { ParameterControls } from "./ui/ParameterControls";
import { EditorContext } from "./EditorContext.gen";
import {
  StudioContext,
  playbackRate,
  volumePercent,
  type EditorHandle,
  type Playback,
  type PlayerOptions,
  type ParameterizedPlayerOptions,
  type StudioOptions,
} from "./Studio.js";
import type {
  ParameterizedController,
  ParameterizedRenderer,
  ParameterOverrides,
  ParameterValues,
  AudioRange,
  VideoMeta,
  RenderOptions,
  RendererOptions,
  VideoWrite,
  VideoRenderer,
  WasmController,
  MediaOptions,
} from "./renderer.js";
import { assets } from "./services/FrameRenderer";
import { legacyAudioDuration } from "./services/MediaResolvers";
import { BrowserRenderer } from "./services/Renderer";
import { VideoFrameBufferManager } from "./services/VideoFrameBufferManager";

export * from "./renderer.js";
export type {
  EditorOptions,
  ControlsProps,
  EditorHandle,
  Playback,
  PlaybackControls,
  PlayerOptions,
  ParameterizedPlayerOptions,
  Preset,
  StudioOptions,
} from "./Studio.js";

const mountedHosts = new WeakSet<HTMLElement | ShadowRoot>();
const mountedBridges = new WeakSet<WasmController>();

/** @deprecated Only needed by bridges that request durations from JavaScript. */
export async function load_audio_wasm_callback(name: string): Promise<number> {
  return legacyAudioDuration(name);
}

function sameRanges(
  a: AudioRange[] | null | undefined,
  b: AudioRange[] | null | undefined
) {
  if (!a || !b) return a === b;
  return (
    a.length === b.length &&
    a.every(
      ({ name, start, end, offset, rate }, i) =>
        name === b[i].name &&
        start === b[i].start &&
        end === b[i].end &&
        offset === b[i].offset &&
        rate === b[i].rate
    )
  );
}

// Keep the metadata reference stable for edits that only affect the picture.
// A changed audio key refreshes the mix without restarting the picture clock.
function sameTimeline(a: VideoMeta, b: VideoMeta) {
  return (
    a.durationInFrames === b.durationInFrames &&
    a.fps === b.fps &&
    a.width === b.width &&
    a.height === b.height &&
    sameRanges(a.scenesTimeline, b.scenesTimeline) &&
    a.audioKey === b.audioKey &&
    sameRanges(a.audioMap, b.audioMap)
  );
}

type MountOptions<T extends object> = (
  | Partial<PlayerOptions<T>>
  | ParameterizedPlayerOptions<T>
) &
  RendererOptions<T>;

// Parameterized players emit partial overrides even with a complete preset.
// Keep those sources out of the overloads that promise complete onChange data.
type PlainRenderer<T extends object> = VideoRenderer<T> & { defaults?: never };
type PlainController = WasmController & { parameter_schema?: never };

/** Mount a parameterized renderer with Rust defaults and automatic controls. */
export function renderEditor<T extends object>(
  renderer: ParameterizedRenderer<T>,
  options?: ParameterizedPlayerOptions<T>
): EditorHandle<T, ParameterOverrides<T>>;
/** Mount directly from a parameterized WASM project. */
export function renderEditor<T extends object = ParameterValues>(
  bridge: ParameterizedController,
  options?: ParameterizedPlayerOptions<T> & RendererOptions<T>
): EditorHandle<T, ParameterOverrides<T>>;
/** Mount a player for an existing renderer. The caller owns the renderer. */
export function renderEditor<T extends object>(
  renderer: PlainRenderer<T>,
  options: PlayerOptions<T>
): EditorHandle<T>;
/** Projects with no inputs do not need an empty initialValues object. */
export function renderEditor(
  renderer: PlainRenderer<Record<string, never>>,
  options?: Omit<
    PlayerOptions<Record<string, never>>,
    "initialValues" | "Controls" | "presets"
  >
): EditorHandle<Record<string, never>>;
/** Prepare a renderer and mount a player in one step. The player owns this renderer. */
export function renderEditor<T extends object>(
  bridge: PlainController,
  options: StudioOptions<T>
): EditorHandle<T>;
/** Preview an unmodified project without defining a data model. */
export function renderEditor(
  bridge: PlainController,
  options?: Omit<
    PlayerOptions<Record<string, never>>,
    "initialValues" | "Controls" | "presets"
  > &
    MediaOptions &
    Pick<RendererOptions<Record<string, never>>, "shaders">
): EditorHandle<Record<string, never>>;
export function renderEditor<T extends object>(
  source: WasmController | VideoRenderer<T>,
  settings: MountOptions<T> = {}
): EditorHandle<T> {
  const owned = "render_frame" in source;
  const project = owned ? new BrowserRenderer<T>(source, settings) : source;
  if (!(project instanceof BrowserRenderer)) {
    throw new TypeError(
      "Pass a renderer returned by loadRenderer or createRenderer from this copy of @fframes/editor"
    );
  }
  try {
    return mountEditor(project, settings, owned);
  } catch (error) {
    if (owned) void project.dispose();
    throw error;
  }
}

function mountEditor<T extends object>(
  renderer: BrowserRenderer<T>,
  settings: MountOptions<T>,
  owned: boolean
): EditorHandle<T> {
  const {
    container: host,
    title,
    logo,
    initialValues,
    presets = [],
    Controls,
    showPanel,
  } = settings;
  const container = host ?? document.getElementById("root");
  if (!container) throw new Error("Missing #root for the fframes editor");
  if (mountedHosts.has(container))
    throw new Error("Dispose the player in this container before reusing it");

  const options = {
    embedded: !!host,
    hideDock: settings.hideDock ?? false,
    loop: settings.loop ?? true,
    playbackRate: playbackRate(settings.playbackRate ?? 1),
    volume:
      settings.volume === undefined
        ? undefined
        : volumePercent(settings.volume),
    muted: settings.muted ?? false,
    rewindStepInSeconds: settings.rewindStepInSeconds ?? 1,
    dynamicImageSizeLimitBytes:
      settings.dynamicImageSizeLimitBytes ?? 512 * 1024,
    volumeStepFrom0To100: settings.volumeStepFrom0To100 ?? 20,
    theme: settings.theme ?? "dark",
  };

  renderer.signal.throwIfAborted();
  const { bridge, parameters, defaults } = renderer;
  const onOverrides = defaults
    ? (settings as ParameterizedPlayerOptions<T>).onChange
    : undefined;
  if (mountedBridges.has(bridge))
    throw new Error("Use a separate renderer for each mounted player");
  const startValues = initialValues ?? defaults;
  const initial = renderer.inputs(initialValues ?? {});
  const variants = presets.map(({ label, values }) => ({
    label,
    values: renderer.inputs(values),
  }));
  const initialPreset = presets.findIndex(
    preset => preset.values === startValues
  );
  let selected = initialPreset;
  let inputs = structuredClone(initial);
  let parameterText: Record<string, string> | undefined;
  let values = renderer.snapshot(inputs);
  let applied = values;
  let video: VideoMeta;
  let parameterError = "";
  let applying = false;
  let edited = false;
  let mounted = false;
  const playback: { current: Playback | null } = { current: null };
  const refresh: { current: (() => void) | null } = { current: null };
  const pauseOnError: { current: (() => void) | null } = { current: null };
  const refreshPanel: { current: (() => void) | null } = { current: null };
  const refreshFilmstrip: { current: (() => void) | null } = { current: null };
  const lifetime = new AbortController();
  const previousTitle = document.title;
  let mountError: unknown;
  let initialized = false;
  function report(error: unknown) {
    if (
      lifetime.signal.aborted ||
      (error instanceof Error && error.name === "AbortError")
    )
      return;
    settings.onError?.(
      error instanceof Error ? error : new Error(String(error))
    );
  }
  function showError(error: unknown) {
    if (!lifetime.signal.aborted) {
      report(error);
      root.render(<div role="alert">{String(error)}</div>);
    }
  }
  // A private mount point lets StrictMode immediately remount in this host
  // while React finishes the previous root's cleanup outside its commit.
  const mount = document.createElement("div");
  mount.className = "ff-mount";
  mount.style.height = "100%";
  container.appendChild(mount);
  const root = createRoot(mount, {
    onUncaughtError(error) {
      if (initialized) showError(error);
      else mountError = error;
    },
  });
  mountedHosts.add(container);
  mountedBridges.add(bridge);
  let buffer: VideoFrameBufferManager | undefined;
  let waitingForShader = false;

  function notify(event: string, frame: number) {
    if (lifetime.signal.aborted) return;
    switch (event) {
      case "seek":
        assets(bridge).shaders.seek();
        break;
      case "frame":
        settings.onFrame?.(frame);
        break;
      case "play":
        settings.onPlay?.();
        break;
      case "pause":
        settings.onPause?.();
        break;
      case "ended":
        settings.onEnded?.();
        break;
    }
  }

  function withProgress(config?: RenderOptions): RenderOptions | undefined {
    if (!settings.onRenderProgress) return config;
    return {
      ...config,
      onProgress(fraction) {
        config?.onProgress?.(fraction);
        settings.onRenderProgress?.(fraction);
      },
    };
  }

  function renderFailure(error: unknown): never {
    report(error);
    throw error;
  }

  function render(config?: RenderOptions) {
    return renderer
      .render(inputs, withProgress(config), lifetime.signal)
      .catch(renderFailure);
  }

  function renderTo(
    stream: WritableStream<VideoWrite>,
    config?: RenderOptions
  ) {
    return renderer
      .renderTo(inputs, stream, withProgress(config), lifetime.signal)
      .catch(renderFailure);
  }

  function redraw() {
    refresh.current?.();
    refreshFilmstrip.current?.();
  }

  // Persist the original spelling of overrides such as "2s". Hooks and custom
  // controls use the resolved value (2), which a parser may not accept as input.
  function draftValues(text?: Record<string, string>) {
    if (!defaults) return values;
    const draft = { ...values };
    if (text) {
      for (const key of Object.keys(text) as (keyof T)[]) {
        if (Object.hasOwn(draft, key) && draft[key] === applied[key])
          draft[key] = text[key as string] as T[keyof T];
      }
    }
    return { ...draft, ...inputs };
  }

  // While an async bridge is busy, retain only the latest set of values. Never
  // remount the player or take focus away from a control during an edit.
  async function applyParameters() {
    applying = true;
    let accepted: Partial<T> | undefined;
    try {
      let next: Partial<T>;
      do {
        next = inputs;
        try {
          const updated = await renderer.updatePreview(next);
          lifetime.signal.throwIfAborted();
          if (!video || !sameTimeline(video, updated)) video = updated;
          applied = renderer.snapshot(next, bridge);
          const text = bridge.parameter_text?.();
          parameterText = text ? JSON.parse(text) : undefined;
          accepted = next;
          if (next === inputs) values = applied;
          else {
            // A queued edit can fail. Keep its draft but show the accepted
            // defaults and parsed values for every field it didn't change.
            const draft = { ...values };
            for (const { name } of parameters) {
              const key = name as keyof T;
              if (next[key] !== inputs[key]) continue;
              if (Object.hasOwn(applied, key)) draft[key] = applied[key];
              else delete draft[key];
            }
            values = draft;
          }
          parameterError = "";
        } catch (error) {
          if (lifetime.signal.aborted) return;
          if (!mounted && next === inputs) throw error;
          report(error);
          parameterError =
            error instanceof Error ? error.message : String(error);
        }
      } while (next !== inputs);
    } finally {
      applying = false;
    }
    // A duration change can call onFrame synchronously and start another edit.
    const changed = edited && accepted;
    edited = false;
    if (mounted) redraw();
    if (changed) onOverrides?.(structuredClone(changed));
  }

  function replace(
    next: Partial<T>,
    index: number,
    draft = renderer.snapshot(next)
  ) {
    lifetime.signal.throwIfAborted();
    inputs = next;
    values = draft;
    selected = index;
    if (defaults) {
      edited = true;
      // Reflect the draft in controlled inputs immediately. Only draw a new
      // frame after Rust accepts it, especially for expensive scenes.
      refreshPanel.current?.();
      if (mounted && !applying) void applyParameters();
    } else {
      settings.onChange?.(structuredClone(values));
      applied = values;
      redraw();
    }
  }
  function update(patch: Partial<T>) {
    if (!defaults) return replace({ ...values, ...structuredClone(patch) }, -1);
    // Other fields can be conditionally unset. Only restore the defaults of
    // fields that were explicitly cleared while Rust validates the change.
    const draft = { ...values, ...patch };
    for (const key of Object.keys(patch) as (keyof T)[]) {
      if (patch[key] !== undefined) continue;
      if (Object.hasOwn(defaults, key)) draft[key] = defaults[key];
      else delete draft[key];
    }
    replace(renderer.inputs({ ...inputs, ...patch }), -1, draft);
  }
  function reset() {
    replace(structuredClone(initial), initialPreset);
  }
  function seek(frame: number) {
    if (Number.isFinite(frame)) playback.current?.seek(Math.round(frame));
  }

  const ready = renderer.loaded.then(async metadata => {
    lifetime.signal.throwIfAborted();
    if (metadata) video = metadata;
    else {
      // An initial onChange can enqueue another edit before mounting.
      do {
        await applyParameters();
      } while (edited && !lifetime.signal.aborted);
    }
    lifetime.signal.throwIfAborted();
    const project = assets(bridge);
    const preview = new VideoFrameBufferManager(
      project.videos,
      video.fps,
      () => refresh.current?.(),
      error => {
        // A normal pause would immediately request the failed frame again.
        pauseOnError.current?.();
        report(error);
      }
    );
    buffer = preview;
    const renderFrame = (index: number, playing: boolean) => {
      if (lifetime.signal.aborted) return "";
      waitingForShader = false;
      const svg = preview.render(
        () => renderer.frame(index, applied, playing ? "playback" : "still"),
        playing
      );
      if (typeof svg === "string") {
        project.shaders.clearPreview();
        return svg;
      }
      waitingForShader = project.shaders.preview(svg, playing, () =>
        refresh.current?.()
      );
      return new XMLSerializer().serializeToString(svg);
    };
    const name =
      title ?? video.name.split("::").pop()?.split("<")[0] ?? "fframes";
    if (!host) document.title = name;
    mounted = true;
    flushSync(() =>
      root.render(
        <StudioContext.Provider
          value={{
            mount,
            title: name,
            logo,
            embedded: !!host,
            options,
            showPanel:
              showPanel ??
              (!!Controls || variants.length > 0 || parameters.length > 0),
            presets: variants.map(preset => preset.label),
            selectedPreset: () => selected,
            selectPreset: index =>
              replace(structuredClone(variants[index].values), index),
            reset,
            controller: bridge,
            onError: report,
            thumbnail: index => renderer.frame(index, applied, "thumbnail"),
            get video() {
              return video;
            },
            playback,
            refresh,
            pauseOnError,
            refreshPanel,
            refreshFilmstrip,
            render,
            controls: transport => {
              if (!Controls && !parameters.length) return null;
              const displayed = draftValues(parameterText);
              return (
                <>
                  {Controls ? (
                    <Controls
                      {...transport}
                      seek={seek}
                      video={video}
                      parameters={parameters}
                      values={values}
                      update={update}
                      reset={reset}
                      render={render}
                      renderTo={renderTo}
                    />
                  ) : (
                    <ParameterControls
                      parameters={parameters}
                      values={displayed}
                      overrides={inputs}
                      change={(name, value) => {
                        // Blur can run before React draws a host update.
                        const key = name as keyof T;
                        if (
                          value === undefined &&
                          displayed[key] !== draftValues(parameterText)[key]
                        )
                          return;
                        update({ [name]: value } as Partial<T>);
                      }}
                      reset={reset}
                      showReset={!variants.length}
                    />
                  )}
                  {parameterError && (
                    <div className="ff-parameter-error" role="alert">
                      {parameterError}
                    </div>
                  )}
                </>
              );
            },
          }}
        >
          <EditorContext
            options={options}
            entries={Array.from(project.media)}
            notify={notify}
            onError={report}
            renderFrame={renderFrame}
            videoMeta={video}
          >
            <Editor />
          </EditorContext>
        </StudioContext.Provider>
      )
    );
    if (mountError) throw mountError;
    initialized = true;
    return video;
  });
  ready.catch(showError);

  const dispose = async () => {
    if (lifetime.signal.aborted) return owned ? renderer.dispose() : undefined;
    lifetime.abort();
    renderer.signal.removeEventListener("abort", dispose);
    playback.current?.pause();
    mount.remove();
    queueMicrotask(() => root.unmount());
    buffer?.dispose();
    if (buffer && !renderer.signal.aborted)
      assets(bridge).shaders.clearPreview();
    mountedHosts.delete(container);
    mountedBridges.delete(bridge);
    if (!host) document.title = previousTitle;
    if (owned) await renderer.dispose();
  };
  renderer.signal.addEventListener("abort", dispose);
  return {
    ready,
    get buffering() {
      return (
        !lifetime.signal.aborted && (waitingForShader || !!buffer?.buffering)
      );
    },
    update,
    reset,
    getValues: () => structuredClone(draftValues()),
    render,
    renderTo,
    dispose,
    play: () => playback.current?.play(),
    pause: () => playback.current?.pause(),
    setVolume: value => playback.current?.setVolume(value),
    setMuted: muted => playback.current?.setMuted(muted),
    setLoop: loop => playback.current?.setLoop(loop),
    setPlaybackRate: rate => playback.current?.setPlaybackRate(rate),
    seek,
  };
}
