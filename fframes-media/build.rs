fn main() {
    // ffmpeg-sys-fframes also supports older system headers, e.g. on docs.rs.
    // FFmpeg 8 can return the mosaic but lacks AVRawColorParams.
    for version in ["8_0", "9_0"] {
        println!("cargo:rustc-check-cfg=cfg(ffmpeg_{version})");
        if std::env::var(format!("DEP_FFMPEG_FFMPEG_{version}")).as_deref() == Ok("true") {
            println!("cargo:rustc-cfg=ffmpeg_{version}");
        }
    }
}
