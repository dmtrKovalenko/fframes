use crate::{Lottie, LottieError, SvgrRasterizer, cpu::CpuSvgrRasterizer, svgr};
use serde_json::{Value, json};

fn nested_groups(position: Value) -> Result<Lottie, LottieError> {
    let animation = json!({
        "fr": 30, "ip": 0, "op": 30, "w": 64, "h": 32,
        "layers": [{
            "ty": 4, "ind": 1, "ip": 0, "op": 30,
            "ks": {
                "r": {"k": 0},
                "p": {"s": true, "x": {"a": 1, "k": [
                    {"t": 0, "s": [8], "h": 1}, {"t": 15, "s": [16], "h": 1}
                ]}, "y": {"k": 6}}
            },
            "shapes": [{"ty": "gr", "it": [
                {"ty": "gr", "it": [
                    {"ty": "rc", "p": {"k": [0, 0]}, "s": {"k": [8, 12]}, "r": {"k": 0}},
                    {"ty": "fl", "c": {"k": [1, 0, 0, 1]}, "o": {"k": 100}, "r": 1},
                    {"ty": "tr", "p": position, "r": {"k": 90}}
                ]},
                {"ty": "tr", "p": {"s": true, "x": {"k": 20.5}, "y": {"k": 4}}}
            ]}]
        }]
    });
    Lottie::parse(animation.to_string())
}

#[test]
fn split_group_positions_follow_the_animated_layer() {
    let animation = nested_groups(json!({
        "s": true, "x": {"a": 0, "k": -3.5}, "y": {"a": 0, "k": 6}
    }))
    .unwrap();
    // The nested translations add to (17, 10). The layer moves horizontally
    // and the inner rotation turns the 8 by 12 rectangle into a 12 by 8 one.
    for (time, left) in [(0.0, 19), (0.5, 27)] {
        let tree = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
            {animation.render_at(time)}
        </svg>)
        .into_svg_tree(
            &usvgr::Options::default(),
            &mut usvgr::Cache::default(),
            &usvgr::fontdb::Database::new(),
        )
        .unwrap();
        let image = CpuSvgrRasterizer.rasterize(&tree, 64, 32).unwrap();
        for (i, pixel) in image.image.data.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (i % 64, i / 64);
            let inside = (left..left + 12).contains(&x) && (12..20).contains(&y);
            let expected = if inside { [255, 0, 0, 255] } else { [0; 4] };
            assert_eq!(*pixel, expected, "at ({x}, {y}) at {time}s");
        }
    }
}

#[test]
fn unsupported_split_group_positions_return_errors() {
    let animated = nested_groups(json!({
        "s": true, "x": {"k": 0}, "y": {"a": 1, "k": [
            {"t": 0, "s": [6]}, {"t": 15, "s": [12]}
        ]}
    }))
    .unwrap_err();
    assert!(animated.to_string().contains("animated split"));
    for position in [
        json!({"s": true, "x": {"k": 1}}),
        json!({"s": false, "x": {"k": 1}, "y": {"k": 2}}),
        json!({"s": true, "x": {"k": 1}, "y": {"k": 2}, "z": {"k": 3}}),
        json!({"s": true, "x": {"k": 1, "x": "time"}, "y": {"k": 2}}),
        json!({"s": true, "x": {"k": 1}, "y": {"k": 2, "sid": "slot"}}),
    ] {
        assert!(nested_groups(position).is_err());
    }
}
