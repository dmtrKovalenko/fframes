//! Lottie animations (feature `lottie`).
//!
//! [velato](https://github.com/linebender/velato) parses a Lottie JSON file and evaluates it at
//! a time. This module writes each frame as an `svgr!` tree. The CPU backend, the Skia backend
//! and the editor draw it as vector graphics.
//!
//! velato does not support text layers, image layers, time remapping, blend modes, effects or
//! expressions. Those parts of a file are not drawn. The position of a shape group with separate
//! X and Y tracks must be static.

use std::{
    fmt,
    sync::atomic::{AtomicU64, Ordering},
};

use kurbo::{Affine, BezPath, Cap, Join, PathEl, Shape};
use peniko::{BlendMode, Brush, Compose, Gradient, GradientKind};
use usvgr::svgtree::{
    SvgAttributeValue,
    svgrtypes::{self, PathSegment},
};
use velato::{RenderSink, Renderer, model::ImageAsset, model::fixed};

use crate::{Duration, FFramesContext, Frame, Svgr, svgr};

pub use velato::Error as LottieError;

#[cfg(all(test, feature = "cpu_renderer", not(target_arch = "wasm32")))]
mod opacity_tests;

/// A parsed Lottie animation. Put `.json` files into the media folder (`include_media_dir!` or
/// `MediaDirectory`) and play them with [`Frame::play_lottie`]. `include_media_dir!` also makes
/// each file a field of the media struct.
#[derive(Debug, Clone)]
pub struct Lottie {
    composition: velato::Composition,
    opacity_tracks: Vec<LayerOpacity>,
}

impl Lottie {
    /// Parses a Lottie JSON file.
    pub fn parse(json: impl AsRef<[u8]>) -> Result<Self, LottieError> {
        let mut json: serde_json::Value =
            serde_json::from_slice(json.as_ref()).map_err(LottieError::from)?;
        upgrade_old_format(&mut json);
        restore_hidden_mattes(&mut json);
        join_group_positions(&mut json)?;
        let mut composition = velato::Composition::from_json(json)?;
        clip_precompositions(&mut composition);
        let opacity_tracks = take_layer_opacities(&mut composition);
        Ok(Self {
            composition,
            opacity_tracks,
        })
    }

    /// Width of the animation in its own units.
    pub fn width(&self) -> usize {
        self.composition.width
    }

    /// Height of the animation in its own units.
    pub fn height(&self) -> usize {
        self.composition.height
    }

    /// Length of the animation in seconds.
    pub fn seconds(&self) -> f32 {
        let frames = &self.composition.frames;
        ((frames.end - frames.start) / self.composition.frame_rate) as f32
    }

    /// Length of the animation, for `Video::duration` or `Scene::duration`.
    pub fn duration(&self) -> Duration<'static> {
        Duration::Seconds(self.seconds())
    }

    /// The animation at `seconds` from its start, in its own coordinates (`0..width`,
    /// `0..height`). After the end it stays on the last frame. [`Frame::play_lottie`] also sets
    /// the time and the position.
    pub fn render_at(&self, seconds: f32) -> Svgr<'static> {
        let frames = &self.composition.frames;
        // A layer is visible in `in..out` without `out`. The last frame is just before `out`.
        let lottie_frame = (frames.start + f64::from(seconds) * self.composition.frame_rate)
            .clamp(frames.start, frames.end - 0.001);

        let mut sink = SvgrSink::new(&self.opacity_tracks, lottie_frame);
        Renderer::new().append(
            &self.composition,
            lottie_frame,
            Affine::IDENTITY,
            1.0,
            &mut sink,
        );
        sink.finish()
    }
}

