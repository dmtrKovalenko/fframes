import type { VideoController, VideoModule } from "../renderer";
import type { Assets } from "./FrameRenderer";

// Separate bundles on the same page can import the same wasm-bindgen module,
// reuse a bridge or host, and register fonts in the same document. Coordinate
// those identities without keeping a project or its media alive.
function createRegistry() {
  return {
    started: new WeakMap<VideoModule["default"], Promise<unknown>>(),
    inUse: new WeakSet<VideoController>(),
    mountedHosts: new WeakSet<HTMLElement | ShadowRoot>(),
    mountedBridges: new WeakSet<VideoController>(),
    legacyQueue: Promise.resolve(),
    legacyAudio: undefined as Assets["audio"] | undefined,
    nextFamily: 0,
  };
}

const key = Symbol.for("@fframes/editor/projects/v1");
const scope = globalThis as { [key]?: ReturnType<typeof createRegistry> };
export const registry = (scope[key] ??= createRegistry());
