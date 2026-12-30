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
  ParameterValues,
  TimelineRange,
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
import {
  VideoFrameBufferManager,
  withVideoResolver,
} from "./services/VideoFrameBufferManager";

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
  a: TimelineRange[] | null | undefined,
  b: TimelineRange[] | null | undefined
) {
  if (!a || !b) return a === b;
  return (
    a.length === b.length &&
    a.every(
      ({ name, start, end }, i) =>
        name === b[i].name && start === b[i].start && end === b[i].end
    )
  );
}

// Keep the metadata reference stable for edits that only affect the picture.
// The transport rebuilds its mix and restarts its clock when they change.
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

/** Mount a parameterized renderer with Rust defaults and automatic controls. */
export function renderEditor<T extends object>(
  renderer: ParameterizedRenderer<T>,
  options?: ParameterizedPlayerOptions<T>
): EditorHandle<T>;
/** Mount directly from a parameterized WASM project. */
export function renderEditor<T extends object = ParameterValues>(
  bridge: ParameterizedController,
  options?: ParameterizedPlayerOptions<T> & RendererOptions<T>
): EditorHandle<T>;
/** Mount a player for an existing renderer. The caller owns the renderer. */
export function renderEditor<T extends object>(
  renderer: VideoRenderer<T>,
  options: PlayerOptions<T>
): EditorHandle<T>;
/** Projects with no inputs do not need an empty initialValues object. */
export function renderEditor(
  renderer: VideoRenderer<Record<string, never>>,
  options?: Omit<
    PlayerOptions<Record<string, never>>,
    "initialValues" | "Controls" | "presets"
  >
): EditorHandle<Record<string, never>>;
/** Prepare a renderer and mount a player in one step. The player owns this renderer. */
export function renderEditor<T extends object>(
  bridge: WasmController,
  options: StudioOptions<T>
): EditorHandle<T>;
/** Preview an unmodified project without defining a data model. */
export function renderEditor(
  bridge: WasmController,
  options?: Omit<
    PlayerOptions<Record<string, never>>,
    "initialValues" | "Controls" | "presets"
  > &
    MediaOptions &
    Pick<RendererOptions<Record<string, never>>, "shaders">
): EditorHandle<Record<string, never>>;
export function renderEditor<T extends object>(
  source: WasmController | VideoRenderer<T>,
  settings: ParameterizedPlayerOptions<T> & RendererOptions<T> = {}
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

  const owned = "render_frame" in source;
  const project = owned ? new BrowserRenderer<T>(source, settings) : source;
  if (!(project instanceof BrowserRenderer)) {
    throw new TypeError(
      "Pass a renderer returned by loadRenderer or createRenderer from this copy of @fframes/editor"
    );
  }
  const renderer: BrowserRenderer<T> = project;
  renderer.signal.throwIfAborted();
  const { bridge, parameters, defaults } = renderer;
  if (mountedBridges.has(bridge))
    throw new Error("Use a separate renderer for each mounted player");
  const startValues = initialValues ?? defaults;
  const initial = renderer.snapshot(startValues ?? {});
  const variants = presets.map(({ label, values }) => ({
    label,
    values: renderer.snapshot(values),
  }));
  const initialPreset = presets.findIndex(
    preset => preset.values === startValues
  );
  let selected = initialPreset;
  let values = structuredClone(initial);
  let applied = values;
  let video: VideoMeta;
  let parameterError = "";
  let applying = false;
  let mounted = false;
  mountedHosts.add(container);
  mountedBridges.add(bridge);
  const playback: { current: Playback | null } = { current: null };
  const refresh: { current: (() => void) | null } = { current: null };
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
  let buffer: VideoFrameBufferManager | undefined;

  function notify(event: string, frame: number) {
    if (lifetime.signal.aborted) return;
    switch (event) {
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
      .render(values, withProgress(config), lifetime.signal)
      .catch(renderFailure);
  }

  function renderTo(
    stream: WritableStream<VideoWrite>,
    config?: RenderOptions
  ) {
    return renderer
      .renderTo(values, stream, withProgress(config), lifetime.signal)
      .catch(renderFailure);
  }

  function redraw() {
    refresh.current?.();
    refreshFilmstrip.current?.();
  }

  // While an async bridge is busy, retain only the latest set of values. Never
  // remount the player or take focus away from a control during an edit.
  async function applyParameters() {
    applying = true;
    try {
      let next: T;
      do {
        next = values;
        try {
          const updated = await renderer.updatePreview(next);
          lifetime.signal.throwIfAborted();
          if (!sameTimeline(video, updated)) video = updated;
          applied = next;
          parameterError = "";
        } catch (error) {
          if (lifetime.signal.aborted) return;
          if (!mounted && next === values) throw error;
          report(error);
          parameterError =
            error instanceof Error ? error.message : String(error);
        }
      } while (next !== values);
    } finally {
      applying = false;
    }
    if (mounted) redraw();
  }

  function replace(next: T, index: number) {
    lifetime.signal.throwIfAborted();
    values = next;
    selected = index;
    settings.onChange?.(structuredClone(next));
    if (defaults) {
      // Reflect the draft in controlled inputs immediately. Only draw a new
      // frame after Rust accepts it, especially for expensive scenes.
      refreshPanel.current?.();
      if (mounted && !applying) void applyParameters();
    } else {
      applied = values;
      redraw();
    }
  }
  function update(patch: Partial<T>) {
    replace(
      defaults
        ? renderer.snapshot({ ...values, ...patch })
        : { ...values, ...structuredClone(patch) },
      -1
    );
  }
  function reset() {
    replace(structuredClone(initial), initialPreset);
  }
  function seek(frame: number) {
    if (Number.isFinite(frame)) playback.current?.seek(Math.round(frame));
  }

  const ready = renderer.ready.then(async metadata => {
    lifetime.signal.throwIfAborted();
    video = metadata;
    if (defaults) await applyParameters();
    lifetime.signal.throwIfAborted();
    const project = assets(bridge);
    buffer = new VideoFrameBufferManager(video.fps, () => refresh.current?.());
    for (const [name, source] of project.videos)
      buffer.registerVideo(name, source);
    const resolve = buffer.requestFrame;
    const renderFrame = (index: number, playing: boolean) => {
      if (lifetime.signal.aborted) return "";
      const svg = withVideoResolver(resolve, () =>
        renderer.frame(index, applied, playing ? "playback" : "still")
      );
      if (typeof svg === "string") return svg;
      project.shaders.preview(svg, () => refresh.current?.());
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
            refreshPanel,
            refreshFilmstrip,
            render,
            controls: transport => {
              if (!Controls && !parameters.length) return null;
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
                      values={values}
                      change={(key, value) =>
                        update({ [key]: value } as Partial<T>)
                      }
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

  const dispose = () => {
    if (lifetime.signal.aborted) return;
    lifetime.abort();
    renderer.signal.removeEventListener("abort", dispose);
    playback.current?.pause();
    mount.remove();
    queueMicrotask(() => root.unmount());
    buffer?.dispose();
    mountedHosts.delete(container);
    mountedBridges.delete(bridge);
    if (owned) renderer.dispose();
    if (!host) document.title = previousTitle;
  };
  renderer.signal.addEventListener("abort", dispose);
  return {
    ready,
    update,
    reset,
    getValues: () => structuredClone(values),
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
