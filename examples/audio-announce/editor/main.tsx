import { loadRenderer, renderEditor } from "@fframes/editor";
import transparent from "./out-transparent.webm?url";
import "@fframes/editor/dist/fframes-editor.css";

loadRenderer(import("./editor-bridge/pkg"), {
  dynamicMediaFolder: {
    ...import.meta.glob<string>("../dynamic_media/*.{mp4,png,vtt}", {
      query: "url",
      import: "default",
      eager: true,
    }),
    // Keep the Rust media key and serve the transparent VP9 proxy in browsers.
    "transparent.mov": transparent,
  },
}).then(renderer => renderEditor(renderer));
