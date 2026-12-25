// Run `node landing-worker/check-preview.mjs [port]` while `wrangler dev` is
// serving this checkout. Exercise shared links and the Cache API on workerd.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { media, movies } from "./check-assets.mjs";

const base = `http://127.0.0.1:${Number(process.argv[2] ?? 8787)}/`;
const get = (path, headers) => fetch(new URL(path, base), { headers });

// Film links and old intro cookies all receive the same static page.
const response = await get("?review=crane&film=arm&intro=b", {
  Cookie: "intro=b",
});
assert.equal(response.status, 200);
assert.equal(response.headers.get("set-cookie"), null);
const html = await response.text();
assert.equal(
  html,
  await readFile(new URL("../landing/index.html", import.meta.url), "utf8")
);
assert.doesNotMatch(html, /(?:data|event)-intro=/);
const repository = 'href="https://github.com/dmtrKovalenko/fframes"';
const header = html.match(/<header[\s\S]*?<\/header>/)?.[0];
const footer = html.match(/<footer[\s\S]*?<\/footer>/)?.[0];
assert.ok(header?.includes('href="https://docs.rs/fframes"'));
assert.ok(header.includes(repository));
assert.ok(footer?.includes(`${repository}>GitHub</a>`));
assert.ok(
  html.includes('href="https://docs.rs/fframes/latest/fframes/#minimal-video"')
);
const benchmark = "/fframes-vs-remotion/";
assert.ok(html.includes(`href="${benchmark}"`));
const comparison = await (await get(benchmark)).text();
assert.ok(
  comparison.includes(
    'href="https://github.com/dmtrKovalenko/fframes/tree/main/render-bench/vs-remotion"'
  )
);
const dataset = JSON.parse(
  comparison.match(
    /<script type="application\/ld\+json">([\s\S]*?)<\/script>/
  )[1]
);
assert.equal(dataset["@type"], "Dataset");
assert.equal(dataset.url, `https://fframes.studio${benchmark}`);
const csv = new URL(dataset.distribution.contentUrl);
assert.equal(csv.href, `${dataset.url}m4-max.csv`);
assert.ok(comparison.includes('href="m4-max.csv"'));
const download = await get(csv.pathname);
assert.equal(download.status, 200);
assert.equal((await download.text()).trim().split("\n").length, 5);

// The cover must still move before the timeline script has loaded.
const art = await get("echo.svg");
assert.match(art.headers.get("content-type"), /image\/svg\+xml/);
assert.match(
  await art.text(),
  /<animateTransform[^>]*repeatCount="indefinite"/
);
assert.equal((await get("why.mp4")).status, 404);
assert.equal((await get("benchmark-fable.mp4")).status, 404);

// The sitemap, canonical URLs and social cards should all resolve without
// a redirect. Cloudflare gives directories and HTML files different routes.
const sitemap = await (await get("sitemap.xml")).text();
const urls = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map(m => m[1]);
assert.ok(urls.includes("https://fframes.studio/"));
assert.ok(urls.includes(dataset.url));
for (const url of urls) {
  const page = await get(new URL(url).pathname);
  assert.equal(page.status, 200, url);
  assert.ok(!page.redirected, url);
  const html = await page.text();
  assert.equal(html.match(/rel="canonical"\s+href="([^"]+)"/)?.[1], url);
  assert.equal(html.match(/property="og:url"\s+content="([^"]+)"/)?.[1], url);
  const card = html.match(/property="og:image"\s+content="([^"]+)"/)[1];
  const image = await get(new URL(card).pathname);
  assert.equal(image.status, 200, card);
  assert.match(image.headers.get("content-type"), /^image\//);
  await image.body.cancel();
}

// The CDN serves each playlist, initialization file and segment directly.
for (const name of media) {
  const response = await get(name);
  assert.equal(response.status, 200, name);
  assert.equal(response.redirected, false, name);
  const type = name.endsWith(".m3u8")
    ? "application/vnd.apple.mpegurl"
    : "video/mp4";
  assert.equal(response.headers.get("content-type")?.split(";")[0], type, name);
  const bytes = Buffer.from(await response.arrayBuffer());
  assert.ok(
    bytes.equals(
      await readFile(new URL(`../landing/${name}`, import.meta.url))
    ),
    name
  );
}

// Compare the actual bytes, including a seek near EOF and a suffix request.
for (const name of movies) {
  const asset = await readFile(new URL(`../landing/${name}`, import.meta.url));
  const size = asset.length;
  const head = await fetch(new URL(name, base), { method: "HEAD" });
  const tag = head.headers.get("etag");
  assert.ok(tag, name);
  for (const [range, start, end] of [
    ["0-1", 0, 1],
    [`${size - 8192}-`, size - 8192, size - 1],
    ["-1024", size - 1024, size - 1],
  ]) {
    const shot = await get(name, { Range: "bytes=" + range, "If-Range": tag });
    assert.equal(shot.status, 206, name);
    assert.equal(
      shot.headers.get("content-range"),
      `bytes ${start}-${end}/${size}`
    );
    const bytes = Buffer.from(await shot.arrayBuffer());
    assert.ok(bytes.equals(asset.subarray(start, end + 1)), `${name} ${range}`);
  }
  const outside = await get(name, { Range: `bytes=${size}-` });
  assert.equal(outside.status, 416, name);
  await outside.body?.cancel();
  const stale = await get(name, { Range: "bytes=0-1", "If-Range": '"old"' });
  assert.equal(stale.status, 200, name);
  await stale.body.cancel();
}
console.log(
  `Shared links, ${urls.length} canonical pages, ${media.size} streaming assets and ${movies.size} seekable MP4s passed.`
);
