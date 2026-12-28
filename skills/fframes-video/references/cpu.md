# CPU renderer

## Pixels

Draw with SVG shapes first. Compute pixels only for what shapes cannot show, such as noise,
liquid or ray-marched surfaces. Then use the helpers from the starter's `kit.rs`:

- `rgba_layer(key, w, h, &bytes, x, y)` draws row-major RGBA8, four bytes per pixel, at its
  own size. The key must be unique for each changing image, for example `format!("fire-{i}")`.
- `soft_layer(key, w, h, step, x, y, |px, py| [r, g, b, a])` calls the closure once per
  `step` pixels and blends between the results. Use a step of 4 to 8 for smooth fields
  (sky, glow, fog, silk).

Every frame repeats this work 30 times per second of video. Measured on 120 frames of
1920x1080 with two CPUs:

| Layer | Render |
| --- | ---: |
| no pixel layer | 0.8 s |
| full-frame `rgba_layer`, bytes already known | 2.2 s |
| the same at a quarter of the area | 1.1 s |
| six sines and cosines for every pixel | 6.5 s |
| the same through `soft_layer` with step 4 | 4.3 s |
| a small image enlarged by SVG (`transform` or `width`) | 6.2 s |

- Cover only the area that changes and place it with `x` and `y`.
- Do not enlarge a small image with SVG. Smooth scaling costs more than a full-size layer.
  For pixel art, `<image .. image-rendering="optimizeSpeed"/>` scales in hard blocks and is fast.
- Do not start threads in `art`. The renderer already draws frames in parallel, and extra
  threads made the test above slower (9.9 s).
- Compute anything that does not depend on `i` once, in a `std::sync::OnceLock` or `backdrop`.

## Depth
Project the visible faces or the outer contour of a solid. Avoid stacking many overlapping filled shapes to fake an extrusion. Each hidden area can still cost rasterization time. Keep thin details at material boundaries. Check edge-on views.