/// velato draws a precomposition without clipping it to the size of its layer. This adds the
/// size as a mask, which velato transforms with the layer and intersects with its other masks.
fn clip_precompositions(composition: &mut velato::Composition) {
    use velato::model::{Content, Geometry, Mask, Value};

    let nested = composition.assets.values_mut().flatten();
    for layer in composition.layers.iter_mut().chain(nested) {
        if !matches!(layer.content, Content::Instance { .. }) {
            continue;
        }
        if layer.width <= 0.0 || layer.height <= 0.0 {
            // An empty clip path is not valid in SVG.
            layer.content = Content::None;
            continue;
        }
        let bounds = kurbo::Rect::new(0.0, 0.0, layer.width, layer.height);
        layer.masks.push(Mask {
            mode: BlendMode::default(),
            geometry: Geometry::Fixed(bounds.path_elements(0.1).collect()),
            opacity: Value::Fixed(100.0),
        });
    }
}

/// How [`Frame::play_lottie`] plays and places an animation.
#[derive(Debug, Clone, Copy)]
pub struct LottieOptions {
    /// Second of the video (or of the scene) when the animation starts. Nothing is drawn before.
    pub start: f32,
    /// Playback speed, `2.0` plays twice as fast.
    pub speed: f32,
    /// Starts again at the end. Otherwise the last frame stays.
    pub looping: bool,
    /// Left edge of the animation.
    pub x: f32,
    /// Top edge of the animation.
    pub y: f32,
    /// Width to scale to. With `height` too, the animation fits into that box, centered. Without
    /// both, it keeps the size of the file.
    pub width: Option<f32>,
    /// Height to scale to, see `width`.
    pub height: Option<f32>,
}

impl Default for LottieOptions {
    fn default() -> Self {
        Self {
            start: 0.0,
            speed: 1.0,
            looping: false,
            x: 0.0,
            y: 0.0,
            width: None,
            height: None,
        }
    }
}

impl LottieOptions {
    /// Time in the animation at `video_seconds`, `None` before the start.
    fn time(&self, video_seconds: f32, length: f32) -> Option<f32> {
        let seconds = (video_seconds - self.start) * self.speed;
        if seconds < 0.0 {
            None
        } else if self.looping {
            Some(seconds.rem_euclid(length))
        } else {
            Some(seconds)
        }
    }

    /// Moves and scales an animation of `width` x `height` into place.
    fn transform(&self, width: f32, height: f32) -> String {
        let scale = match (self.width, self.height) {
            (Some(box_width), Some(box_height)) => (box_width / width).min(box_height / height),
            (Some(box_width), None) => box_width / width,
            (None, Some(box_height)) => box_height / height,
            (None, None) => 1.0,
        };
        let x = self.x + self.width.map_or(0.0, |w| (w - width * scale) / 2.0);
        let y = self.y + self.height.map_or(0.0, |h| (h - height * scale) / 2.0);
        format!("translate({x} {y}) scale({scale})")
    }
}

impl Frame {
    /// Plays the Lottie file `file_name` from the media folder at the time of this frame.
    /// Returns an empty element before `options.start`. A missing file also gives an empty
    /// element, and `inspect` reports it.
    ///
    /// ```rust,ignore
    /// let confetti = frame.play_lottie(ctx, "confetti.json", LottieOptions {
    ///     start: 1.5,
    ///     x: 660.0,
    ///     y: 240.0,
    ///     width: Some(600.0),
    ///     ..Default::default()
    /// });
    /// svgr!(<svg ...>{confetti}</svg>)
    /// ```
    pub fn play_lottie(
        &self,
        ctx: &FFramesContext<'_, '_>,
        file_name: impl AsRef<str>,
        options: LottieOptions,
    ) -> Svgr<'static> {
        let Some(lottie) = ctx.get_lottie(file_name) else {
            return Svgr::empty();
        };
        let Some(seconds) = options.time(self.seconds(), lottie.seconds()) else {
            return Svgr::empty();
        };
        let transform = options.transform(lottie.width() as f32, lottie.height() as f32);

        svgr!(<g transform={transform}>{lottie.render_at(seconds)}</g>)
    }
}

/// The opacity of a layer and the time of the precomposition in it.
#[derive(Debug, Clone)]
struct LayerOpacity {
    /// The number of the layer list that holds the layer: the animation or an asset.
    composition: usize,
    opacity: velato::model::Value<f64>,
    start_frame: f64,
    stretch: f64,
}

