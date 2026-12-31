/* TypeScript file generated from EditorContext.res by genType. */
/* eslint-disable import/first */


// @ts-ignore: Implicit any on import
import * as Curry__Es6Import from 'rescript/lib/es6/curry.js';
const Curry: any = Curry__Es6Import;

// @ts-ignore: Implicit any on import
import * as EditorContextBS__Es6Import from './EditorContext.bs';
const EditorContextBS: any = EditorContextBS__Es6Import;

import type {Js_Error_t as ReScriptJs_Js_Error_t} from './shims/Js.shim';

import type {options as WasmController_options} from './WasmController.gen';

import type {processedMedia as MediaLoader_processedMedia} from '../src/services/mediaLoader.gen';

import type {videoMeta as WasmController_videoMeta} from './WasmController.gen';

export const EditorContext: (_1:{
  readonly renderFrame: ((_1:number, _2:boolean) => string);
  readonly videoMeta: WasmController_videoMeta; 
  readonly options: WasmController_options; 
  readonly entries: Array<[string, MediaLoader_processedMedia]>;
  readonly notify: ((_1:string, _2:number) => void);
  readonly onError: ((_1:ReScriptJs_Js_Error_t) => void);
  readonly children: JSX.Element
}) => JSX.Element = function (Arg1: any) {
  const result = Curry._7(EditorContextBS.makeEditorContextComponent, Arg1.renderFrame, Arg1.videoMeta, Arg1.options, Arg1.entries.map(function _element(ArrayItem: any) { return [ArrayItem[0], ArrayItem[1].tag==="Font"
    ? {TAG: 0, _0:ArrayItem[1].value} as any
    : ArrayItem[1].tag==="Error"
    ? {TAG: 1, _0:ArrayItem[1].value} as any
    : ArrayItem[1].tag==="Subtitles"
    ? {TAG: 2, _0:ArrayItem[1].value} as any
    : ArrayItem[1].tag==="Lottie"
    ? {TAG: 3, _0:ArrayItem[1].value} as any
    : ArrayItem[1].tag==="Image"
    ? {TAG: 4, _0:ArrayItem[1].value} as any
    : {TAG: 5, _0:ArrayItem[1].value} as any]}), Arg1.notify, Arg1.onError, Arg1.children);
  return result
};
