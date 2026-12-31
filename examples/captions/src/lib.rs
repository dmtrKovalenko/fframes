//! A small captions example: one media track, four presets and a typed word highlight. The
//! last two seconds wrap Thai, which has no spaces between words (feature `thai`).
use fframes::captions::{CaptionCue, CaptionMode, CaptionRect, CaptionTrack, Captions};
use fframes::{
    AudioMap, BreakLinesOpts, Duration, FFramesContext, FontQuery, Frame, Svgr, Video,
    include_media_dir, svgr,
};

include_media_dir!(pub struct CaptionMedia, "examples/captions/media");

const THAI: &str = "วันนี้อากาศดีมากเราจะไปเที่ยวทะเลกันที่จังหวัดชลบุรีตอนบ่ายแล้วค่อยกลับบ้านตอนเย็น";
const THAI_START: f64 = 8.0;

#[derive(serde::Deserialize)]
#[serde(tag = "effect", rename_all = "kebab-case")]
enum Highlight {
    Underline { color: String },
    Circle { color: String },
}

pub struct CaptionVideo {
    modes: [Captions; 4],
    thai: Captions,
}

impl Default for CaptionVideo {
    fn default() -> Self {
        let thai = CaptionTrack::new([CaptionCue::text(THAI_START, 10.0, THAI)])
            .expect("the cue has a valid time");
        Self {
            thai: Captions::new(thai, CaptionRect::new(460.0, 640.0, 1000.0, 300.0))
                .font("IBM Plex Sans Thai", 58)
                .font_weight(500),
            modes: [
                (CaptionMode::Highlight, 90.0, 230.0),
                (CaptionMode::Karaoke, 1010.0, 230.0),
                (CaptionMode::Reveal, 90.0, 660.0),
                (CaptionMode::Word, 1010.0, 660.0),
            ]
            .map(|(mode, x, y)| {
                Captions::from_media("speech.json", CaptionRect::new(x, y, 820.0, 240.0))
                    .font("DM Sans", 58)
                    .font_weight(500)
                    .mode(mode)
                    .active_fill("#77e6cf")
                    .upcoming_fill("#64748b")
                    .outline("#0c1423", 2.0)
            }),
        }
    }
}

impl Video for CaptionVideo {
    const FPS: usize = 30;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(10.0)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::none()
    }

    fn render_frame<'a>(&'a self, mut frame: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        if f64::from(frame.seconds()) >= THAI_START {
            return self.thai_wrapping(&mut frame, ctx);
        }

        // Native, embedded and browser loading use the same cached metadata.
        // Each type decodes only on first access; no registration or per-frame JSON parse.
        let highlight = self.modes[0].highlight_with(&mut frame, ctx, |word, text| {
            let decoration = match word.word.metadata.typed::<Highlight>() {
                Some(Highlight::Underline { color }) => svgr!(
                    <path d={format!("M 0 {} H {}", word.height() - 3.0, word.width())}
                        stroke={color.as_str()} stroke-width="4" stroke-linecap="round" />
                ),
                Some(Highlight::Circle { color }) => svgr!(
                    <ellipse cx={word.width() / 2.0} cy={word.height() / 2.0}
                        rx={word.width() / 2.0 + 10.0} ry={word.height() / 2.0 + 5.0}
                        fill="none" stroke={color.as_str()} stroke-width="3" />
                ),
                None => Svgr::empty(),
            };
            // The scope is borrowed and text is owned: neither needs cloning.
            svgr!(<g>{decoration}{text}</g>)
        });
        let karaoke = self.modes[1].render(&mut frame, ctx);
        let reveal = self.modes[2].render(&mut frame, ctx);
        let word = self.modes[3].render(&mut frame, ctx);
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080">
                <rect width="1920" height="1080" fill="#0c1423" />
                <path d="M 960 180 V 980 M 70 570 H 1850" stroke="#253248" stroke-width="2" />
                <g font-family="DM Sans" font-weight="500" fill="#f4f7fb">
                    <text x="90" y="110" font-size="54">"One transcript, four treatments"</text>
                    <g font-size="26" fill="#91a3b9">
                        <text x="90" y="210">"HIGHLIGHT + TYPED WORD EFFECTS"</text>
                        <text x="1010" y="210">"KARAOKE"</text>
                        <text x="90" y="640">"REVEAL"</text>
                        <text x="1010" y="640">"WORD"</text>
                    </g>
                </g>
                {highlight}{karaoke}{reveal}{word}
            </svg>
        )
    }
}

impl CaptionVideo {
    fn thai_wrapping<'a>(&'a self, frame: &mut Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let paragraph = frame.text_break_lines(
            ctx,
            THAI,
            BreakLinesOpts {
                font: FontQuery {
                    family: "IBM Plex Sans Thai",
                    size: 58,
                    weight: 500,
                    ..Default::default()
                },
                width: 1000,
                x: 460,
                y: 260,
                line_height: 1.4,
                fill: "#f4f7fb",
                ..Default::default()
            },
        );
        let captions = self.thai.render(frame, ctx);
        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1920 1080">
                <rect width="1920" height="1080" fill="#0c1423" />
                // The width that the text has to stay in.
                <path d="M 460 120 V 960 M 1460 120 V 960" stroke="#253248" stroke-width="2" />
                <g font-family="DM Sans" font-weight="500" font-size="26" fill="#91a3b9">
                    <text x="460" y="170">"THAI PARAGRAPH"</text>
                    <text x="460" y="620">"THAI CAPTIONS"</text>
                </g>
                {paragraph}{captions}
            </svg>
        )
    }
}
