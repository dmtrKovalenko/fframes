import { loadRenderer, renderEditor } from "@fframes/editor";
import "@fframes/editor/dist/fframes-editor.css";

loadRenderer(import("./editor-bridge/pkg"), {
  dynamicMediaFolder: import.meta.glob<string>("../dynamic_media/*", {
    query: "url",
    import: "default",
    eager: true,
  }),
}).then(renderer => renderEditor(renderer));