/// velato multiplies the opacity of a layer into every brush, so overlapping shapes show through
/// each other. This takes the opacities out of the layers. [`SvgrSink`] puts them on groups.
/// Empty when no layer needs a group.
fn take_layer_opacities(animation: &mut velato::Composition) -> Vec<LayerOpacity> {
    use velato::model::{Content, Value};

    let mut layers = animation
        .layers
        .iter()
        .chain(animation.assets.values().flatten());
    if !layers.any(|layer| {
        matches!(layer.content, Content::Shape(_) | Content::Instance { .. })
            && !matches!(layer.opacity, Value::Fixed(0.0 | 100.0))
    }) {
        return Vec::new();
    }

    let mut tracks = Vec::new();
    let sets = std::iter::once(&mut animation.layers).chain(animation.assets.values_mut());
    for (composition, layers) in sets.enumerate() {
        for layer in layers {
            // velato gives the sink the name of a layer, but no usable index in an asset.
            layer.name = tracks.len().to_string();
            tracks.push(LayerOpacity {
                composition,
                opacity: std::mem::replace(&mut layer.opacity, Value::Fixed(100.0)),
                start_frame: layer.start_frame,
                stretch: layer.stretch,
            });
        }
    }
    tracks
}

/// A layer that velato is drawing.
struct ActiveLayer {
    /// The index in [`SvgrSink::opacity_tracks`].
    track: usize,
    /// The time in the composition of the layer.
    frame: f64,
    grouped: bool,
}

enum Layer {
    /// velato pushes a layer for opacity and for track mattes. It does not draw blend modes.
    Group { opacity: f32 },
    Clip {
        path: SvgPath,
        transform: SvgTransform,
    },
    /// velato draws a track matte in two layers: a `Normal` layer with the matte, then a `SrcIn`
    /// layer with the content (`SrcOut` for an inverted matte). In SVG this is a `<mask>`.
    Matte { inverted: bool },
}

/// Writes the draw calls of velato as `svgr!` nodes. Each open layer keeps its children.
struct SvgrSink<'a> {
    stack: Vec<(Layer, Vec<Svgr<'static>>)>,
    opacity_tracks: &'a [LayerOpacity],
    active_layers: Vec<ActiveLayer>,
    frame: f64,
    id_prefix: String,
    next_id: usize,
}

impl<'a> SvgrSink<'a> {
    fn new(opacity_tracks: &'a [LayerOpacity], frame: f64) -> Self {
        // Ids must be unique in the frame, also when the frame shows more than one animation.
        static NEXT_RENDER: AtomicU64 = AtomicU64::new(0);
        let render = NEXT_RENDER.fetch_add(1, Ordering::Relaxed);

        Self {
            stack: vec![(Layer::Group { opacity: 1.0 }, Vec::new())],
            opacity_tracks,
            active_layers: Vec::new(),
            frame,
            id_prefix: format!("lottie{render}-"),
            next_id: 0,
        }
    }

    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!("{}{}", self.id_prefix, self.next_id)
    }

    fn children(&mut self) -> &mut Vec<Svgr<'static>> {
        &mut self
            .stack
            .last_mut()
            .expect("the root layer is never popped")
            .1
    }

    fn finish(mut self) -> Svgr<'static> {
        while self.stack.len() > 1 {
            self.pop_layer();
        }
        let children = self.stack.pop().map_or_default(|(_, children)| children);
        svgr!(<g>{children}</g>)
    }

    /// The SVG paint of a brush: a color and its opacity, or a gradient and its definition.
    fn paint(&mut self, brush: &Brush) -> (String, f32, Svgr<'static>) {
        match brush {
            Brush::Solid(color) => {
                let [r, g, b, a] = color.to_rgba8().to_u8_array();
                (
                    format!("#{r:02x}{g:02x}{b:02x}"),
                    f32::from(a) / 255.0,
                    Svgr::empty(),
                )
            }
            Brush::Gradient(gradient) => {
                let id = self.new_id();
                let paint = format!("url(#{id})");
                (paint, 1.0, gradient_definition(id, gradient))
            }
            Brush::Image(_) => ("none".to_owned(), 0.0, Svgr::empty()),
        }
    }
}

