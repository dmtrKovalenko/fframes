/* TypeScript file generated from Dock.res by genType. */
/* eslint-disable import/first */


import * as React from 'react';

// @ts-ignore: Implicit any on import
import * as DockBS__Es6Import from './Dock.bs';
const DockBS: any = DockBS__Es6Import;

// tslint:disable-next-line:interface-over-type-literal
export type Props = {
  readonly branded: boolean;
  readonly expanded: boolean;
  readonly fullscreen: boolean;
  readonly jump: (_1:number) => void;
  readonly toggleFullscreen: () => void;
  readonly togglePlayback: () => void;
  readonly toggleProject: () => void;
  readonly tools: JSX.Element
};

export const Dock: React.ComponentType<{
  readonly branded: boolean;
  readonly expanded: boolean;
  readonly fullscreen: boolean;
  readonly jump: (_1:number) => void;
  readonly toggleFullscreen: () => void;
  readonly togglePlayback: () => void;
  readonly toggleProject: () => void;
  readonly tools: JSX.Element
}> = DockBS.make;
