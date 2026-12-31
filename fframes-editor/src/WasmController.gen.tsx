/* TypeScript file generated from WasmController.res by genType. */
/* eslint-disable import/first */


import type {Js_Nullable_t as ReScriptJs_Js_Nullable_t} from './shims/Js.shim';

// tslint:disable-next-line:interface-over-type-literal
export type namedRange = {
  readonly name: string; 
  readonly start: number; 
  readonly end: number
};

// tslint:disable-next-line:interface-over-type-literal
export type options = {
  readonly loop: boolean; 
  readonly embedded: boolean;
  readonly playbackRate: number;
  readonly volume?: number;
  readonly muted: boolean;
  readonly rewindStepInSeconds: number; 
  readonly theme?: 
    "dark"
  | "light"
  | "system"
};

// tslint:disable-next-line:interface-over-type-literal
export type videoMeta = {
  readonly name: string; 
  readonly width: number; 
  readonly height: number; 
  readonly fps: number; 
  readonly durationInFrames: number; 
  readonly hasAudio: boolean; 
  readonly audioMap: ReScriptJs_Js_Nullable_t<namedRange[]>
};
