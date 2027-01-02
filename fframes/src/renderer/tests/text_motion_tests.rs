use crate::{animation::Easing, *};

struct LetterReveal;

impl Video for LetterReveal {
    const WIDTH: usize = 144;
    const HEIGHT: usize = 80;
    const FPS: usize = 30;
    const BACKGROUND_COLOR: Color = Color::TRANSPARENT;

    fn duration(&self) -> Duration<'_> {
        Duration::Frames(4)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let title = |text: &'static str| svgr!(<text x="8" y="60" font-family="DM Sans" font-size="56" fill="white">{text}</text>);
        let text = if frame.index == 0 {
            title("fi")
        } else {
            let stagger = Stagger::new(0.1);
            let fade = timeline!(at 0.0 => 0.1, animate 0.0_f32 => 1.0, Easing::Linear);
            title("fine").map_letters(ctx, |letter, outline| {
                let delay = stagger.delay(letter.index, letter.count);
                let opacity = frame.animate_delayed(&fade, delay);
                svgr!(<g opacity={opacity}>{outline}</g>)
            })
        };
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="144" height="80">{text}</svg>)
    }
}

#[test]
fn a_staggered_reveal_shows_the_fi_ligature_in_one_step() {
    let folder = MediaDirectory::read_folder(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../examples/hello-world/media"
    ))
    .unwrap();
    let media = folder.process_media_source().unwrap();
    let options = RenderOptions {
        media: Some(&media),
        ..Default::default()
    };
    let mut preview = Previewer::new(&LetterReveal, &options).unwrap();
    let mut renderer = CpuFrameRenderer::default();
    let ligature = preview.render(0, &mut renderer).unwrap();
    let first_step = preview.render(3, &mut renderer).unwrap();
    assert!(ligature.pixels.iter().any(|&channel| channel != 0));
    assert!(first_step.pixels == ligature.pixels);
}
