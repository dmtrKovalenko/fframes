# fframes.studio

Cloudflare serves the [landing page](../landing/) and HLS files as static assets.
The Worker handles byte ranges for MP4 files in the root of the site.

## Update a film

From the repository root, encode the master with FFmpeg and ffprobe.

```sh
scripts/landing-video.sh /path/to/master.mp4 arm
npm run build:landing
```

The encoder replaces the named film's adaptive HLS stream (up to 1080p) and
its faststart MP4 (up to 720p, H.264 High Profile at Level 4.1).
Only one encode per film can run in a checkout. If a killed process leaves
`target/landing-video/<name>` behind, confirm the encode has stopped before clearing it.

For a new film, set the poster link's `href` to the MP4 and `data-stream`
to the HLS master playlist in [index.html](../landing/index.html).
Set `data-times` to six increasing times in seconds and `data-chapters` to six
single-word names. Separate entries with spaces. Match the silent hover preview
to those shots. Use `data-tab-shot` (0 to 5) for the tab thumbnail and
`data-tab-short` for its label on phones.

All four rows of [the thumbnail sheet](../landing/strips.webp) are in use.
For a new film, follow Ripple in [studio.css](../landing/studio.css).
Make a separate sheet with six shots in one row, set `data-row="0"` and use the
sheet for both the filmstrip and the tab. To extend the shared sheet instead,
update its CSS background size and `shotPosition` in [showcase.js](../landing/showcase.js).

The gallery shots for After the Ray Trace also mark scenes in the floating player.
The first scene starts at frame zero even if its thumbnail comes later.
For Made of Motion, the scene starts in [player.js](../landing/player.js) follow
the [source edit](../examples/made-of-motion/src/lib.rs). If a cut changes, update its
frame count, scene boundaries and [timeline images](../landing/review/).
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
| `GitHub click` | Repository links, with `placement` set to `header`, `hero`, `star` or `footer`. A click does not confirm a GitHub star. |
| `Outbound click` | Other external links, including Docs and Sources. Includes `location`, `host` and `path`. |
| `Copy command` | A successful copy. The `command` is `prompt` (Agent), `skill` (skills.sh) or `cargo` (Rust). |
| `Film play` | Requested playback. Muted autoplay and hover previews are excluded. |
| `Intro unmuted` | First audible playback of Introducing fframes or Made of Motion. |
| `Intro finished` | Either of those two films reached the end. |
| `Film finished` | Another film reached the end. |
| `Film error` | Playback failed after trying the stream and MP4. |
| `Default film shown` | The visitor saw the randomly assigned showcase film. |
| `Default film watched` | That showcase film reached the end with at least 95% played. |

The Benchmark link opens `/fframes-vs-remotion/` on the same site. Use the page path in Plausible to measure visits to the comparison.

Film goals count once per film and player per page load. Filter by `film` and `from`
(`review` or `showcase`). Finishes include `playback` (`manual` or `autoplay`) and
`watched` (`95%+` or `partial`), based on the browser's played ranges.
Autoplay finishes, errors and both default film events are non-interactive.

[The Why](../landing/the-why/app.js) also tracks `Film progress` at 25%, 50% and 75% watched,
`Film replay`, `Scene play`, `Fact preview` and `Share`.

### Compare showcase films

The floating player starts with Made of Motion and records ordinary playback
events only. Select After the Ray Trace with the second tab or a
`?review=crane#review` link.

1. In the Plausible site settings for `fframes.studio`, open **Goals** and add two
   **Custom Event** goals named `Default film shown` and `Default film watched`.
   Keep their display names identical to the event names.
2. In [Custom properties](https://plausible.io/docs/custom-props/props-dashboard),
   add `variant`.
3. Select a fixed date range. Filter by each goal in turn, then open **Properties**,
   select `variant` and read **Visitors**. For each row, divide visitors who watched
   by visitors shown that same variant. Multiply by 100 for a percentage.
   [Plausible's CR column](https://plausible.io/docs/ab-testing) uses all site visitors.

For a table of counts and rates, set `PLAUSIBLE_API_KEY` in your local environment
to a [read-only Stats API key](https://plausible.io/docs/stats-api). Run
`node landing-worker/film-report.mjs` for the last 30 days or pass a start and
end date in `YYYY-MM-DD` format. No key is needed in Cloudflare or the browser.

| Film | Variant |
| --- | --- |
| fframes launch video | `showcase-v1/fframes-demo` |
| After the Ray Trace | `showcase-v1/after-the-rain` |
| Shader Mode | `showcase-v1/shader-mode` |
| Arm 3D | `showcase-v1/arm` |
| Ripple (Koi) | `showcase-v1/ripple` |

The showcase draws one film with equal odds and saves its name in local storage.
The tabs keep their order. Links to a specific showcase film bypass the test.
Selecting another showcase film ends the test for this page view. If storage
is blocked, the launch video is selected without tracking a variant.
Bump the showcase experiment version in
[film-goals.js](../landing/film-goals.js) when changing its lineup or cuts.
Set `experiment` to `null` to restore the first tab as the default.

An exposure requires a visible tab and at least 45% of the player in view, or an
explicit play request. Only the assigned film can convert. Playback must cover the
opening, at least 95% of distinct film time and the final half-second, then reach
the end in a visible tab. Skipped time and repeat loops add no extra credit.
The homepage queues events locally on preview hosts.

The showcase requires a click. Shorter clips have an advantage. Playback cannot
confirm attention. Use the counts alongside the rates before choosing a default.

Two tabs opened on a first visit can draw different films before either saves
its choice. Clearing site data also allows a new draw. The same visitor can
then appear in two rows. Compare rates per row and avoid adding
visitor counts across variants.
