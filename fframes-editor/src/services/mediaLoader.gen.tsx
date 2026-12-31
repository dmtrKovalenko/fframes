/* TypeScript file generated from mediaLoader.res by genType. */
/* eslint-disable import/first */


import type {AudioBuffer_t as WebAudio_AudioBuffer_t} from '../../src/bindings/WebAudio.gen';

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
  readonly weight: number
};

// tslint:disable-next-line:interface-over-type-literal
export type processedMedia = 
    { tag: "Font"; value: fontInfo }
  | { tag: "Error"; value: string }
  | { tag: "Subtitles"; value: number }
  | { tag: "Lottie"; value: number }
  | { tag: "Image"; value: imageInfo }
  | { tag: "Audio"; value: WebAudio_AudioBuffer_t };
