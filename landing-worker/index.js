// Static Assets ignores Range. The Workers Cache API can stream a byte
// range from a cached full response, so a filmstrip click can seek into
// an MP4 without downloading it first. Scope the cache to this asset revision.
async function movieResponse(request, { ASSETS: assets }) {
  const asset = await assets.fetch(request);
  const range = request.headers.get("Range");
  const etag = asset.headers.get("ETag");
  const validator = request.headers.get("If-Range");
  if (
    request.method !== "GET" ||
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

export default { fetch: movieResponse };