impl RenderSink for SvgrSink<'_> {
    fn begin_layer_group(&mut self, name: &str, _index: usize) {
        if self.opacity_tracks.is_empty() {
            return;
        }
        let track = name
            .parse::<usize>()
            .expect("the name set in take_layer_opacities");
        let layer = &self.opacity_tracks[track];
        let frame = self.active_layers.last().map_or(self.frame, |parent| {
            let owner = &self.opacity_tracks[parent.track];
            if layer.composition == owner.composition {
                // the track matte of the parent
                parent.frame
            } else {
                // the same calculation as in velato
                parent.frame / owner.stretch - owner.start_frame / owner.stretch
            }
        });
        let opacity = (layer.opacity.evaluate(frame) / 100.0) as f32;
        let grouped = opacity < 1.0;
        if grouped {
            self.stack.push((Layer::Group { opacity }, Vec::new()));
        }
        self.active_layers.push(ActiveLayer {
            track,
            frame,
            grouped,
        });
    }

    fn end_layer_group(&mut self) {
        if self.active_layers.pop().is_some_and(|layer| layer.grouped) {
            self.pop_layer();
        }
    }

    fn push_layer(
        &mut self,
        blend: impl Into<BlendMode>,
        alpha: f32,
        _transform: Affine,
        _shape: &impl Shape,
    ) {
        let layer = match blend.into().compose {
            Compose::SrcIn => Layer::Matte { inverted: false },
            Compose::SrcOut => Layer::Matte { inverted: true },
            _ => Layer::Group { opacity: alpha },
        };
        self.stack.push((layer, Vec::new()));
    }

    fn push_clip_layer(&mut self, transform: Affine, shape: &impl Shape) {
        let path = shape.to_path(0.1);
        // A degenerate mask has NaN coordinates. It has no area, so it hides its content.
        let layer = if path.is_finite() && transform.is_finite() {
            Layer::Clip {
                path: SvgPath(path),
                transform: SvgTransform(transform),
            }
        } else {
            Layer::Group { opacity: 0.0 }
        };
        self.stack.push((layer, Vec::new()));
    }

    fn pop_layer(&mut self) {
        // The root layer stays, `finish` takes its children.
        if self.stack.len() < 2 {
            return;
        }
        let Some((layer, children)) = self.stack.pop() else {
            return;
        };

        let node = match layer {
            Layer::Group { opacity } if opacity <= 0.0 => return,
            Layer::Group { opacity } if opacity >= 1.0 => svgr!(<g>{children}</g>),
            Layer::Group { opacity } => svgr!(<g opacity={opacity}>{children}</g>),
            Layer::Clip { path, transform } => {
                let id = self.new_id();
                let url = format!("url(#{id})");
                svgr!(
                    <g>
                        <clipPath id={id}><path d={path} transform={transform} /></clipPath>
                        <g clip-path={url}>{children}</g>
                    </g>
                )
            }
            Layer::Matte { inverted } => {
                // The parent layer holds the matte. The matte becomes the mask of the content.
                let matte = std::mem::take(self.children());
                let id = self.new_id();
                let url = format!("url(#{id})");
                let mask = if inverted {
                    // White shows the content. The filter paints the matte black on top.
                    let filter_id = self.new_id();
                    let filter_url = format!("url(#{filter_id})");
                    svgr!(
                        <mask id={id}>
                            <filter id={filter_id} color-interpolation-filters="sRGB">
                                <feColorMatrix type="matrix" values="0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 1 0" />
                            </filter>
                            <rect x="-100000" y="-100000" width="200000" height="200000" fill="#fff" />
                            <g filter={filter_url}>{matte}</g>
                        </mask>
                    )
                } else {
                    svgr!(<mask id={id} mask-type="alpha">{matte}</mask>)
                };
                svgr!(<g>{mask}<g mask={url}>{children}</g></g>)
            }
        };
        self.children().push(node);
    }

    fn draw(
        &mut self,
        stroke: Option<&fixed::Stroke>,
        transform: Affine,
        brush: &fixed::Brush,
        shape: &impl Shape,
    ) {
        let path = shape.to_path(0.1);
        // velato gives NaN coordinates to degenerate shapes, for example a shape of zero size.
        if !path.is_finite() || !transform.is_finite() {
            return;
        }
        let d = SvgPath(path);
        let transform = SvgTransform(transform);
        let (paint, opacity, definition) = self.paint(brush);

        let node = match stroke {
            None => svgr!(
                <g>
                    {definition}
                    <path d={d} transform={transform} fill={paint} fill-opacity={opacity} />
                </g>
            ),
            Some(stroke) => {
                let dash = if stroke.dash_pattern.is_empty() {
                    "none".to_owned()
                } else {
                    let values: Vec<String> =
                        stroke.dash_pattern.iter().map(f64::to_string).collect();
                    values.join(" ")
                };
                let cap = match stroke.start_cap {
                    Cap::Butt => "butt",
                    Cap::Round => "round",
                    Cap::Square => "square",
                };
                let join = match stroke.join {
                    Join::Bevel => "bevel",
                    Join::Miter => "miter",
                    Join::Round => "round",
                };
                svgr!(
                    <g>
                        {definition}
                        <path
                            d={d}
                            transform={transform}
                            fill="none"
                            stroke={paint}
                            stroke-opacity={opacity}
                            stroke-width={stroke.width}
                            stroke-linecap={cap}
                            stroke-linejoin={join}
                            stroke-miterlimit={stroke.miter_limit}
                            stroke-dasharray={dash}
                            stroke-dashoffset={stroke.dash_offset}
                        />
                    </g>
                )
            }
        };
        self.children().push(node);
    }

    // Image layers are not supported.
    fn draw_image(&mut self, _image: &ImageAsset, _transform: Affine, _alpha: f64) {}
}

