//! Run the same example with the Skia backends available to the workspace.

#[path = "../../../fframes/examples/paper_light/app.rs"]
mod app;

fn main() -> std::process::ExitCode {
    app::run(fframes_skia_renderer::cli::SkiaRenderers::default())
}
