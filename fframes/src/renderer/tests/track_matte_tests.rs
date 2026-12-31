use crate::{Lottie, LottieError, SvgrRasterizer, cpu::CpuSvgrRasterizer, svgr};
use serde_json::{Value, json};

fn solid(index: usize, x: i32, y: i32, width: u32, height: u32) -> Value {
    json!({
        "ty": 1, "ind": index, "ip": 0, "op": 3, "st": 0,
        "ks": {"p": {"k": [x, y]}, "r": {"k": 0}},
        "sw": width, "sh": height, "sc": "#ff0000"
    })
}

fn parse(layers: Value, assets: Value) -> Result<Lottie, LottieError> {
    Lottie::parse(
        json!({
            "fr": 2, "ip": 0, "op": 3, "w": 64, "h": 32,
            "layers": layers, "assets": assets
        })
        .to_string(),
    )
}

fn check(animation: &Lottie, seconds: f32, visible: impl Fn(usize, usize) -> bool) {
    let tree = svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="64" height="32">
        {animation.render_at(seconds)}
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
        assert_eq!(*pixel, expected, "at ({x}, {y}) at {seconds}s");
    }
}

#[test]
fn hidden_matte_can_be_shared_without_drawing_the_source() {
    let mut matte = solid(19, 0, 0, 20, 32);
    matte["hd"] = json!(true);
    matte["parent"] = json!(33);
    let mut parent = solid(33, 8, 0, 64, 32);
    parent["hd"] = json!(true);
    let mut top = solid(1, 0, 0, 64, 8);
    top["tt"] = json!(1);
    top["tp"] = json!(19);
    let mut inverse = solid(2, 0, 12, 64, 8);
    inverse["tt"] = json!(2);
    inverse["tp"] = json!(19);
    let mut other = solid(3, 32, 24, 12, 8);
    other["td"] = json!(1);
    let mut bottom = solid(4, 0, 24, 64, 8);
    bottom["tt"] = json!(1);
    let scene = parse(
        json!([matte, parent, top, inverse, other, bottom]),
        json!([]),
    )
    .unwrap();
    check(&scene, 0.0, |x, y| match y {
        0..8 => (8..28).contains(&x),
        12..20 => !(8..28).contains(&x),
        24..32 => (32..44).contains(&x),
        _ => false,
    });
}

#[test]
fn previous_hidden_matte_keeps_its_active_range_in_an_asset() {
    let mut matte = solid(1, 12, 0, 12, 32);
    matte["hd"] = json!(true);
    matte["td"] = json!(1);
    matte["ip"] = json!(1);
    matte["op"] = json!(2);
    let mut target = solid(2, 0, 0, 64, 32);
    target["tt"] = json!(1);
    let scene = parse(
        json!([{
            "ty": 0, "ind": 1, "refId": "nested", "ip": 0, "op": 3, "st": 0,
            "w": 64, "h": 32, "ks": {"p": {"k": [0, 0]}, "r": {"k": 0}}
        }]),
        json!([{"id":"nested", "layers": [matte, target]}]),
    )
    .unwrap();
    check(&scene, 0.0, |_, _| false);
    check(&scene, 0.5, |x, _| (12..24).contains(&x));
    check(&scene, 1.0, |_, _| false);
}

#[test]
fn explicit_hidden_matte_is_not_reused_by_a_nonadjacent_target() {
    let mut hidden = solid(2, 0, 0, 12, 32);
    hidden["hd"] = json!(true);
    hidden["td"] = json!(1);
    let empty = json!({
        "ty": 3, "ind": 3, "ip": 0, "op": 3,
        "ks": {"p": {"k": [0, 0]}, "r": {"k": 0}}
    });
    let mut top = solid(4, 0, 0, 64, 8);
    top["tt"] = json!(2);
    let mut bottom = solid(5, 0, 12, 64, 8);
    bottom["tt"] = json!(1);
    bottom["tp"] = json!(2);
    let scene = parse(json!([hidden, empty, top, bottom]), json!([])).unwrap();
    check(&scene, 0.0, |x, y| match y {
        0..8 => true,
        12..20 => x < 12,
        _ => false,
    });
}

#[test]
fn hidden_matte_chain_is_only_used_by_enabled_targets() {
    let mut inner = solid(1, 10, 0, 16, 32);
    inner["hd"] = json!(true);
    let mut outer = solid(2, 0, 0, 18, 32);
    outer["hd"] = json!(true);
    outer["tt"] = json!(1);
    let mut top = solid(3, 0, 0, 64, 8);
    top["tt"] = json!(1);
    top["tp"] = json!(2);
    let mut disabled = solid(4, 48, 24, 8, 8);
    disabled["tt"] = json!(0);
    disabled["tp"] = json!(2);
    let scene = parse(json!([inner, outer, top, disabled]), json!([])).unwrap();
    check(&scene, 0.0, |x, y| {
        y < 8 && (10..18).contains(&x) || y >= 24 && (48..56).contains(&x)
    });
}

#[test]
fn hidden_group_supports_split_positions_and_rejects_split_rotation() {
    let mut hidden = json!({
        "ty": 4, "ind": 1, "ip": 0, "op": 3, "hd": true,
        "ks": {"p": {"k": [0, 0]}, "r": {"k": 0}},
        "shapes": [{"ty": "gr", "it": [{"ty": "gr", "it": [
            {"ty": "rc", "d": 1, "p": {"k": [0, 0]}, "s": {"k": [12, 10]}, "r": {"k": 0}},
            {"ty": "fl", "c": {"k": [1, 1, 1, 1]}, "o": {"k": 100}, "r": 1},
            {"ty": "tr", "p": {"s": true, "x": {"k": 20}, "y": {"k": 12}}}
        ]}]}]
    });
    let mut target = solid(2, 0, 0, 64, 32);
    target["tt"] = json!(1);
    let scene = parse(json!([hidden, target]), json!([])).unwrap();
    check(&scene, 0.0, |x, y| {
        (14..26).contains(&x) && (7..17).contains(&y)
    });

    let mut rotation = json!({
        "x": {"k": 0}, "y": {"k": 0}, "z": {"k": 0}, "or": {"k": [0, 0, 0]}
    });
    for extra_key in [false, true] {
        if extra_key {
            rotation["k"] = json!(0);
        }
        hidden["shapes"][0]["it"][0]["it"][2]["r"] = rotation.clone();
        let error = parse(json!([hidden, target]), json!([])).unwrap_err();
        assert!(error.to_string().contains("split rotation"));
        let unused = parse(json!([hidden]), json!([])).unwrap();
        check(&unused, 0.0, |_, _| false);
    }
}

#[test]
fn invalid_and_missing_matte_references_do_not_reveal_hidden_layers() {
    let mut hidden = solid(1, 0, 0, 64, 32);
    hidden["hd"] = json!(true);
    let mut ordinary = solid(2, 0, 0, 8, 8);
    ordinary["tp"] = json!(1);
    let mut missing = solid(3, 16, 0, 8, 8);
    missing["tt"] = json!(1);
    missing["tp"] = json!(999);
    let scene = parse(json!([hidden, ordinary, missing]), json!([])).unwrap();
    check(&scene, 0.0, |x, y| {
        y < 8 && (x < 8 || (16..24).contains(&x))
    });

    ordinary["tt"] = json!(1);
    hidden["tt"] = json!(1);
    hidden["tp"] = json!(2);
    assert!(parse(json!([hidden, ordinary]), json!([])).is_err());
    hidden["tp"] = json!(1);
    assert!(parse(json!([hidden]), json!([])).is_err());
}
