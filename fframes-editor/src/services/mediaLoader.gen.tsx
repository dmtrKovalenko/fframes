/* TypeScript file generated from mediaLoader.res by genType. */
/* eslint-disable import/first */


import type {AudioBuffer_t as WebAudio_AudioBuffer_t} from '../../src/bindings/WebAudio.gen';

import type {Js_Float32Array_t as ReScriptJs_Js_Float32Array_t} from './shims/Js.shim';

// tslint:disable-next-line:interface-over-type-literal
export type audioInfo = {
  readonly duration: number; 
  readonly sampleRate: number; 
  readonly audioData: WebAudio_AudioBuffer_t; 
  readonly fltpData: ReScriptJs_Js_Float32Array_t
};

// tslint:disable-next-line:interface-over-type-literal
export type imageInfo = {
  readonly src: string; 
  readonly width: number; 
  readonly height: number
};

// tslint:disable-next-line:interface-over-type-literal
export type fontInfo = {
  readonly name: string; 
  readonly style: string; 
  readonly weight: number; 
  readonly unicodeRange: string
};

// tslint:disable-next-line:interface-over-type-literal
export type processedMedia = 
    { tag: "Font"; value: fontInfo }
  | { tag: "Error"; value: string }
  | { tag: "Subtitles"; value: number }
  | { tag: "Lottie"; value: number }
  | { tag: "Image"; value: imageInfo }
  | { tag: "Audio"; value: audioInfo };
