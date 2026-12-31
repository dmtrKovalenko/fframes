use crate::{Lottie, SvgrRasterizer, cpu::CpuSvgrRasterizer, svgr};
use serde_json::{Value, json};

// Each shape layer draws two red boxes with a four-pixel overlap.
fn boxes(index: usize, x: i32, opacity: Value) -> Value {
    let rectangle = |center| {
        json!({"ty": "gr", "it": [
            {"ty": "rc", "p": {"k": [center, 4]}, "s": {"k": [12, 8]}, "r": {"k": 0}},
            {"ty": "fl", "c": {"k": [1, 0, 0, 1]}, "o": {"k": 100}, "r": 1}
        ]})
    };
    json!({
        "ty": 4, "nm": "paint", "ind": index, "ip": 0, "op": 8,
        "ks": {"p": {"k": [x, 0]}, "o": opacity, "r": {"k": 0}},
        "shapes": [rectangle(6), rectangle(14)]
    })
}

fn track(values: &[u8]) -> Value {
    let keys: Vec<_> = values
        .iter()
        .enumerate()
        .map(|(t, value)| json!({"t": t, "s": [value], "h": 1}))
        .collect();
    json!({"a": 1, "k": keys})
}

fn render(animation: &Lottie, seconds: f32) -> crate::media::ImageData<'static> {
    let tree = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="48" height="24">
        {animation.render_at(seconds)}
    </svg>)
    .into_svg_tree(
        &usvgr::Options::default(),
        &mut usvgr::Cache::default(),
        &usvgr::fontdb::Database::new(),
    )
    .unwrap();
    CpuSvgrRasterizer.rasterize(&tree, 48, 24).unwrap()
}

#[test]
fn layer_fade_preserves_fill_and_stroke_opacity() {
    let animation = json!({
        "fr": 2, "ip": 0, "op": 3, "w": 48, "h": 24,
        "layers": [{
            "ty": 4, "ind": 1, "ip": 0, "op": 3,
            "ks": {"p": {"k": [0, 0]}, "o": track(&[100, 40, 0]), "r": {"k": 0}},
            "shapes": [
                {"ty": "rc", "p": {"k": [8, 8]}, "s": {"k": [12, 12]}, "r": {"k": 0}},
                {"ty": "st", "c": {"k": [0, 0, 1, 1]}, "o": {"k": 25}, "w": {"k": 4}},
                {"ty": "fl", "c": {"k": [1, 0, 0, 1]}, "o": {"k": 50}, "r": 1}
            ]
        }]
    });
    let animation = Lottie::parse(animation.to_string()).unwrap();
    for (seconds, expected) in [(0.0, [64, 159, 128]), (0.5, [26, 64, 51]), (1.0, [0; 3])] {
        let image = render(&animation, seconds);
        // Stroke only, both (1 - 0.75 * 0.5 = 0.625), fill only.
        for (x, alpha) in [1, 3, 8].into_iter().zip(expected) {
            let i: usize = (8 * 48 + x) * 4;
            let actual = image.image.data[i + 3];
            assert!(
                actual.abs_diff(alpha) <= 2,
                "at x={x}, {seconds}s, expected {alpha}, got {actual}"
            );
        }
    }
}

#[test]
fn opacity_applies_once_to_each_layer_at_its_local_time() {
    let mut matte = boxes(1, 28, track(&[50, 25, 75]));
    matte["td"] = json!(1);
    let mut content = boxes(1, 0, json!({"k": 100}));
    content["ip"] = json!(-1);
    let animation = json!({
        "fr": 2, "ip": 0, "op": 3, "w": 48, "h": 24,
        "assets": [
            {"id": "content", "layers": [content]},
            {"id": "ink", "layers": [
                boxes(1, 0, json!({"k": 0})),
                boxes(2, 0, track(&[20, 40, 60, 80]))
            ]},
            {"id": "nested", "layers": [
                {"ty": 0, "ind": 1, "ip": 0, "op": 8, "st": -1,
                 "refId": "ink", "w": 20, "h": 8,
                 "ks": {"p": {"k": [0, 0]}, "r": {"k": 0}, "o": {"k": 50}}}
            ]}
        ],
        "layers": [
            matte,
            {"ty": 0, "ind": 2, "ip": 0, "op": 8, "st": 1, "sr": 2,
             "refId": "content", "w": 20, "h": 8, "tt": 1,
             "ks": {"p": {"k": [28, 0]}, "r": {"k": 0}, "o": {"k": 80}}},
            boxes(3, 2, json!({"k": 40})),
            {"ty": 0, "ind": 4, "ip": 0, "op": 8, "st": 1, "sr": 0.5,
             "refId": "nested", "w": 20, "h": 8,
             "ks": {"p": {"k": [2, 12]}, "r": {"k": 0}, "o": {"k": 80}}},
            {"ty": 0, "ind": 5, "ip": 0, "op": 8, "st": -2, "sr": 2,
             "refId": "nested", "w": 20, "h": 8,
             "ks": {"p": {"k": [28, 12]}, "r": {"k": 0}, "o": {"k": 60}}}
        ]
    });
    let animation = Lottie::parse(animation.to_string()).unwrap();
    for (seconds, matte, left, right) in [(0.0, 102, 0, 46), (0.5, 51, 41, 46), (1.0, 153, 82, 61)]
    {
        let image = render(&animation, seconds);
        // The matte follows the root clock. The two copies of the same nested
        // composition reach different keyframes and one starts out of range.
        for (x, y, expected) in [(2, 4, 102), (28, 4, matte), (2, 16, left), (28, 16, right)] {
            for x in [x + 4, x + 10, x + 16] {
                let i: usize = (y * 48 + x) * 4;
                let alpha = image.image.data[i + 3];
                assert!(
                    alpha.abs_diff(expected) <= 2,
                    "at ({x}, {y}) at {seconds}s, expected {expected}, got {alpha}"
                );
            }
        }
    }
}
