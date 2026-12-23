// GitHub renders each README independently. Keep the gallery in the root README.
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { posix } from "node:path";

const root = new URL("../", import.meta.url);
const index = new URL("examples/README.md", root);
const readme = readFileSync(new URL("README.md", root), "utf8");
const sections = readme.split(/^## Examples\s*$/m);
const gallery = sections[1]?.split(/^## /m, 1)[0].trim();
if (sections.length !== 2 || !gallery) {
  throw new Error("Expected a single non-empty Examples section in README.md.");
}

function rebase(link, prefix, target) {
  if (/^(?:[a-z][a-z0-9+.-]*:|[#/])/i.test(target)) return link;
  if (!existsSync(new URL(target, root))) {
    throw new Error(`Missing gallery link in README.md: ${target}`);
  }
  return prefix + (posix.relative("examples", target) || ".");
}

const body = gallery
  .replace(/^#(##+ )/gm, "$1")
  .replace(/(\]\(|\b(?:src|href)=")([^)\s"]+)/g, rebase);
const markdown =
  `<!-- Generated from the Examples section in ../README.md by scripts/build-examples-index.mjs. -->

# Examples

${body}
`.replaceAll("\r\n", "\n");

if (process.argv.includes("--check")) {
  if (
    !existsSync(index) ||
    readFileSync(index, "utf8").replaceAll("\r\n", "\n") !== markdown
  ) {
    console.error(
      "Run node scripts/build-examples-index.mjs to update examples/README.md."
    );
    process.exitCode = 1;
  }
} else {
  writeFileSync(index, markdown);
}
