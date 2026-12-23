// Static Assets ignores Range. The Workers Cache API can stream a byte
// range from a cached full response, so a filmstrip click can seek into
// an MP4 without downloading it first. Scope the cache to this asset revision.
async function movieResponse(request, assets) {
  const asset = await assets.fetch(request);
  const range = request.headers.get("Range");
  const etag = asset.headers.get("ETag");
  const validator = request.headers.get("If-Range");
  if (
    asset.status !== 200 ||
    !range ||
    !etag ||
    (validator && validator !== etag)
  )
    return asset;

  const key = new URL(request.url);
  key.search = "?film=" + encodeURIComponent(etag);
  const shot = new Request(key, { headers: { Range: range } });
  try {
    const cache = caches.default;
    let part = await cache.match(shot);
    if (!part) {
      const film = new Response(asset.body, asset);
      film.headers.set("Cache-Control", "public, max-age=86400");
      await cache.put(key.href, film);
      part = await cache.match(shot);
    }
    if (part?.status === 206 || part?.status === 416) {
      const response = new Response(part.body, part);
      response.headers.set("Accept-Ranges", "bytes");
      response.headers.set(
        "Cache-Control",
        "public, max-age=0, must-revalidate"
      );
      return response;
    }
  } catch {
    // The page can still play and seek a buffered MP4 without an edge cache.
  }
  return asset.bodyUsed ? assets.fetch(request) : asset;
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    // Paths that match no asset reach the Worker too; leave their 404 to the assets.
    const isPage = url.pathname === "/" || url.pathname === "/index.html";
    if (request.method === "GET" && url.pathname.endsWith(".mp4")) {
      return movieResponse(request, env.ASSETS);
    }
    if (!isPage || (request.method !== "GET" && request.method !== "HEAD")) {
      return env.ASSETS.fetch(request);
    }

    const page = await env.ASSETS.fetch(request);
    if (!page.ok || url.searchParams.get("review") !== "crane") return page;

    // A shared player link opens directly on the crane's first frame.
    const response = new Response(page.body, page);
    response.headers.append(
      "Link",
      "</review/crane-first.webp>; rel=preload; as=image; fetchpriority=high"
    );
    return response;
  },
};