/// Changes the JSON of old files to the format that velato reads:
/// - Before bodymovin 5.5, a keyframe gives its end value in `e`, and the last keyframe has no
///   `s`. velato needs `s` on every keyframe, and as an array.
/// - bodymovin 4 gives fill and stroke colors in `0..255`. velato needs `0..1`.
/// - velato does not draw solid layers. They become shape layers with a rectangle.
fn upgrade_old_format(value: &mut serde_json::Value) {
    use serde_json::{Value, json};

    match value {
        Value::Object(object) => {
            if object.get("ty").and_then(Value::as_u64) == Some(1)
                && let Some(color) = object.get("sc").and_then(Value::as_str)
            {
                let hex = u32::from_str_radix(color.trim_start_matches('#'), 16).unwrap_or(0);
                let [_, r, g, b] = hex.to_be_bytes().map(|c| f64::from(c) / 255.0);
                let width = object.get("sw").and_then(Value::as_f64).unwrap_or(0.0);
                let height = object.get("sh").and_then(Value::as_f64).unwrap_or(0.0);
                object.insert("ty".to_owned(), json!(4));
                object.insert(
                    "shapes".to_owned(),
                    json!([
                        { "ty": "rc", "d": 1, "p": { "a": 0, "k": [width / 2.0, height / 2.0] },
                          "s": { "a": 0, "k": [width, height] }, "r": { "a": 0, "k": 0 } },
                        { "ty": "fl", "c": { "a": 0, "k": [r, g, b, 1] },
                          "o": { "a": 0, "k": 100 }, "r": 1 },
                    ]),
                );
            }
            if matches!(object.get("ty").and_then(Value::as_str), Some("fl" | "st"))
                && let Some(color) = object.get_mut("c").and_then(|color| color.get_mut("k"))
            {
                normalize_color(color);
            }
            if let Some(Value::Array(keyframes)) = object.get_mut("k")
                && keyframes.iter().all(|keyframe| keyframe.get("t").is_some())
            {
                let mut previous_end = None;
                for keyframe in keyframes.iter_mut().filter_map(Value::as_object_mut) {
                    for key in ["s", "e"] {
                        if let Some(number @ Value::Number(_)) = keyframe.get_mut(key) {
                            *number = Value::Array(vec![number.take()]);
                        }
                    }
                    if !keyframe.contains_key("s")
                        && let Some(end) = previous_end.take()
                    {
                        keyframe.insert("s".to_owned(), end);
                    }
                    previous_end = keyframe.get("e").or_else(|| keyframe.get("s")).cloned();
                }
            }
            object.values_mut().for_each(upgrade_old_format);
        }
        Value::Array(values) => values.iter_mut().for_each(upgrade_old_format),
        _ => {}
    }
}

