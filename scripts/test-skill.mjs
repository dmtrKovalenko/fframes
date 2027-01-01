// node scripts/test-skill.mjs [cpu|skia] [installed skill directory]
// Requires cargo-fframes and ffprobe. The Skia check needs a working platform backend.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  existsSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmSync,
  statSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const [backend = "cpu", skill = join(root, "skills/fframes-video")] =
  process.argv.slice(2);
assert.ok(["cpu", "skia"].includes(backend));
const cpu = backend === "cpu";
// The generator registers projects inside an engine checkout in its Cargo.toml.
const temp = realpathSync(tmpdir());
for (let dir = temp; ; dir = dirname(dir)) {
  if (
    existsSync(join(dir, "Cargo.toml")) &&
    existsSync(join(dir, "fframes/Cargo.toml"))
  ) {
    throw new Error("Set TMPDIR outside the fframes workspace");
  }
  if (dir === dirname(dir)) break;
}
const work = mkdtempSync(join(temp, "fframes skill "));
const project = join(work, "demo");
const run = (...args) =>
  execFileSync("cargo", ["run", "--release", "--", ...args], { cwd: project });
const frames = (dir, ...flags) =>
  JSON.parse(run("frame", "start,0.5s,1s,1.5s", "-o", dir, "--json", ...flags));

try {
  execFileSync(
    "cargo",
    [
      "fframes",
      "new",
      "demo",
      "--yes",
      "--fframes-path",
      root,
      "--fps",
      "12",
      ...(cpu ? ["--backend", "cpu", "--format", "portrait"] : []),
    ],
    { cwd: work }
  );
  const manifest = readFileSync(join(project, "Cargo.toml"), "utf8");
  assert.equal(/^fframes_skia_renderer\s*=/m.test(manifest), !cpu);
  assert.equal(/^fframes_native_player\s*=/m.test(manifest), !cpu);
  copyFileSync(join(root, "Cargo.lock"), join(project, "Cargo.lock"));
  const { width, height } = JSON.parse(run("timeline", "--json"));
  const before = frames("before");

  // Insert the documented child into the generated scene, keeping its title and media.
  const guide = readFileSync(join(skill, "references/cpu-workflow.md"), "utf8");
  const child = guide.match(/```rust\r?\n([\s\S]*?)\r?\n```/)?.[1];
  assert.ok(child, "Missing Rust example in cpu-workflow.md");
  const lib = join(project, "src/lib.rs");
  const source = readFileSync(lib, "utf8");
  assert.equal(source.split("</svg>").length, 2);
  copyFileSync(join(skill, "assets/cue.rs"), join(project, "src/cue.rs"));
  writeFileSync(
    lib,
    source.replace("</svg>", () => child + "</svg>") + "\nmod cue;\n"
  );

  run("inspect", "--all-frames", "--fail-on", "warning");
  const after = frames("after");
  const png = frame => readFileSync(join(project, frame.path));
  assert.deepEqual(
    after.map((f, i) => png(f).equals(png(before[i]))),
    [true, false, false, true]
  );
  const rings = frames("labels", "--ids").map(f =>
    f.elements.filter(e => e.id === "tap")
  );
  assert.deepEqual(
    rings.map(r => r.length),
    [0, 1, 1, 0]
  );
  assert.ok(rings[1][0].width < rings[2][0].width);
  for (const ring of rings.flat()) {
    assert.ok(Math.abs(ring.x + ring.width / 2 - width * 0.25) < 0.5);
    assert.ok(Math.abs(ring.y + ring.height / 2 - height * 0.3) < 0.5);
  }

  const proof = JSON.parse(
    run("strip", "-n", "8", "--width", "400", "-o", "proof.png", "--json")
  );
  assert.equal(proof.frames.length, 8);
  assert.ok(statSync(join(project, "proof.png")).size > 0);
  run("render", "0..2s", "--draft", "-o", "sample.mp4");
  const probe = execFileSync("ffprobe", [
    "-v",
    "error",
    "-count_frames",
    "-select_streams",
    "v:0",
    "-show_entries",
    "stream=width,height,avg_frame_rate,nb_read_frames",
    "-of",
    "json",
    join(project, "sample.mp4"),
  ]);
  const [video] = JSON.parse(probe).streams;
  assert.deepEqual([video.width, video.height], cpu ? [540, 960] : [960, 540]);
  assert.equal(video.avg_frame_rate, "12/1");
  assert.equal(video.nb_read_frames, "24");
} finally {
  rmSync(work, { recursive: true, force: true });
}
