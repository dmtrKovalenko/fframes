import { loadRenderer, renderEditor } from "@fframes/editor";
import "@fframes/editor/dist/fframes-editor.css";

loadRenderer(import("./editor-bridge/pkg"), {
  dynamicImageSizeLimitBytes: 1024 * 1024 * 2,
  dynamicMediaFolder: import.meta.glob<string>([
    "../photos/*.{jpg,mp4}",
    "../media/*.ttf",
    "../media/revenge.mp3",
  ], {
    query: "url",
    import: "default",
    eager: true,
  }),
}).then(renderer => renderEditor(renderer));
