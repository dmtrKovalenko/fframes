use fframes::{
    AudioMap, Color, FFramesContext, Frame, Video, animation::Easing, include_media_dir,
    params::ArgExt,
};

include_media_dir!(pub struct HelloWorldMedia, "examples/hello-world/media");

/// One input model for the CLI, the live player and browser renders.
#[derive(Debug, Clone, clap::Args)]
pub struct HelloWorldArgs {
    /// The text after "Hello".
    #[arg(long, default_value = "Renderer!", global = true)]
    pub slug: String,
    /// Optional full greeting in place of "Hello <slug>".
    #[arg(long, global = true)]
    pub greeting: Option<String>,
    /// Heading size in pixels.
    #[arg(long, default_value_t = 150, global = true, slider(48.0..=200.0, 1.0))]
    pub size: u16,
    /// Heading color.
    #[arg(long, default_value = "#000000", global = true, color())]
    pub accent: String,
    /// Square color.
    #[arg(long, default_value = "#0000ff", global = true, color())]
    pub square: String,
    /// Square side length in pixels.
    #[arg(long, default_value_t = 200, global = true, slider(40.0..=200.0, 1.0))]
    pub square_size: u16,
    /// Show the current frame number and timestamp.
    #[arg(long, default_value_t = true, action = clap::ArgAction::Set, global = true)]
    pub show_timecode: bool,
}

#[derive(Debug)]
pub struct HelloWorldVideo<'a> {
    pub media: &'a HelloWorldMedia,
    pub args: HelloWorldArgs,
}

impl<'a> HelloWorldVideo<'a> {
    /// Build an example with the same validated defaults as the CLI.
    pub fn with_slug(media: &'a HelloWorldMedia, slug: &str) -> Self {
        let mut args = fframes::params::from_json::<HelloWorldArgs>("{}")
            .expect("valid Hello World parameter defaults");
        slug.clone_into(&mut args.slug);
        Self { media, args }
    }
}

impl Video for HelloWorldVideo<'_> {
    const FPS: usize = 30;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;

    fn duration(&self) -> fframes::Duration<'_> {
        fframes::Duration::Seconds(30.)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame(&self, frame: Frame, ctx: &FFramesContext) -> fframes::Svgr<'_> {
        let (prefix, text) = match &self.args.greeting {
            Some(greeting) => ("", greeting),
            None => ("Hello ", &self.args.slug),
        };
        let timecode = if self.args.show_timecode {
            fframes::svgr!(
                <text
                    id="timecode"
                    x="100"
                    y="440"
                    font-family="JetBrains Mono"
                    font-size="74"
                    font-weight="500"
                    fill="#3b5563"
                >
                    {format!("This frame index: {}, second: {:.2}", frame.index, frame.seconds())}
                </text>
            )
        } else {
            fframes::Svgr::empty()
        };
        fframes::svgr!(
            <svg
                xmlns="http://www.w3.org/2000/svg"
                viewBox="0 0 1920 1080"
                width={ctx.current_video_size.width}
                height={ctx.current_video_size.height}
            >
                <rect
                    width="1920"
                    height="1080"
                    fill={frame.animate(&fframes::timeline!(
                        at 0., animate Color::hex("#fff") => Color::hex("#f8fafc"), Easing::Linear,
                        at 5., animate Color::hex("#f8fafc") => Color::hex("#fff7ed"), Easing::Linear,
                        at 10., animate Color::hex("#fff7ed") => Color::hex("#fef2f2"), Easing::Linear,
                        at 15., animate Color::hex("#fef2f2") => Color::hex("#f7fee7"), Easing::Linear,
                        at 20., animate Color::hex("#f7fee7") => Color::hex("#ecfdf5"), Easing::Linear,
                        at 25. => 30., animate Color::hex("#ecfdf5") => Color::hex("#faf5ff"), Easing::Linear
                    ))}
                />

                // One SVG unit is one pixel at full resolution. Integer
                // endpoints keep the moving square on the pixel grid.
                <rect
                    id="square"
                    x={frame.animate(fframes::timeline!(
                        at 0., animate 400_i64 => 600, Easing::Linear,
                        at 2., animate 600 => 1150, Easing::Linear,
                        at 6. => 10., animate 1150 => 1710, Easing::Linear,
                    ))}
                    y={frame.animate(fframes::timeline!(
                        at 0., animate 400_i64 => 880, Easing::Linear,
                        at 2., animate 880 => 0, Easing::Linear,
                        at 6. => 10., animate 0 => 880, Easing::Linear,
                    ))}
                    width={self.args.square_size as usize}
                    height={self.args.square_size as usize}
                    fill={self.args.square.as_str()}
                />

                <text
                    id="greeting"
                    x="99"
                    y="300"
                    font-family="DM Sans"
                    font-size={self.args.size as usize}
                    fill={self.args.accent.as_str()}
                >
                    {prefix} {fframes::Svgr::text(text)}
                </text>
                {timecode}
            </svg>
        )
    }
}
