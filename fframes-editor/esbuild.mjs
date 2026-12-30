// @ts-check
/// <reference types="node" />
import esbuild from "esbuild";
import { readFile } from "node:fs/promises";
const release = process.argv.some(arg => arg.includes("-r"));

let ctx = await esbuild.context({
  entryPoints: [
    "./src/fframes-editor.tsx",
    "./src/player.tsx",
    "./src/renderer.ts",
    { in: "./tw.css", out: "fframes-editor" },
  ],
  outdir: "dist",
  bundle: true,
  splitting: true,
  chunkNames: "fframes-runtime-[hash]",
  treeShaking: true,
  format: "esm",
  plugins: [
    {
      name: "editor-styles",
      setup(build) {
        // Keep Tailwind's reset, tokens and utility classes inside the editor.
        // Radix mounts tooltip content in a portal outside of the root.
        build.onLoad({ filter: /\/tw\.css$/ }, async ({ path }) => {
          // Tailwind 3 in the host application rejects its own layer names here.
          const css = (await readFile(path, "utf8")).replace(
            /@layer [^{;]+/g,
            rule => rule.replace(/[\w-]+(?=\s*(,|$))/g, "ff-$&")
          );
          return {
            loader: "css",
            contents: `body:has(> #root > .ff-mount > .ff-studio[data-embedded=false]) { margin: 0; }
              @scope (:has(> .ff-studio), :has(> .ff-tooltip)) {
                ${css.replaceAll(":root", ":scope")}
              }`,
          };
        });
      },
    },
  ],
  target: ["es2020"],
  external: [
    "*?url",
    "react",
    "react-dom",
    "react-dom/*",
    "html-react-parser",
    "mediabunny",
  ],
  minify: release,
  define: {
    "process.env.NODE_ENV": JSON.stringify(
      release ? "production" : "development"
    ),
  },
  loader: {
    ".ttf": "file",
    ".woff2": "file",
    ".svg": "base64",
  },
});

// The optional shader adapter has no runtime dependency on the player.
const skia = await esbuild.context({
  entryPoints: ["./src/skia.ts"],
  outdir: "dist",
  target: "es2020",
  format: "esm",
  minify: release,
});

for (const build of [ctx, skia]) {
  if (process.argv.includes("--watch")) {
    await build.watch();
  } else {
    await build.rebuild();
    await build.dispose();
  }
}