/// velato drops hidden layers, also when a visible layer uses one as its track matte. This shows
/// the hidden shapes in alpha mattes of visible layers. Their `td` keeps them out of the image.
/// Hidden precompositions stay hidden.
fn restore_hidden_mattes(animation: &mut serde_json::Value) {
    use serde_json::Value;

    if let Some(assets) = animation.get_mut("assets").and_then(Value::as_array_mut) {
        assets.iter_mut().for_each(restore_hidden_mattes);
    }
    let Some(layers) = animation.get_mut("layers").and_then(Value::as_array_mut) else {
        return;
    };
    for start in 0..layers.len() {
        // A matte can have a matte too.
        let mut target = start;
        while layers[target]["hd"] != true && matches!(layers[target]["tt"].as_u64(), Some(1 | 2)) {
            // Without a reference in `tp`, the previous layer is the matte.
            let source = match &layers[target]["tp"] {
                Value::Null => target.checked_sub(1),
                index => layers.iter().rposition(|layer| layer["ind"] == *index),
            };
            let Some(source) = source.filter(|&i| layers[i]["hd"] == true && layers[i]["ty"] == 4)
            else {
                break;
            };
            layers[source]["hd"] = false.into();
            layers[source]["td"] = 1.into();
            target = source;
        }
    }
}

/// velato panics on a shape group whose position has separate X and Y values. This joins static
/// values into one position. Animated ones have no equivalent and give an error, like separate
/// 3D rotations.
fn join_group_positions(node: &mut serde_json::Value) -> Result<(), serde_json::Error> {
    use serde::de::Error as _;
    use serde_json::{Error, Value, json};

    for key in ["assets", "layers", "shapes", "it"] {
        let Some(children) = node.get_mut(key).and_then(Value::as_array_mut) else {
            continue;
        };
        for child in children {
            // velato does not read the shapes of a hidden layer.
            if key == "layers" && child["hd"] == true {
                continue;
            }
            if child["ty"] == "tr" && child["r"]["x"].is_object() {
                return Err(Error::custom(
                    "separate 3D rotations of a shape group are not supported",
                ));
            }
            let position = &child["p"];
            if child["ty"] == "tr" && position["x"].is_object() && position["y"].is_object() {
                let (Some(x), Some(y)) = (position["x"]["k"].as_f64(), position["y"]["k"].as_f64())
                else {
                    return Err(Error::custom(
                        "animated separate X and Y positions of a shape group are not supported, \
                         export them as one position",
                    ));
                };
                child["p"] = json!({ "a": 0, "k": [x, y] });
            }
            join_group_positions(child)?;
        }
    }
    Ok(())
}

/// Divides a static or animated color by 255 when one of its values is above 1.
fn normalize_color(color: &mut serde_json::Value) {
    use serde_json::Value;

    // A static color is an array of numbers. An animated color has its values in `s` and `e`.
    let mut values: Vec<&mut Value> = match color {
        Value::Array(items) if items.iter().all(Value::is_number) => vec![color],
        Value::Array(keyframes) => keyframes
            .iter_mut()
            .filter_map(Value::as_object_mut)
            .flat_map(|keyframe| keyframe.iter_mut())
            .filter(|(key, _)| *key == "s" || *key == "e")
            .map(|(_, value)| value)
            .collect(),
        _ => return,
    };
    let numbers = |value: &mut Value| -> Vec<f64> {
        value.as_array().map_or_else(Vec::new, |items| {
            items.iter().filter_map(Value::as_f64).collect()
        })
    };
    if !values
        .iter_mut()
        .any(|value| numbers(value).iter().any(|n| *n > 1.0))
    {
        return;
    }
    for value in values {
        let scaled = numbers(value)
            .iter()
            .map(|n| Value::from(n / 255.0))
            .collect();
        *value = Value::Array(scaled);
    }
}

