//! A moving paper boat under a procedural sky. Render a still from the workspace root.
//!
//! ```sh
//! cargo run --release -p fframes --example paper_light --features cli,compile-time-svgtree,ray-query -- --native-rays frame 2s
//! ```
//!
//! Use `3d` instead of `ray-query` and omit `--native-rays` to run on the CPU.
//! Add `videotoolbox` on macOS for hardware H.264 encoding.

// Within the fframes package, svgr! resolves these names at the crate root.
use fframes::{Svgr, lazy_static, usvgr};

mod app;

fn main() -> std::process::ExitCode {
    app::run(fframes::cli::NoRenderers)
}
