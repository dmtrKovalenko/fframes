import {
  createRenderer,
  type ParameterizedController,
} from "@fframes/editor/renderer";

/** Inputs to the Rust HelloWorldArgs parser. The SDK handles serialization. */
export interface HelloWorldData {
  /** Displayed after "Hello " when no full greeting is supplied. */
  slug: string;
  /** Override the entire greeting, including its prefix. */
  greeting?: string;
  /** Heading size in pixels. */
  size: number;
  /** Heading and square colors in #rrggbb format. */
  accent: string;
  square: string;
  /** Side length in the video's original pixel coordinates. */
  "square-size": number;
  /** Include the frame number and timestamp. */
  "show-timecode": boolean;
}

/** Reuse one renderer for a player or any number of independent render jobs. */
export function createHelloWorldRenderer(bridge: ParameterizedController) {
  return createRenderer<HelloWorldData>(bridge);
}
