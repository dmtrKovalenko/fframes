//! Seven: one evening, one flock of starlings, one shot.
//!
//! No bird sees the whole flock. Each one watches the seven birds around it, and the shape
//! in the sky is all that comes of it. The simulation in [`flock`] works the same way.

mod birds;
mod camera;
mod drawing;
pub mod flock;
pub mod math;
mod scenery;
pub mod score;
mod wires;

use std::sync::OnceLock;

use fframes::{
    AudioMap,
    AudioTimestamp::{Eof, Second},
    AudioTrack, Color, Duration, FFramesContext, Frame, Svgr, Transform, Video, include_media_dir,
    media::ImageData,
    svgr,
};
use kurbo::{BezPath, Point};
use rayon::prelude::*;

use crate::{
    birds::{Manner, Plumage},
    camera::Camera,
    drawing::{Layer, color, data, mix, rgb},
    flock::{BIRDS, Flock, Pose, SEVEN},
    math::{V3, hermite3, lerp, ramp, settle, v3},
    scenery::Palette,
    score::{BAR, FIRST_SONG, LANDINGS, SECONDS, STRIKES, TAKEOFF, landing},
};

include_media_dir!(pub struct SevenMedia, "examples/murmuration/media", stereo);

/// The thread from a bird to a bird it watches has the color of the sun.
const THREAD: drawing::Rgb = rgb(0xd9_3a2b);
/// A bird this wide or wider, in pixels, is drawn as a portrait.
const NEAR: f32 = 74.0;

#[derive(Debug)]
pub struct Seven {
    flock: OnceLock<Flock>,
    grain: OnceLock<ImageData<'static>>,
}

impl Seven {
    pub fn new() -> Self {
        Self {
            flock: OnceLock::new(),
            grain: OnceLock::new(),
        }
    }

    /// The simulation runs when the first frame needs it, not for `--help`.
    fn flock(&self) -> &Flock {
        self.flock.get_or_init(Flock::new)
    }
}

impl Default for Seven {
    fn default() -> Self {
        Self::new()
    }
}

impl Video for Seven {
    const FPS: usize = 60;
    const WIDTH: usize = 1920;
    const HEIGHT: usize = 1080;
    const BACKGROUND_COLOR: Color = Color::BLACK;

    fn duration(&self) -> Duration<'_> {
        Duration::Seconds(SECONDS)
    }

    fn audio(&self) -> AudioMap<'_> {
        AudioMap::from([AudioTrack::new("seven.flac", Second(0.)..Eof)])
    }

    fn render_frame<'a>(&'a self, frame: Frame, _: &FFramesContext<'a, '_>) -> Svgr<'a> {
        let t = frame.seconds();
        let flock = self.flock();
        let camera = Camera::new(flock, t);
        let colors = Palette::at(t);
        let grain = self.grain.get_or_init(scenery::grain_image);
        // The film ends like it began: it opens from and closes to the dark of the paper.
        let dark = ramp(SECONDS - 2.2, SECONDS - 0.3, t);

        svgr!(
            <svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1920 1080"
                 width={Self::WIDTH} height={Self::HEIGHT}>
                {scenery::sky(&camera, &colors)}
                {scenery::stars(&camera, t)}
                {scenery::sun(&camera, &colors, t)}
                {scenery::clouds(&camera, &colors, t)}
                {scenery::wisps(&camera, t)}
                {scenery::land(&camera, &colors, t)}
                {scenery::wires_and_pole(&camera, &colors, t)}
                {self.birds(&camera, &colors, t)}
                {singers(&camera, &colors, t)}
                {words(&colors, t)}
                <image href={grain.href()} x="0" y="0" width="1920" height="1080" />
                <rect width="1920" height="1080" fill="#070a17" opacity={dark} />
            </svg>
        )
    }
}

fn plumage(colors: &Palette) -> Plumage {
    Plumage {
        ink: colors.ink,
        light: colors.light,
        speckle: mix(colors.cloud, colors.sky[2], 0.3),
    }
}

