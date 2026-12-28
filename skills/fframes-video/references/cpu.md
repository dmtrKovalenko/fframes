# CPU renderer

## Pixels
To draw a CPU-computed RGBA8 buffer with fframes 1.5.0, use an owned image. Assign a unique key per changing image. Fill row-major bytes using four channels per pixel.

```rust
use fframes::media::PreloadedImageData;
let image = std::sync::Arc::new(PreloadedImageData::new(
    format!("layer-{}", frame.index), WIDTH as u32, HEIGHT as u32, &rgba
));
```

Use `<image href={image} x="0" y="0" width={WIDTH} height={HEIGHT}/>` in the root. No new crate needed. Cache only immutable data.

## Depth
Project the visible faces or the outer contour of a solid. Avoid stacking many overlapping filled shapes to fake an extrusion. Each hidden area can still cost rasterization time. Keep thin details at material boundaries. Check edge-on views.
