#![cfg(feature = "renderer")]

#[test]
fn fonts_lists_the_bundled_inter_weights_in_order() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_conference_splash_screen_bin"))
        .args(["fonts", "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let weights: Vec<_> = report["fonts"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|face| face["source"] == "media" && face["family"] == "Inter 24pt")
        .map(|face| face["weight"].as_u64().unwrap())
        .collect();
    assert_eq!(weights, [400, 700]);
}