/// The `d` of a path. The compile-time tree gets its segments, markup gets the text.
struct SvgPath(BezPath);

impl From<SvgPath> for SvgAttributeValue<'_> {
    fn from(path: SvgPath) -> Self {
        let abs = true;
        let segments: Vec<PathSegment> = path
            .0
            .iter()
            .map(|element| match element {
                PathEl::MoveTo(p) => PathSegment::MoveTo {
                    abs,
                    x: p.x,
                    y: p.y,
                },
                PathEl::LineTo(p) => PathSegment::LineTo {
                    abs,
                    x: p.x,
                    y: p.y,
                },
                PathEl::QuadTo(p1, p) => PathSegment::Quadratic {
                    abs,
                    x1: p1.x,
                    y1: p1.y,
                    x: p.x,
                    y: p.y,
                },
                PathEl::CurveTo(p1, p2, p) => PathSegment::CurveTo {
                    abs,
                    x1: p1.x,
                    y1: p1.y,
                    x2: p2.x,
                    y2: p2.y,
                    x: p.x,
                    y: p.y,
                },
                PathEl::ClosePath => PathSegment::ClosePath { abs },
            })
            .collect();
        segments.into()
    }
}

impl fmt::Display for SvgPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.to_svg())
    }
}

/// A `transform` attribute, see [`SvgPath`].
struct SvgTransform(Affine);

impl From<SvgTransform> for SvgAttributeValue<'_> {
    fn from(transform: SvgTransform) -> Self {
        let [a, b, c, d, e, f] = transform.0.as_coeffs();
        svgrtypes::Transform { a, b, c, d, e, f }.into()
    }
}

impl fmt::Display for SvgTransform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, g] = self.0.as_coeffs();
        write!(f, "matrix({a} {b} {c} {d} {e} {g})")
    }
}

fn gradient_definition(id: String, gradient: &Gradient) -> Svgr<'static> {
    let stops: Vec<Svgr<'static>> = gradient
        .stops
        .iter()
        .map(|stop| {
            let [r, g, b, a] = stop
                .color
                .to_alpha_color::<peniko::color::Srgb>()
                .to_rgba8()
                .to_u8_array();
            let color = format!("#{r:02x}{g:02x}{b:02x}");
            let opacity = f32::from(a) / 255.0;
            svgr!(<stop offset={stop.offset} stop-color={color} stop-opacity={opacity} />)
        })
        .collect();

    match gradient.kind {
        GradientKind::Radial(radial) => svgr!(
            <radialGradient
                id={id}
                gradientUnits="userSpaceOnUse"
                cx={radial.end_center.x}
                cy={radial.end_center.y}
                r={radial.end_radius}
                fx={radial.start_center.x}
                fy={radial.start_center.y}
            >
                {stops}
            </radialGradient>
        ),
        GradientKind::Linear(linear) => svgr!(
            <linearGradient
                id={id}
                gradientUnits="userSpaceOnUse"
                x1={linear.start.x}
                y1={linear.start.y}
                x2={linear.end.x}
                y2={linear.end.y}
            >
                {stops}
            </linearGradient>
        ),
        // Lottie has no sweep gradients. velato makes only linear and radial ones.
        GradientKind::Sweep(_) => svgr!(<linearGradient id={id}>{stops}</linearGradient>),
    }
}

