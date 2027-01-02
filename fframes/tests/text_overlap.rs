#![cfg(all(feature = "cli", not(target_arch = "wasm32")))]

use std::{process::ExitCode, sync::Arc};

use clap::Parser;
use fframes::{
    AudioMap, Duration, DynamicMediaProvider, FFramesContext, Frame, RawFontData, RenderOptions,
    Svgr, Video, cli, svgr,
};

struct Labels;

impl Video for Labels {
    const FPS: usize = 30;
    const WIDTH: usize = 320;
    const HEIGHT: usize = 80;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(6)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame(&self, _: Frame, _: &FFramesContext) -> Svgr<'_> {
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="320" height="80" font-family="DM Sans" font-size="32">
                <text x="10" y="45">"Frame rate"</text>
                <text x="120" y="45">"30 fps"</text>
            </svg>
        )
    }
}

#[test]
fn inspect_warns_after_two_tenths_of_a_second_of_overlapping_labels() {
    let media = DynamicMediaProvider::default().with_font(RawFontData {
        file_name: "DMSans-Medium.ttf".into(),
        data: Arc::new(include_bytes!(
            "../../cargo-fframes/templates/DMSans-Medium.ttf"
        )),
    });
    let inspect = |range| {
        let args = cli::Cli::<cli::NoArgs>::try_parse_from([
            "video",
            "inspect",
            range,
            "--text-overlap",
            "--fail-on",
            "warning",
        ])
        .unwrap();
        let options = RenderOptions {
            media: Some(&media),
            ..Default::default()
        };
        cli::new(&Labels, options).args(args).run()
    };

    assert_eq!(inspect("0..5"), ExitCode::SUCCESS);
    assert_eq!(inspect("0..6"), ExitCode::from(2));
}
