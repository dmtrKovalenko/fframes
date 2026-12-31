import * as React from "react";
import type {
  RenderOptions,
  MediaOptions,
  ParameterDraft,
  ParameterOverrides,
  RendererOptions,
  VideoMeta,
  VideoParameter,
  VideoWrite,
  VideoController,
} from "./renderer.js";

/** Commands available after the player is ready. They never change the rendered file. */
export interface PlaybackControls {
  /** Round and clamp to a valid frame, preserving playback state. */
  seek: (frame: number) => void;
  /** Start or resume preview playback. */
  play: () => void;
  /** Stop playback at the displayed frame. */
  pause: () => void;
  /** Set preview volume in percent, clamped to 0 through 100. */
  setVolume: (percent: number) => void;
  /** Mute or restore the previous nonzero volume. */
  setMuted: (muted: boolean) => void;
  /** Toggle repeat at the end of the timeline. */
  setLoop: (loop: boolean) => void;
  /** Change preview speed. The multiplier must be positive and finite. */
  setPlaybackRate: (rate: number) => void;
}

/** Live transport values passed to custom controls. */
export interface Playback extends PlaybackControls {
  /** Current zero-based frame. */
  readonly frame: number;
  /** True while the transport is running. */
  readonly playing: boolean;
}

export interface EditorHandle<T extends object, Patch = Partial<T>>
  extends PlaybackControls {
  /** Resolves when the first frame is mounted and playback commands are available. */
  readonly ready: Promise<VideoMeta>;
  /** Whether the current frame awaits a video frame or shader image. Excludes prefetch. */
  readonly buffering: boolean;
  /** Detach immediately. Await before freeing a directly supplied bridge. A supplied renderer stays usable. */
  dispose: () => Promise<void>;
  /** Shallow-merge a typed patch. Redraw the current frame and refresh thumbnails. */
  update: (patch: Patch) => void;
  /** Restore the values supplied at mount. */
  reset: () => void;
  /** Copy the current draft, including unvalidated edits and original parser inputs. */
  getValues: () => T;
  /** Render a snapshot of the current player values, independent of playback position. */
  render: (options?: RenderOptions) => Promise<Blob>;
  /** Render the current values to a seekable stream, closing it on success. */
  renderTo: (
    stream: WritableStream<VideoWrite>,
    options?: RenderOptions
  ) => Promise<void>;
}

/** Props supplied to a custom React component in the left panel. */
export interface ControlsProps<T extends object, Patch = Partial<T>>
  extends Playback,
    Pick<EditorHandle<T, Patch>, "update" | "reset" | "render" | "renderTo"> {
  /** Current player values. Apply changes through update. */
  readonly values: Readonly<T>;
  /** The Rust parameter schema. Use it to read labels, slider bounds and choices. */
  readonly parameters: readonly VideoParameter[];
  /** Project dimensions, frame rate, duration and timelines. */
  readonly video: VideoMeta;
}

/** A named input for previewing and rendering a variant. */
export interface Preset<T extends object> {
  readonly label: string;
  readonly values: T;
}

/** Optional player presentation and transport settings. */
export interface PlayerOptions<T extends object> {
  /** Defaults to #root. Pass a ShadowRoot with the editor stylesheet for isolated styles and SVG IDs. */
  container?: HTMLElement | ShadowRoot;
  /** Project label and download filename without extension. Defaults to the video name. */
  title?: string;
  /** Logo beside the project title. Omit for the fframes mark, pass a React element to replace it or false to hide it. */
  logo?: React.ReactElement | false;
  /** Initial values for the preview and its reset action. */
  initialValues: T;
  /** Named variants shown above custom controls. Selecting one replaces all values. */
  presets?: readonly Preset<T>[];
  /** Pass "none" to show just the picture and drive it with your own controls. Defaults to "studio". */
  ui?: "studio" | "none";
  /** Left panel component. Omit to generate controls from the Rust parameter schema. */
  Controls?: React.ComponentType<ControlsProps<T>>;
  /** Show the left panel initially. Defaults to true for controls, parameters or presets. */
  showPanel?: boolean;
  /** Start with the timeline hidden. The playback buttons remain available. */
  hideDock?: boolean;
  /** Repeat from the start or the pinned frame. Defaults to true. */
  loop?: boolean;
  /** Initial preview volume in percent. Embedded players default to 60. */
  volume?: number;
  /** Start with preview audio muted. */
  muted?: boolean;
  /** Initial playback speed. Defaults to 1. */
  playbackRate?: number;
  /** Called when the zero-based frame changes, including seeks. */
  onFrame?: (frame: number) => void;
  /** Playback started or resumed. */
  onPlay?: () => void;
  /** Playback stopped, including at the end of a non-looping video. */
  onPause?: () => void;
  /** Fired after the last frame when looping is disabled. */
  onEnded?: () => void;
  /** The latest accepted inputs for persistence. Rejected drafts never fire this callback. */
  onChange?: (values: T) => void;
  /** Loading, parameter, preview or render error. Expected cancellations are excluded. */
  onError?: (error: Error) => void;
  /** Fraction from 0 to 1 for jobs started through the player, including the Render button. */
  onRenderProgress?: (fraction: number) => void;
  /** Horizontal arrow and jump button interval in whole seconds. Defaults to one. */
  rewindStepInSeconds?: number;
  /** Volume shortcut step in percentage points. Defaults to 20. */
  volumeStepFrom0To100?: number;
  /** Player appearance. Defaults to dark. */
  theme?: "dark" | "light" | "system";
}