impl Seven {
    /// The flock, the threads and the falcon.
    fn birds(&self, camera: &Camera, colors: &Palette, t: f32) -> Layer {
        const LAYERS: usize = 4;
        if t < TAKEOFF {
            return Layer::empty();
        }
        let flock = self.flock();
        if t < 10.5 {
            // One bird on its way up.
            let pose = path_pose(flock::first_bird, t.max(TAKEOFF + 0.02));
            return self.one(camera, colors, &pose, t, 0);
        }

        // Far, middle and near birds: the farther, the closer to the color of the air.
        let center = flock.center(t).z;
        let grow = 1.0 + 0.34 * ramp(24.0, 32.0, t);
        let (marks, mut portraits) = (0..BIRDS)
            .into_par_iter()
            .fold(
                || (vec![BezPath::new(); LAYERS], Vec::new()),
                |(mut marks, mut portraits), i| {
                    if let Some(pose) = flock.pose(i, t)
                        && let Some((p, scale)) = camera.project(pose.at)
                        && (-260.0..2180.0).contains(&p.x)
                        && (-260.0..1340.0).contains(&p.y)
                    {
                        if scale * 0.38 > NEAR {
                            portraits.push((i, pose));
                        } else {
                            let layer = (pose.at.z - center) / 26.0 + 0.5;
                            let layer = (layer.clamp(0.0, 0.999) * LAYERS as f32) as usize;
                            birds::mark(&mut marks[layer], camera, &pose, t, i as u32 * 97, grow);
                        }
                    }
                    (marks, portraits)
                },
            )
            .reduce(
                || (vec![BezPath::new(); LAYERS], Vec::new()),
                |(mut a, mut pa), (b, pb)| {
                    for (a, b) in a.iter_mut().zip(b) {
                        a.extend(b);
                    }
                    pa.extend(pb);
                    (a, pa)
                },
            );
        portraits.sort_by(|a, b| b.1.at.z.total_cmp(&a.1.at.z));

        let far_birds: Layer = marks
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, path)| !path.elements().is_empty())
            .map(|(k, path)| {
                let haze = [0.0, 0.08, 0.18, 0.30][k];
                svgr!(<path d={data(path)} fill={color(colors.haze(haze))} />)
            })
            .collect();
        let falcon = flock.falcon(t).map(|(at, velocity)| {
            let dive = STRIKES
                .iter()
                .map(|s| ramp(s - 1.5, s - 0.7, t) * ramp(s + 0.8, s + 0.15, t))
                .fold(0.0, f32::max);
            birds::falcon(camera, at, velocity, t, dive, colors.ink)
        });
        let near_birds: Layer = portraits
            .iter()
            .map(|(i, pose)| self.one(camera, colors, pose, t, *i))
            .collect();
        svgr!(
            {far_birds}
            {falcon}
            {self.threads(camera, t)}
            {near_birds}
        )
    }

    fn one(&self, camera: &Camera, colors: &Palette, pose: &Pose, t: f32, i: usize) -> Layer {
        let Some((_, scale)) = camera.project(pose.at) else {
            return Layer::empty();
        };
        if scale * 0.38 > NEAR {
            // A bird that almost touches the camera dissolves.
            let opacity = ramp(0.35, 0.8, pose.at.z - camera.at.z);
            birds::portrait(camera, pose, t, i as u32 * 97, plumage(colors), opacity)
        } else {
            let mut path = BezPath::new();
            birds::mark(&mut path, camera, pose, t, i as u32 * 97, 1.0);
            svgr!(<path d={data(&path)} fill={color(colors.ink)} />)
        }
    }

    /// Who watches whom. The seven threads of the first bird swing like strings when they
    /// are drawn, then the threads run on through the flock.
    fn threads(&self, camera: &Camera, t: f32) -> Layer {
        const FADE: f32 = 26.2;
        if !(score::THREADS..FADE + 2.4).contains(&t) {
            return Layer::empty();
        }
        let flock = self.flock();
        let mut thin = BezPath::new();
        let mut thick = BezPath::new();
        let mut knots = Vec::new();
        for thread in &flock.threads {
            if t < thread.at {
                continue;
            }
            let (Some(a), Some(b)) = (flock.pose(thread.from, t), flock.pose(thread.to, t)) else {
                continue;
            };
            let length = (b.at - a.at).length();
            if thread.hop > 1 && length > 6.0 {
                continue;
            }
            let (Some((p, s)), Some((q, _))) = (camera.project(a.at), camera.project(b.at)) else {
                continue;
            };
            let first = thread.hop == 1;
            let drawn = settle(thread.at, thread.at + if first { 0.34 } else { 0.4 }, t);
            let q = p.lerp(q, f64::from(drawn));
            let side = q - p;
            let n = kurbo::Vec2::new(-side.y, side.x) / side.hypot().max(1.0);
            let age = t - thread.at;
            let swing = if first {
                0.045 * (-age * 1.9).exp() * (age * 34.0).sin() * s
            } else {
                0.0
            };
            // The line is a little loose.
            let middle =
                p.midpoint(q) + n * f64::from(swing) + kurbo::Vec2::new(0.0, side.hypot() * 0.05);
            let path = if first { &mut thick } else { &mut thin };
            path.move_to(p);
            path.quad_to(middle, q);
            if first {
                knots.push((q, drawn, age));
            }
        }
        let fade = ramp(FADE + 2.4, FADE, t);
        let scale = flock
            .pose(0, t)
            .and_then(|p| camera.project(p.at))
            .map_or(14.0, |p| p.1);
        let knots: Layer = knots
            .into_iter()
            .map(|(q, drawn, age)| {
                let ring = settle(0.0, 0.9, age - 0.2);
                let radius = 0.012 * scale + 0.10 * scale * ring;
                svgr!(
                    <circle cx={q.x} cy={q.y} r={(0.0068 * scale * drawn).max(0.1)} fill={color(THREAD)} />
                    <circle cx={q.x} cy={q.y} r={radius} fill="none" stroke={color(THREAD)}
                            stroke-width={(0.0035 * scale).max(0.3)} opacity={(1.0 - ring) * 0.8} />
                )
            })
            .collect();
        svgr!(
            <g opacity={fade}>
                <path d={data(&thin)} fill="none" stroke={color(THREAD)} stroke-opacity="0.72"
                      stroke-width={(0.0042 * scale).clamp(0.75, 2.6)} stroke-linecap="round" />
                <path d={data(&thick)} fill="none" stroke={color(THREAD)}
                      stroke-width={(0.0052 * scale).clamp(1.0, 5.0)} stroke-linecap="round" />
                {knots}
            </g>
        )
    }
}

