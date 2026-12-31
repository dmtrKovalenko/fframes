use crate::{Lottie, SvgrRasterizer, cpu::CpuSvgrRasterizer, svgr};
use serde_json::{Value, json};

fn solid(index: usize, x: i32, y: i32, width: u32, height: u32) -> Value {
    json!({
        "ty": 1, "ind": index, "ip": 0, "op": 3, "st": 0,
        "ks": {"p": {"k": [x, y]}, "r": {"k": 0}},
        "sw": width, "sh": height, "sc": "#ff0000"
    })
}

fn check(layers: Value, assets: Value, visible: impl Fn(usize, usize) -> bool) {
    let animation = json!({
        "fr": 2, "ip": 0, "op": 3, "w": 64, "h": 32, "layers": layers, "assets": assets
    });
    let animation = Lottie::parse(animation.to_string()).unwrap();
    let tree = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
        {animation.render_at(0.0)}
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
        let expected = if visible(x, y) {
            [255, 0, 0, 255]
        } else {
            [0; 4]
        };
        assert_eq!(*pixel, expected, "at ({x}, {y})");
    }
}

#[test]
fn hidden_matte_can_be_shared_without_drawing_the_source() {
    let mut matte = solid(19, 8, 0, 20, 32);
    matte["hd"] = json!(true);
    let mut top = solid(1, 0, 0, 64, 8);
    top["tt"] = json!(1);
    top["tp"] = json!(19);
    let mut inverse = solid(2, 0, 12, 64, 8);
    inverse["tt"] = json!(2);
    inverse["tp"] = json!(19);
    check(json!([matte, top, inverse]), json!([]), |x, y| match y {
        0..8 => (8..28).contains(&x),
        12..20 => !(8..28).contains(&x),
        _ => false,
    });
}

#[test]
fn hidden_matte_above_its_target_can_have_a_matte_in_an_asset() {
    let mut inner = solid(1, 10, 0, 16, 32);
    inner["hd"] = json!(true);
    let mut outer = solid(2, 0, 0, 18, 32);
    outer["hd"] = json!(true);
    outer["tt"] = json!(1);
    let mut target = solid(3, 0, 0, 64, 32);
    target["tt"] = json!(1);
    let instance = json!({
        "ty": 0, "ind": 1, "refId": "nested", "ip": 0, "op": 3, "st": 0,
        "w": 64, "h": 32, "ks": {"p": {"k": [0, 0]}, "r": {"k": 0}}
    });
    check(
        json!([instance]),
        json!([{"id": "nested", "layers": [inner, outer, target]}]),
        |x, _| (10..18).contains(&x),
    );
}
