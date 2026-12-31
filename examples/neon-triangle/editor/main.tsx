import { loadRenderer, renderEditor } from "@fframes/editor";
import { skiaShaders } from "@fframes/editor/skia";
import "@fframes/editor/dist/fframes-editor.css";
import CanvasKitInit from "canvaskit-wasm";
import wasmUrl from "canvaskit-wasm/bin/canvaskit.wasm?url";

const kit = await CanvasKitInit({ locateFile: () => wasmUrl });
const renderer = await loadRenderer(import("./editor-bridge/pkg"), {
  shaders: skiaShaders(kit),
});
renderEditor(renderer, { title: "Neon Triangle" });
