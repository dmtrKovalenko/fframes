use fframes::params::ArgExt;
use fframes::{
    AudioMap, Color, FFramesContext, Frame, Video, animation::Easing, include_media_dir,
};

include_media_dir!(pub struct HelloWorldMedia, "examples/hello-world/media");

const SIZE: u16 = 150;
const ACCENT: &str = "#000000";

#[derive(Debug, Clone, clap::Args)]
pub struct HelloWorldArgs {
    /// The text after "Hello".
    #[arg(long, default_value = "Renderer!", global = true)]
    pub slug: String,
    /// Heading size in pixels.
    #[arg(long, default_value_t = SIZE, global = true, slider(48.0..=200.0, 1.0))]
    pub size: u16,
    /// Heading color.
    #[arg(long, default_value = ACCENT, global = true, color())]
    pub accent: String,
}

#[derive(Debug)]
pub struct HelloWorldVideo<'a> {
    pub args: HelloWorldArgs,
    pub media: &'a HelloWorldMedia,
}

impl<'a> HelloWorldVideo<'a> {
    pub fn with_slug(media: &'a HelloWorldMedia, slug: &str) -> Self {
        Self {
            media,
            args: HelloWorldArgs {
                slug: slug.into(),
                size: SIZE,
                accent: ACCENT.into(),
            },
        }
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
                    width="200"
                    height="200"
                    fill="blue"
                />

                <text
                    x="99"
                    y="300"
                    font-family="DM Sans"
                    font-size={self.args.size as usize}
                    fill={self.args.accent.as_str()}
                >
                    "Hello " {fframes::Svgr::text(&self.args.slug)}
                </text>

                <text
                    x="100"
                    y="440"
                    font-family="JetBrains Mono"
                    font-size="74"
                    font-weight="500"
                    fill="#3b5563"
                >
                    {format!("This frame index: {}, second: {:.2}", frame.index, frame.seconds())}
                </text>
            </svg>
        )
    }
}
