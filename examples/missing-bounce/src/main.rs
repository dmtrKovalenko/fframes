#![recursion_limit = "256"]
use fframes::{
    AudioMap,
    AudioTimestamp::{Eof, Second},
    AudioTrack, Duration, EncoderOptions, FFramesContext, Frame, MediaDirectory, RenderOptions,
    Svgr, Video, YuvMatrix,
    animation::SpringRuntime,
    svgr,
};
use std::{fmt::Write, process::ExitCode};
mod drawing;
mod lesson;
mod sound;
use drawing::*;

const CODE_ON: f64 = 5.64;
const CODE_OFF: f64 = 13.9;
const MEDIA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/media");
const ORDER: [usize; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
// Lock picture timing to the reference edit, independent of the narrator's WAV format.
const TAKE_SECONDS: [f64; 9] = [
    24.34, 19.84, 11.34, 19.08, 14.99, 14.07, 17.25, 13.63, 19.17,
];
const OFFSET: [f64; 9] = [0., 0.56, 4.49, 0.45, 0.55, 2.26, 1.65, 3.17, 0.47];
const RATE: f64 = (1.2_f32 as f64) / 2.;
fn freq() -> f64 {
    (2. - RATE * RATE).sqrt()
}
fn peak() -> f64 {
    1000. * 1f64.hypot(RATE / freq())
}
fn bound(t: f64) -> f64 {
    peak() * (-RATE * t).exp()
}
fn wave(t: f64) -> f64 {
    -(freq() * t - (RATE / freq()).atan()).cos()
}
fn safe() -> f64 {
    (peak() / 5.).ln() / RATE
}

#[derive(Debug)]
struct Lesson {
    spring: SpringRuntime,
    samples: Vec<f64>,
    limited: Vec<f64>,
    start: [f64; 9],
    end: [f64; 9],
    files: [String; 9],
    seconds: f64,
}
impl Lesson {
    fn new() -> Self {
        let files = std::array::from_fn(|i| format!("line{i}.wav"));
        let mut start = [0.; 9];
        let mut end = [0.; 9];
        let mut time = 0.02;
        for n in ORDER {
            start[n] = time;
            time += TAKE_SECONDS[n];
            end[n] = time;
            time += if n == 8 { 1.9 } else { 0.08 };
        }
        Self {
            files,
            start,
            end,
            seconds: time,
            spring: SpringRuntime::new(1., 2., 1.2),
            limited: include_str!("../limited-px.txt")
                .lines()
                .map(|s| s.parse().unwrap())
                .collect(),
            samples: include_str!("../remotion-px.txt")
                .lines()
                .map(|line| line.parse().unwrap())
                .collect(),
        }
    }
    fn p(&self, x: f64) -> f64 {
        f64::from(self.spring.solve(&(x as f32)))
    }
    fn rest(&self) -> f64 {
        self.spring.get_duration().into()
    }
    fn subtitles(&self) -> String {
        let mut result = String::new();
        for (idx, line) in include_str!("../lines.txt").lines().enumerate() {
            let n = idx + 1;
            let mut fields = line.splitn(4, ' ');
            let i: usize = fields.next().unwrap().parse().unwrap();
            let shift = self.start[i] - OFFSET[i];
            let a = shift + fields.next().unwrap().parse::<f64>().unwrap();
            let b = shift + fields.next().unwrap().parse::<f64>().unwrap();
            let s = fields.next().unwrap();
            let stamp = |v: f64| {
                let m = (v * 1000.).round() as usize;
                format!("00:{:02}:{:02},{:03}", m / 60000, m / 1000 % 60, m % 1000)
            };
            let s = s.trim().replace('~', "\n");
            if idx > 0 {
                result.push('\n');
            }
            writeln!(&mut result, "{n}\n{} --> {}\n{s}", stamp(a), stamp(b)).unwrap();
        }
        result
    }
}
impl Video for Lesson {
    const FPS: usize = 60;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    fn duration(&self) -> Duration<'_> {
        Duration::Frames((self.seconds * 60.).ceil() as usize)
    }
    fn audio(&self) -> AudioMap<'_> {
        let mut tracks = Vec::new();
        for i in ORDER {
            tracks.push(
                AudioTrack::new(&self.files[i], Second(self.start[i] as f32)..Eof)
                    .highpass(65.)
                    .normalize_lufs(-17.)
                    .voice(),
            );
        }
        tracks.push(AudioTrack::new("score.wav", Second(0.)..Eof).normalize_lufs(-35.));
        AudioMap::from(tracks)
    }
    fn render_frame<'a>(&'a self, f: Frame, ctx: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = f.index as f64 / f.fps as f64;
        let mut c = Canvas::default();
        let scene = self
            .start
            .partition_point(|start| *start <= t)
            .saturating_sub(1);
        let u = t - self.start[scene] + OFFSET[scene];
        self.picture(&mut c, scene, u);
        let screenshot = if scene == 1 || (scene == 0 && (CODE_ON..CODE_OFF).contains(&u)) {
            let (file, w, h, x, y) = if scene == 0 {
                ("code.png", 960., 500., 80., 202.)
            } else if u < 14.58 {
                ("rem.png", 870., 392., 85., 248.)
            } else {
                ("ani.png", 1035., 448., 55., 237.)
            };
            ctx.get_image(file)
                .map(|img| svgr!(<image x={x} y={y} width={w} height={h} href={img.href()}/>))
        } else {
            None
        };
        svgr!(<svg xmlns="http://www.w3.org/2000/svg" width="1920" height="1080" viewBox="0 0 1600 900">
            <rect width="1600" height="900" fill="#090e16"/>
            {c.0}{screenshot}
        </svg>)
    }
}
fn main() -> ExitCode {
    let video = Lesson::new();
    match std::env::args().nth(1).as_deref() {
        Some("subs") => {
            print!("{}", video.subtitles());
            return ExitCode::SUCCESS;
        }
        Some("score") => {
            sound::score(&video);
            return ExitCode::SUCCESS;
        }
        Some("cues") => {
            for i in ORDER {
                println!("{i}: {:.2}..{:.2}", video.start[i], video.end[i]);
            }
            println!("length {:.3}, duration {:.9}", video.seconds, video.rest());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let folder = MediaDirectory::read_folder(MEDIA).expect("media");
    let media = folder.process_media_source().expect("decode");
    let options = RenderOptions {
        media: Some(&media),
        default_font: "STIX Two Text",
        video_encoder_options: EncoderOptions {
            preferred_encoder: Some("libx264"),
            color_matrix: YuvMatrix::Bt709,
            codec_params: Some(&[("crf", "15"), ("preset", "fast")]),
            gop_size: 120,
            segment_frames: Some(180),
            ..Default::default()
        },
        audio_encoder_options: EncoderOptions {
            bitrate: Some(224000),
            sample_rate: 48000,
            ..Default::default()
        },
        audio_mix: fframes::AudioMixOptions {
            limiter: Some(fframes::LimiterOptions {
                ceiling_db: -1.6,
                ..Default::default()
            }),
            ..Default::default()
        },
        ..Default::default()
    };
    let cli = fframes::cli::new(&video, options);
    #[cfg(feature = "preview")]
    let cli = cli.preview(fframes_native_player::cli_preview);
    cli.run()
}
