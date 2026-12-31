// @ts-check
/// <reference types="node" />
import esbuild from "esbuild";
import postcss from "postcss";
import { readFile } from "node:fs/promises";
const release = process.argv.some(arg => arg.includes("-r"));

let ctx = await esbuild.context({
  entryPoints: [
    "./src/fframes-editor.tsx",
    "./src/renderer.ts",
    { in: "./tw.css", out: "fframes-editor" },
  ],
  outdir: "dist",
  bundle: true,
  splitting: true,
  chunkNames: "fframes-runtime",
  treeShaking: true,
  format: "esm",
  plugins: [
    {
      name: "editor-styles",
      setup(build) {
        build.onLoad({ filter: /[\\/]tw\.css$/ }, async ({ path }) => {
          const css = postcss.parse(await readFile(path, "utf8"));
          // Tailwind 3 in the host application rejects its own layer names here.
          css.walkAtRules("layer", layer => {
            layer.params = postcss.list
              .comma(layer.params)
              .map(name => "ff-" + name)
              .join(", ");
          });
          // The design tokens bring the styles and web fonts of a formula renderer.
          css.walkAtRules("font-face", rule => {
            if (/katex/i.test(rule.toString())) rule.remove();
          });
          css.walkRules(/\.katex/, rule => {
            if (rule.selectors.every(name => name.includes(".katex")))
              rule.remove();
          });
          // Scope the reset and utilities at build time. Nested rules inherit
          // their parent's scope and keyframe offsets are not selectors.
          css.walkRules(rule => {
            for (let parent = rule.parent; parent; parent = parent.parent) {
              if (
                parent.type === "rule" ||
                (parent.type === "atrule" && parent.name === "keyframes")
              )
                return;
            }
            rule.selectors = rule.selectors.map(selector =>
              /:(root|host)\b/.test(selector)
                ? selector.replace(/:(root|host)\b/g, ".ff-mount")
                : ":where(.ff-mount) " + selector
            );
          });
          return {
            loader: "css",
            contents: `body:has(> #root > .ff-mount > .ff-studio[data-embedded=false]) { margin: 0; }
              ${css}`,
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
