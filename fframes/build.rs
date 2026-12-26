/// The Thai word lists of `src/line_break/dictionary.rs`, deflated: 1.5 MB of text in 0.3 MB.
#[cfg(feature = "thai-dictionary")]
fn pack_thai_words() {
    let mut words = String::new();
    for path in ["src/line_break/words_th.txt", "src/line_break/extra_th.txt"] {
        println!("cargo:rerun-if-changed={path}");
        words.push_str(&std::fs::read_to_string(path).expect(path));
        words.push('\n');
    }

    let out_dir = std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR");
    std::fs::write(
        std::path::Path::new(&out_dir).join("thai_words.deflate"),
        miniz_oxide::deflate::compress_to_vec(words.as_bytes(), 10),
    )
    .expect("OUT_DIR is writable");
}

fn main() {
    #[cfg(feature = "thai-dictionary")]
    pack_thai_words();

    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if (target_os == "macos" || target_os == "ios")
        && std::env::var_os("CARGO_FEATURE_VIDEOTOOLBOX").is_none()
        && std::env::var_os("CARGO_FEATURE_PREVIEW_VIDEOTOOLBOX").is_none()
    {
        println!(
            "cargo:warning=\x1B[1m⚠️  WARNING: Apple target arch without videotoolbox enabled ⚠️\x1B[0m"
        );
        println!(
            "cargo:warning=To leverage hardware acceleration of encoding/decoding it is strongly recommended to enable the \"videotoolbox\" feature. To enable videotoolbox, add \"videotoolbox\" to the `fframes` dependency features list in your Cargo.toml"
        );
    }
}