// Name the known parameters even if the caller accepts a dictionary of inputs.
type KnownInputs<T, Inputs> = Inputs & Pick<Inputs, keyof T & keyof Inputs>;

/** A player with Rust defaults accepts just the fields that should change. */
export type ParameterizedPlayerOptions<
  T extends object,
  Inputs extends object = T,
> = Omit<
  PlayerOptions<T>,
  "initialValues" | "presets" | "Controls" | "onChange"
> & {
  /** Overrides applied to the Rust defaults on mount and reset. */
  initialValues?: ParameterOverrides<Inputs>;
  /** Each preset starts from the Rust defaults, independent of previous edits. */
  presets?: readonly Preset<ParameterOverrides<Inputs>>[];
  /** Only accepted overrides. Omitted fields keep following conditional defaults on reload. */
  onChange?: (overrides: ParameterOverrides<KnownInputs<T, Inputs>>) => void;
  /** Custom controls can reset individual fields to their Rust defaults with undefined. */
  Controls?: React.ComponentType<
    ControlsProps<ParameterDraft<T, Inputs>, ParameterOverrides<Inputs>>
  >;
};

/** Combined settings for the convenience form renderEditor(bridge, options). */
export type StudioOptions<T extends object> = PlayerOptions<T> &
  RendererOptions<T>;

type TransportOptions = Required<
  Pick<
    PlayerOptions<object>,
    "hideDock" | "loop" | "rewindStepInSeconds" | "volumeStepFrom0To100"
  >
>;

/** Resolved settings, kept for apps that configure the player from a bridge. */
export type EditorOptions = MediaOptions &
  TransportOptions & {
    dynamicImageSizeLimitBytes: number;
    theme?: PlayerOptions<object>["theme"];
  };

interface Studio {
  mount: HTMLElement;
  ui: "studio" | "none";
  embedded: boolean;
  title: string;
  logo: PlayerOptions<object>["logo"];
  options: TransportOptions;
  showPanel: boolean;
  presets: readonly string[];
  selectedPreset: () => number;
  selectPreset: (index: number) => void;
  reset: () => void;
  refresh: React.RefObject<(() => void) | null>;
  pauseOnError: React.RefObject<(() => void) | null>;
  refreshPanel: React.RefObject<(() => void) | null>;
  refreshFilmstrip: React.RefObject<(() => void) | null>;
  playback: React.RefObject<Playback | null>;
  video: VideoMeta;
  controller: VideoController;
  onError: (error: unknown) => void;
  thumbnail: (frame: number) => string | SVGSVGElement;
  controls: (transport: Playback) => React.ReactNode;
  render: ControlsProps<object>["render"];
}
export const StudioContext = React.createContext<Studio | null>(null);

export function playbackRate(value: number) {
  if (!Number.isFinite(value) || value <= 0)
    throw new RangeError("playbackRate must be positive and finite");
  return value;
}

export function volumePercent(value: number) {
  if (!Number.isFinite(value)) throw new RangeError("volume must be finite");
  return Math.max(0, Math.min(100, Math.round(value)));
}

export function useStudio() {
  const studio = React.useContext(StudioContext);
  if (!studio) throw new Error("Missing StudioContext");
  return studio;
}

export function useRefresh(
  refresh: (video: VideoMeta) => void,
  pauseOnError: () => void
) {
  const studio = useStudio();
  React.useLayoutEffect(() => {
    studio.refresh.current = () => refresh(studio.video);
    studio.pauseOnError.current = pauseOnError;
    return () => {
      studio.refresh.current = null;
      studio.pauseOnError.current = null;
    };
  }, [studio, refresh, pauseOnError]);
}
