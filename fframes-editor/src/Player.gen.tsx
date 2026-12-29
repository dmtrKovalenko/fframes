/* TypeScript file generated from Player.res by genType. */
/* eslint-disable import/first */


import type {videoMeta as WasmController_videoMeta} from './WasmController.gen';

// tslint:disable-next-line:interface-over-type-literal
export type playState = "Playing" | "Paused";

// tslint:disable-next-line:interface-over-type-literal
export type state = {
  readonly videoMeta: WasmController_videoMeta;
  readonly frame: number; 
  readonly startPlayingFrame: number; 
  readonly playState: playState; 
  readonly looping: boolean;
  readonly playbackRate: number;
  readonly svg: string;
  readonly volume?: number; 
  readonly magnet?: number
};

// tslint:disable-next-line:interface-over-type-literal
export type action = 
    "Play"
  | "Pause"
  | "SetMagnet"
  | { tag: "Seek"; value: number }
  | { tag: "NewFrame"; value: number }
  | { tag: "Refresh"; value: WasmController_videoMeta }
  | { tag: "SetLoop"; value: boolean }
  | { tag: "SetRate"; value: number }
  | { tag: "SetMuted"; value: boolean }
  | { tag: "SetVolume"; value: number };
