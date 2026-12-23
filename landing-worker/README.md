# fframes.studio

Cloudflare serves the [landing page](../landing/) and HLS files as static assets.
The Worker adds a poster preload to shared crane links and handles byte ranges on MP4 downloads.

## Update a film

From the repository root, encode the master with FFmpeg and ffprobe.

```sh
scripts/landing-video.sh /path/to/master.mp4 arm
npm run build:landing
```

The encoder replaces the named film's HLS renditions and faststart MP4. For a new film,
set the poster link's `href` and `data-stream` in [index.html](../landing/index.html).
Add its MP4 to `run_worker_first` in [wrangler.jsonc](../wrangler.jsonc).
Keep the gallery shots and silent hover preview in sync with the cut.
[The Why](../landing/the-why/README.txt) has its own watch page and encoder.

The build checks the [25 MiB limit](https://developers.cloudflare.com/workers/platform/limits/#static-assets)
on individual files, playlist references, segment boundaries and progressive playback.
Run `npx wrangler dev --local` and then `node landing-worker/check-preview.mjs` in another terminal
to check the page URLs, streaming media types, file contents and MP4 seeks.

## Plausible goals

Use the [exact event names](https://plausible.io/docs/custom-event-goals) in Plausible.
These are the homepage events.

| Event | What it counts |
| --- | --- |
| `GitHub click` | Repository links, with `placement` set to `header`, `hero` or `star`. A click does not confirm a GitHub star. |
| `Outbound click` | Other external links, including Docs, Sources and Benchmark. Includes `location`, `host` and `path`. |
| `Copy command` | A successful clipboard write. The `command` is `skill` or `cargo`. |
| `Film play` | Requested playback. Muted autoplay and hover previews are excluded. |
| `Intro unmuted` | First audible playback of Introducing fframes or Made of Motion. |
| `Intro finished` | Either of those two films reached the end. |
| `Film finished` | Another film reached the end. |
| `Film error` | Playback failed after trying the stream and MP4. |

Film goals count once per film and player per page load. Filter by `film` and `from`
(`review` or `showcase`). Finishes include `playback` (`manual` or `autoplay`) and
`watched` (`95%+` or `partial`), based on the browser's played ranges.
Autoplay finishes and errors are non-interactive. There is no intro experiment or visitor assignment.

[The Why](../landing/the-why/app.js) also tracks `Film progress` at 25%, 50% and 75% watched,
`Film replay`, `Scene play`, `Fact preview` and `Share`.