/// The pose of a bird that follows `path`.
fn path_pose(path: impl Fn(f32) -> V3, t: f32) -> Pose {
    const H: f32 = 0.05;
    let (a, b, c) = (path(t - H), path(t), path(t + H));
    Pose {
        at: b,
        velocity: (c - a) * (0.5 / H),
        acceleration: (c - b * 2.0 + a) * (1.0 / (H * H)),
        alarm: 0.0,
    }
}

/// The way of bird `i` back to its place on the wires.
fn homecoming(i: usize, t: f32) -> V3 {
    let end = landing(i);
    let long = if i == 6 { 3.4 } else { 2.3 };
    let seat = wires::perch(i, end);
    let side = if i.is_multiple_of(2) { 1.0 } else { -1.0 };
    let start = seat
        + if i == 6 {
            v3(-13.0, 5.5, 26.0)
        } else {
            v3(-6.5 + 1.2 * side, 3.6 + 0.5 * i as f32, 15.0 + i as f32)
        };
    let u = ((t - end + long) / long).min(1.0);
    // It comes in fast and brakes over the wire.
    let u = 1.0 - (1.0 - u).powf(1.45);
    hermite3(
        start,
        v3(9.0, -5.0, -9.0),
        seat + v3(0.0, 0.055, 0.0),
        v3(3.0, 1.5, -5.0),
        u,
    )
}

/// The birds on the wires: one at the start, seven at the end.
fn singers(camera: &Camera, colors: &Palette, t: f32) -> Layer {
    let coat = plumage(colors);
    let sing =
        |at: f32, long: f32| ramp(at - 0.05, at + 0.06, t) * ramp(at + long, at + long * 0.55, t);
    let sit = |i: usize, manner: Manner| {
        let (feet, scale) = camera.project(wires::perch(i, t))?;
        Some(birds::perched(feet, scale, t, i as u32 * 97, manner, coat))
    };
    if t < TAKEOFF {
        let song = FIRST_SONG
            .iter()
            .map(|&at| sing(at, 0.75))
            .fold(0.0, f32::max);
        let jump = ramp(TAKEOFF - 0.45, TAKEOFF - 0.12, t);
        let look = if song > 0.05 {
            0.0
        } else {
            birds::glance(t, 5) * (1.0 - jump)
        };
        let manner = Manner {
            song,
            look,
            crouch: jump - 0.9 * ramp(TAKEOFF - 0.12, TAKEOFF, t),
            flutter: ramp(TAKEOFF - 0.1, TAKEOFF, t),
        };
        return svgr!({ sit(6, manner) });
    }
    if t < LANDINGS - 4.0 {
        return Layer::empty();
    }
    (0..SEVEN)
        .filter_map(|i| {
            let at = landing(i);
            let age = t - at;
            if age < 0.0 {
                if t < at - 3.4 {
                    return None;
                }
                let mut pose = path_pose(|t| homecoming(i, t), t.min(at - 0.06));
                // The body rises to the vertical before it touches the wire.
                let brake = ramp(at - 0.5, at - 0.05, t);
                pose.velocity = pose
                    .velocity
                    .normalize()
                    .lerp(v3(0.55, 1.1, -0.25), brake * 0.8);
                pose.acceleration = V3::ZERO;
                pose.at = homecoming(i, t);
                let (_, scale) = camera.project(pose.at)?;
                return Some(if scale * 0.38 > NEAR {
                    let near = ramp(0.35, 0.8, pose.at.z - camera.at.z);
                    birds::portrait(camera, &pose, t, i as u32 * 97, coat, near)
                } else {
                    let mut path = BezPath::new();
                    birds::mark(&mut path, camera, &pose, t, i as u32 * 97, 1.0);
                    svgr!(<path d={data(&path)} fill={color(coat.ink)} />)
                });
            }
            // It lands on its own note, and everybody looks when the last one comes.
            let song = sing(at + 0.08, if i == 6 { 1.9 } else { 0.62 });
            let wait = ramp(landing(5) + 1.0, landing(5) + 1.5, t)
                * ramp(landing(6) + 2.4, landing(6) + 1.8, t);
            let calm = birds::glance(t, i as u32 * 31 + 2) * 0.9;
            let manner = Manner {
                song,
                look: if song > 0.05 {
                    0.0
                } else {
                    lerp(calm, -0.35, wait)
                },
                crouch: 0.85 * (-age * 4.2).exp() * (age * 13.0).cos(),
                flutter: ramp(0.42, 0.05, age),
            };
            sit(i, manner)
        })
        .collect()
}

