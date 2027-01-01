//! Render a contact sheet with
//! `cargo run -p hello-world-example --example text_motion -- strip -n 6 --columns 3`.
use std::process::ExitCode;

use fframes::{
    AudioMap, Duration, FFramesContext, Frame, RenderOptions, Stagger, StaggerFrom,
    StaticMediaProvider, Svgr, Transform, Video, animation::Easing, cli, svgr, timeline,
};
use fframes_skia_renderer::cli::SkiaRenderers;
use hello_world_example::HelloWorldMedia;

#[derive(Debug)]
struct TextMotion;

impl Video for TextMotion {
    const FPS: usize = 30;
    const WIDTH: usize = 960;
    const HEIGHT: usize = 540;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(2.)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> Svgr<'_> {
        let rise = timeline!(at 0.0 => 0.55, animate 0.0_f32 => 1.0, Easing::EaseOut);
        let letter_delay = Stagger::new(0.07).from(StaggerFrom::Center);
        let letters = svgr!(<text x="282" y="123" font-family="DM Sans" font-size="94">
            "The fine print"
        </text>)
        .map_letters(ctx, |letter, _| {
            let delay = letter_delay.delay(letter.index, letter.count);
            let p = frame.animate_delayed(&rise, delay);
            letter.mask_text(svgr!(<rect x="-1" y={(letter.height + 2.) * (1. - p) - 1.}
                width={letter.width + 2.} height={letter.height + 2.}/>))
        });

        let word_delay = Stagger::new(0.12);
        let words = svgr!(<text x="282" y="303" font-family="DM Sans" font-size="84">
            "moves with you"
        </text>)
        .map_words(ctx, |word, outline| {
            let delay = word_delay.delay(word.index, word.count);
            let p = frame.animate_delayed(&rise, 0.25 + delay);
            let slide = Transform::translate(0., (word.height + 1.) * (1. - p));
            word.clip(svgr!(<g transform={slide}>{outline}</g>))
        });

        let line_delay = Stagger::new(0.18);
        let lines = svgr!(<text font-family="DM Sans" font-size="58">
            <tspan x="282" y="437">"even when it"</tspan>
            <tspan x="282" y="496">"wraps around."</tspan>
        </text>)
        .map_lines(ctx, |line, outline| {
            let delay = line_delay.delay(line.index, line.count);
            let p = frame.animate_delayed(&rise, 0.6 + delay);
            let slide = Transform::translate(0., (line.height + 1.) * (1. - p));
            line.clip(svgr!(<g transform={slide}>{outline}</g>))
        });

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width={Self::WIDTH} height={Self::HEIGHT}>
                <rect width="960" height="540" fill="#17192b"/>
                <rect y="180" width="960" height="180" fill="#f6f2e9"/>
                <rect y="360" width="960" height="180" fill="#ffd56a"/>
                <g font-family="JetBrains Mono" font-size="18" fill="#17192b">
                    <text x="48" y="96" fill="#ffd56a">"01 / LETTERS"</text>
                    <text x="48" y="276">"02 / WORDS"</text>
                    <text x="48" y="456">"03 / LINES"</text>
                </g>
                <g fill="#f6f2e9">{letters}</g>
                <g fill="#17192b">{words}{lines}</g>
            </svg>
        )
    }
}

fn main() -> ExitCode {
    let media = HelloWorldMedia::prepare().expect("bundled fonts");
    cli::new(
        &TextMotion,
        RenderOptions {
            media: Some(&media),
            ..Default::default()
        },
    )
    .preview(fframes_native_player::cli_preview)
    .renderers(SkiaRenderers::default())
    .run()
}
