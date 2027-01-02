// node scripts/test-skill.mjs [installed skill directory]
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const skill = process.argv[2] ?? join(root, "skills/fframes-video");
// The generator adds projects inside an engine checkout to its Cargo.toml.
const temp = realpathSync(tmpdir());
for (let dir = temp; dir !== dirname(dir); dir = dirname(dir)) {
  if (existsSync(join(dir, "fframes/Cargo.toml"))) {
    throw new Error("Set TMPDIR outside the fframes workspace");
  }
}

const work = mkdtempSync(join(temp, "fframes skill "));
const project = join(work, "demo");
function frames() {
  const json = execFileSync(
    "cargo",
    ["run", "--release", "--", "frame", "start,0.5s,1s,1.5s", "--json"],
    { cwd: project }
  );
  return JSON.parse(json).map(frame => readFileSync(join(project, frame.path)));
}

try {
  execFileSync(
    "cargo",
    [
      "run",
      "--locked",
      "-p",
      "cargo-fframes",
      "--",
      "new",
      "demo",
      "--yes",
      "--dir",
      project,
      "--fframes-path",
      root,
      "--backend",
      "cpu",
    ],
    { cwd: root }
  );
  copyFileSync(join(root, "Cargo.lock"), join(project, "Cargo.lock"));
  const before = frames();

  const guide = readFileSync(join(skill, "references/cpu-workflow.md"), "utf8");
  const child = guide.match(/```rust\r?\n([\s\S]*?)\r?\n```/)?.[1];
  assert.ok(child, "Missing Rust example in cpu-workflow.md");
  copyFileSync(join(skill, "assets/cue.rs"), join(project, "src/cue.rs"));
  const lib = join(project, "src/lib.rs");
  const source = readFileSync(lib, "utf8");
  writeFileSync(
    lib,
    source.replace("</svg>", () => child + "</svg>") + "\nmod cue;\n"
  );

  // The cue starts at 0.25 s and lasts one second.
  assert.deepEqual(
    frames().map((png, i) => !png.equals(before[i])),
    [false, true, true, false]
  );
} finally {
  rmSync(work, { recursive: true, force: true });
}