/// One line of the story.
struct Line {
    from: f32,
    to: f32,
    text: &'static str,
    at: Point,
    size: f32,
    /// 0 dark ink, 1 pale ink.
    pale: f32,
    /// Birds or bright water behind the words.
    crowded: bool,
}

const LINES: [Line; 6] = [
    Line {
        from: 6.1,
        to: 9.5,
        text: "Seven",
        at: Point::new(150.0, 600.0),
        size: 250.0,
        pale: 0.0,
        crowded: false,
    },
    Line {
        from: 11.0,
        to: 14.6,
        text: "No starling sees the flock.",
        at: Point::new(150.0, 930.0),
        size: 66.0,
        pale: 0.0,
        crowded: false,
    },
    Line {
        from: 15.7,
        to: 20.4,
        text: "It watches seven neighbours.",
        at: Point::new(150.0, 930.0),
        size: 66.0,
        pale: 0.0,
        crowded: false,
    },
    Line {
        from: 21.3,
        to: 25.3,
        text: "They each watch seven more.",
        at: Point::new(150.0, 930.0),
        size: 66.0,
        pale: 0.0,
        crowded: true,
    },
    Line {
        from: 7.0 * BAR,
        to: 8.0 * BAR + 0.6,
        text: "Nobody leads.",
        at: Point::new(150.0, 1012.0),
        size: 66.0,
        pale: 1.0,
        crowded: true,
    },
    Line {
        from: 17.0 * BAR,
        to: 200.0,
        text: "Seven is enough.",
        at: Point::new(1210.0, 1012.0),
        size: 66.0,
        pale: 1.0,
        crowded: false,
    },
];

/// Letters appear one after the other, like ink that soaks into the paper.
fn words(colors: &Palette, t: f32) -> Layer {
    LINES
        .iter()
        .filter(|line| (line.from..line.to).contains(&t))
        .map(|line| {
            let ink = color(mix(colors.ink, rgb(0xf6_e7cc), line.pale));
            let out = ramp(line.to, line.to - 0.6, t);
            let step = if line.size > 100.0 { 0.11 } else { 0.028 };
            let letters: Vec<Layer> = line
                .text
                .chars()
                .enumerate()
                .map(|(k, c)| {
                    let start = line.from + k as f32 * step;
                    let opacity = ramp(start, start + 0.7, t);
                    svgr!(<tspan fill-opacity={opacity}>{c.to_string()}</tspan>)
                })
                .collect();
            // Birds fly behind the words: a breath of sky around them keeps them readable.
            let halo: Layer = if line.crowded {
                let shown = ramp(line.from + 0.2, line.from + 1.6, t) * 0.17;
                let air = color(if line.pale > 0.5 {
                    colors.land[2]
                } else {
                    colors.sky[2]
                });
                [58.0, 46.0, 35.0, 25.0, 16.0, 8.0]
                    .into_iter()
                    .map(|width: f32| {
                        svgr!(
                            <text x={line.at.x} y={line.at.y} font-family="IM FELL Double Pica" font-size={line.size}
                                  fill="none" stroke={air} stroke-width={width} stroke-linejoin="round"
                                  opacity={shown}>{line.text}</text>
                        )
                    })
                    .collect()
            } else {
                Layer::empty()
            };
            let drift = Transform::translate(f64::from((t - line.from) * 1.5), 0.0);
            svgr!(
                <g transform={drift} opacity={out}>
                    {halo}
                    <text x={line.at.x} y={line.at.y} font-family="IM FELL Double Pica" font-size={line.size}
                          fill={ink}>{letters}</text>
                </g>
            )
        })
        .collect()
}
