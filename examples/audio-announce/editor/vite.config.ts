import { execFileSync } from "node:child_process";
import { existsSync, statSync } from "node:fs";
import reactRefresh from "@vitejs/plugin-react";
import { defineConfig } from "vite";

// Browsers need VP9 with alpha for the ProRes overlay. Cache it outside Git.
const source = "../dynamic_media/transparent.mov";
const overlay = "out-transparent.webm";
if (
  !existsSync(overlay) ||
  statSync(overlay).mtimeMs < statSync(source).mtimeMs
) {
  execFileSync("ffmpeg", [
    "-v",
    "error",
    "-y",
    "-i",
    source,
    "-an",
    "-c:v",
    "libvpx-vp9",
    "-pix_fmt",
    "yuva420p",
    "-b:v",
    "0",
    "-crf",
    "22",
    "-row-mt",
    "1",
    overlay,
  ]);
}

export default defineConfig({
  assetsInclude: ["./media/*", "fframes-editor/*.wasm"],
  server: {
    fs: {
      strict: false,
    },
  },
  optimizeDeps: {
    entries: ["./main.tsx"],
  },
  plugins: [reactRefresh()],
});
