import { loadRenderer, renderEditor } from "@fframes/editor";
import "@fframes/editor/dist/fframes-editor.css";

loadRenderer(import("./editor-bridge/pkg"), {
  dynamicImageSizeLimitBytes: 1 * 1024 * 1024, // 1MB
  dynamicMediaFolder: import.meta.glob<string>(
    [
      "../media/*",
      "../../hello-world/media/DMSans-Medium.ttf",
      "../../marketing/media/FredokaOne-Regular.ttf",
    ],
    { query: "?url", import: "default", eager: true }
  ),
}).then(renderer => renderEditor(renderer));
