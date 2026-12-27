// Renders scene.js in headless Chromium and pipes the frames to the ffmpeg command.
//   node render.mjs [-o out.mp4] [--workers 3] [--range 0..12] [--screenshot] [--frames 1,5.5 dir]
// --screenshot captures with page.screenshot(), the way most tutorials do it.
import { spawn } from "node:child_process";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { dirname, extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const { chromium } = createRequire(import.meta.url)("playwright");
const here = dirname(fileURLToPath(import.meta.url));
const FPS = 60;
const SECONDS = 12;
const WIDTH = 1920;
const HEIGHT = 1080;

const args = process.argv.slice(2);
const option = (name, fallback) =>
  args.includes(name) ? args[args.indexOf(name) + 1] : fallback;
const output = option("-o", "out.mp4");
const workers = Number(option("--workers", 3));
const screenshot = args.includes("--screenshot");
const [from, to] = option("--range", `0..${SECONDS}`).split("..").map(Number);

const types = { ".html": "text/html", ".js": "text/javascript" };
const waiting = new Map();
const server = createServer(async (req, res) => {
  if (req.method === "POST") {
    // raw RGBA of one frame
    const parts = [];
    for await (const part of req) parts.push(part);
    res.end();
    waiting.get(req.url)(Buffer.concat(parts));
    waiting.delete(req.url);
    return;
  }
  const name = req.url.split("?")[0].slice(1) || "index.html";
  if (!["index.html", "scene.js", "animate.js"].includes(name)) {
    res.writeHead(404).end();
    return;
  }
  res.setHeader("Content-Type", types[extname(name)]);
  res.end(await readFile(join(here, name)));
});
await new Promise(done => server.listen(0, "127.0.0.1", done));
const url = `http://127.0.0.1:${server.address().port}/`;

const browser = await chromium.launch();
const pages = await Promise.all(
  Array.from({ length: args.includes("--frames") ? 1 : workers }, async () => {
    // a context each, so that every page has its own renderer process
    const context = await browser.newContext({
      viewport: { width: WIDTH, height: HEIGHT },
    });
    const page = await context.newPage();
    page.on("pageerror", e => {
      console.error(e);
      process.exit(1);
    });
    await page.goto(url);
    await page.waitForFunction(() => window.ready);
    return page;
  })
);

const pixels = async (page, index) => {
  if (screenshot) {
    await page.evaluate(([i, fps]) => window.renderFrame(i, fps), [index, FPS]);
    return page.screenshot({ type: "png" });
  }
  const received = new Promise(done => waiting.set(`/frame/${index}`, done));
  await page.evaluate(
    async ([i, fps, w, h]) => {
      window.renderFrame(i, fps);
      const ctx = document.getElementById("c").getContext("2d");
      await fetch(`/frame/${i}`, {
        method: "POST",
        body: ctx.getImageData(0, 0, w, h).data,
      });
    },
    [index, FPS, WIDTH, HEIGHT]
  );
  return received;
};

if (args.includes("--frames")) {
  const i = args.indexOf("--frames");
  await mkdir(args[i + 2], { recursive: true });
  for (const second of args[i + 1].split(",")) {
    await pages[0].evaluate(
      ([f, fps]) => window.renderFrame(f, fps),
      [Math.round(second * FPS), FPS]
    );
    await writeFile(
      join(args[i + 2], `${second}s.png`),
      await pages[0].screenshot()
    );
  }
} else {
  // Sounds: the same files, times and gains as `fn audio` of the fframes version.
  const media = name => ["-i", join(here, "../media", `${name}.flac`)];
  const mix = [
    `[1]volume=-3dB,afade=out:st=${SECONDS - 0.6}:d=0.6[music]`,
    "[2]volume=-9dB,adelay=5500:all=1[bell]",
    "[3]volume=-9dB,pan=stereo|c0=0.6*c0|c1=c1,adelay=6500:all=1[splash]",
    "[4]volume=-6dB,adelay=8500:all=1[gulp]",
    "[5]volume=-8dB,adelay=9400:all=1[whoosh]",
    "[music][bell][splash][gulp][whoosh]amix=inputs=5:normalize=0:duration=first," +
      `alimiter=limit=0.89:level=0,atrim=${from}:${to},asetpts=PTS-STARTPTS[audio]`,
  ].join(";");
  const input = screenshot
    ? ["-f", "image2pipe", "-c:v", "png", "-framerate", FPS]
    : [
        "-f",
        "rawvideo",
        "-pix_fmt",
        "rgba",
        "-s",
        `${WIDTH}x${HEIGHT}`,
        "-r",
        FPS,
      ];
  const ffmpeg = spawn(
    "ffmpeg",
    // prettier-ignore
    ["-y", "-v", "error", ...input, "-i", "-",
      ...["music", "bell", "splash", "gulp", "whoosh"].flatMap(media),
      "-filter_complex", `[0]scale=out_color_matrix=bt709:out_range=tv,format=yuv420p[video];${mix}`,
      "-map", "[video]", "-map", "[audio]",
      "-c:v", "libx264", "-crf", 18, "-preset", "medium",
      "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
      "-c:a", "aac", "-b:a", "192k", "-ar", 48000, "-movflags", "+faststart", output],
    { stdio: ["pipe", "inherit", "inherit"] }
  );
  const closed = new Promise(done => ffmpeg.on("close", done));
  const first = Math.round(from * FPS);
  const total = Math.round(to * FPS);
  // Workers take the next frame; the writer puts them back in order. `ready` is bounded.
  const ready = new Map();
  let next = first;
  let written = first;
  let wake = [];
  const changed = () => new Promise(done => wake.push(done));
  const notify = () => wake.splice(0).forEach(done => done());
  const work = async page => {
    while (next < total) {
      const index = next++;
      while (index >= written + workers * 3) await changed();
      ready.set(index, await pixels(page, index));
      notify();
    }
  };
  const write = async () => {
    while (written < total) {
      while (!ready.has(written)) await changed();
      const data = ready.get(written);
      ready.delete(written);
      if (!ffmpeg.stdin.write(data))
        await new Promise(done => ffmpeg.stdin.once("drain", done));
      written++;
      notify();
    }
    ffmpeg.stdin.end();
  };
  await Promise.all([write(), ...pages.map(work)]);
  if ((await closed) !== 0) process.exitCode = 1;
}
await browser.close();
server.close();
