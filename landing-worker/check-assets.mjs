// Run before every upload. No encoder or package install is needed on Cloudflare.
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { posix, sep } from "node:path";

const root = new URL("../landing/", import.meta.url);
const read = name => readFileSync(new URL(name, root), "utf8");
const ignored = new Set(read(".assetsignore").split(/\r?\n/));
const files = new Map();
const MiB = 1024 * 1024;
for (const path of readdirSync(root, { recursive: true })) {
  const name = path.split(sep).join("/");
  if (ignored.has(name)) continue;
  const file = statSync(new URL(name, root));
  if (!file.isFile()) continue;
  assert.ok(file.size <= 25 * MiB, `${name} exceeds Cloudflare's 25 MiB limit`);
  files.set(name, file.size);
}

export const movies = new Set();
export const media = new Set();
const masters = new Set();
for (const [link, stream] of read("index.html").matchAll(
  /<a\s[^>]*\bdata-stream="([^"]+)"[^>]*>/g
)) {
  const file = link.match(/href="([^"]+\.mp4)"/)?.[1];
  assert.ok(files.has(file), `Missing MP4 fallback for ${stream}`);
  assert.equal(stream, `hls/${posix.basename(file, ".mp4")}/master.m3u8`);
  movies.add(file);
  masters.add(stream);
}
assert.ok(movies.size, "No streaming films on the homepage");
assert.match(
  read("the-why/index.html"),
  /<source src="assets\/hls\/master\.m3u8"/
);
masters.add("the-why/assets/hls/master.m3u8");

function asset(name) {
  assert.ok(files.get(name), `Missing or empty HLS file: ${name}`);
  media.add(name);
  return name;
}
function playlist(name) {
  const body = read(asset(name)).trim();
  assert.ok(body.startsWith("#EXTM3U"), name);
  return body;
}

for (const name of masters) {
  const master = playlist(name);
  const levels = [
    ...master.matchAll(/^#EXT-X-STREAM-INF:.*?\r?\n([^\r\n]+)/gm),
  ];
  assert.ok(levels.length >= 2, `Expected adaptive qualities in ${name}`);
  let durations;
  for (const [variant, level] of levels) {
    assert.match(variant, /FRAME-RATE=[1-9]\d*(?:\.\d+)?/, name);
    const index = posix.join(posix.dirname(name), level);
    const body = playlist(index);
    const dir = posix.dirname(index);
    const init = body.match(/^#EXT-X-MAP:URI="([^"]+\.mp4)"/m);
    assert.ok(init && body.endsWith("#EXT-X-ENDLIST"), index);
    assert.ok(body.includes("#EXT-X-INDEPENDENT-SEGMENTS"), index);
    asset(posix.join(dir, init[1]));
    const times = [];
    for (const [, seconds, segment] of body.matchAll(
      /^#EXTINF:([\d.]+),\r?\n([^\r\n]+\.m4s)$/gm
    )) {
      asset(posix.join(dir, segment));
      assert.ok(+seconds > 0, index);
      times.push(+seconds);
    }
    assert.ok(
      times.length && times.length === body.split("#EXTINF:").length - 1,
      index
    );
    if (durations)
      assert.deepEqual(
        times,
        durations,
        `Segment boundaries differ in ${index}`
      );
    durations = times;
  }
}

for (const name of files.keys()) {
  if (media.has(name)) continue;
  assert.ok(!/\.(m3u8|m4s)$/.test(name), `Unreferenced stream file: ${name}`);
  if (!name.endsWith(".mp4")) continue;
  // Short hover previews are downloaded once, then scrubbed locally.
  assert.ok(
    movies.has(name) || name.startsWith("preview/"),
    `Missing stream for ${name}`
  );
  const mp4 = readFileSync(new URL(name, root));
  const moov = mp4.indexOf("moov");
  assert.ok(
    moov > 0 && moov < mp4.indexOf("mdat"),
    `Encode ${name} with faststart`
  );
}
const largest = Math.max(...files.values()) / MiB;
console.log(
  `${masters.size} adaptive films, ${movies.size} MP4 fallbacks. Largest asset: ${largest.toFixed(2)} MiB.`
);
