import * as React from "react";
import { mount } from "./mount";
import { Editor } from "./ui/Editor.gen";
import { ParameterControls } from "./ui/ParameterControls";
import type {
  EditorHandle,
  PlayerOptions,
  ParameterizedPlayerOptions,
  StudioOptions,
} from "./Studio.js";
import type {
  ParameterizedController,
  ParameterizedRenderer,
  ParameterValues,
  RendererOptions,
  VideoRenderer,
  WasmController,
  MediaOptions,
} from "./renderer.js";
import { legacyAudioDuration } from "./services/MediaResolvers";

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

/** @deprecated Only needed by bridges that request durations from JavaScript. */
export async function load_audio_wasm_callback(name: string): Promise<number> {
  return legacyAudioDuration(name);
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
  return mount(
    { element: <Editor />, Parameters: ParameterControls },
    source,
    settings
  );
}
