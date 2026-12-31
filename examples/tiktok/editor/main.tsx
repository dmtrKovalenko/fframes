import { loadRenderer, renderEditor } from "@fframes/editor";
import "@fframes/editor/dist/fframes-editor.css";

loadRenderer(import("./editor-bridge/pkg")).then(renderer => renderEditor(renderer));