#[cfg(all(test, feature = "cpu_renderer", not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{SvgrRasterizer, cpu::CpuSvgrRasterizer};

    #[test]
    fn precomp_bounds_clip_each_instance_in_its_local_coordinates() {
        // The same oversized solid is scaled, nested, masked past its right
        // edge and finally placed in a zero-width precomposition.
        let animation = Lottie::parse(
            r##"{
            "fr":30,"ip":0,"op":30,"w":64,"h":32,
            "assets":[
                {"id":"ink","layers":[
                    {"ty":1,"ind":1,"ip":0,"op":30,"ks":{"r":{"a":0,"k":0},"p":{"a":0,"k":[0,0]}},
                     "sw":32,"sh":32,"sc":"#ff0000"}
                ]},
                {"id":"nested","layers":[
                    {"ty":0,"ind":1,"ip":0,"op":30,"st":0,"refId":"ink","w":16,"h":4,
                     "ks":{"r":{"a":0,"k":0},"p":{"a":0,"k":[4,4]}}}
                ]}
            ],
            "layers":[
                {"ty":0,"ind":1,"ip":0,"op":30,"st":0,"refId":"ink","w":6,"h":5,
                 "ks":{"r":{"a":0,"k":0},"p":{"a":0,"k":[4,4]},"s":{"a":0,"k":[200,200]}}},
                {"ty":0,"ind":2,"ip":0,"op":30,"st":0,"refId":"nested","w":12,"h":24,
                 "ks":{"r":{"a":0,"k":0},"p":{"a":0,"k":[28,4]}}},
                {"ty":0,"ind":3,"ip":0,"op":30,"st":0,"refId":"ink","w":8,"h":8,
                 "ks":{"r":{"a":0,"k":0},"p":{"a":0,"k":[48,16]}},
                 "masksProperties":[{"mode":"a","pt":{"a":0,"k":{
                     "i":[[0,0],[0,0],[0,0],[0,0]],"o":[[0,0],[0,0],[0,0],[0,0]],
                     "v":[[4,0],[12,0],[12,8],[4,8]],"c":true}}}]},
                {"ty":0,"ind":4,"ip":0,"op":30,"st":0,"refId":"ink","w":0,"h":8,
                 "ks":{"r":{"a":0,"k":0},"p":{"a":0,"k":[4,20]}}}
            ]
        }"##,
        )
        .unwrap();
        let svg = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
            {animation.render_at(0.0)}
        </svg>);
        let tree = svg
            .into_svg_tree(
                &usvgr::Options::default(),
                &mut usvgr::Cache::default(),
                &usvgr::fontdb::Database::new(),
            )
            .unwrap();
        let image = CpuSvgrRasterizer.rasterize(&tree, 64, 32).unwrap();
        for (i, pixel) in image.image.data.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 64, i / 64);
            let inside = matches!((x, y), (4..16, 4..14) | (32..40, 8..12) | (52..56, 16..24));
            let expected = if inside { [255, 0, 0, 255] } else { [0; 4] };
            assert_eq!(*pixel, expected, "at ({x}, {y})");
        }
    }

    #[test]
    fn typed_paths_and_transforms_match_their_markup() {
        let mut path = BezPath::new();
        path.move_to((0.1, 1.0 / 3.0));
        path.line_to((20.7, -1.25e-7));
        path.quad_to((30.3, 5.5), (25.0, 12.123_456_789));
        path.close_path();
        // A segment after `Z` starts at the first point of the closed contour.
        path.line_to((3.0, 30.0));
        path.curve_to((1e-9, 20.0), (-4.2, 18.0), (7.7, 9.9));
        path.move_to((40.0, 1.0));
        path.line_to((50.0, 2.0));
        let transform = Affine::new([1.0 / 3.0, 0.2, -0.1, 1.7, 1e-8, -12.3]);

        let convert = |node: Svgr<'static>| {
            let tree = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
                {node}
            </svg>)
            .into_svg_tree(
                &usvgr::Options::default(),
                &mut usvgr::Cache::default(),
                &usvgr::fontdb::Database::new(),
            )
            .unwrap();
            let [usvgr::Node::Group(group)] = tree.root().children() else {
                panic!("the group of the transform");
            };
            let [usvgr::Node::Path(path)] = group.children() else {
                panic!("the path");
            };
            (path.data().clone(), group.transform())
        };
        let (d, matrix) = (SvgPath(path.clone()), SvgTransform(transform));
        let markup = convert(
            svgr!(<path d={path.to_svg()} transform={SvgTransform(transform).to_string()} />),
        );
        assert_eq!(convert(svgr!(<path d={d} transform={matrix} />)), markup);
    }
}
