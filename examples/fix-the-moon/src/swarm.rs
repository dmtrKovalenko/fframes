//! 117,649 birds. Where each of them is follows from its number and the time, so that
//! every frame can be painted on its own.

use std::sync::LazyLock;

use crate::{
    bird::Plumage,
    clock::{COMPLETE, LEVELS},
    light::stroke::Stroke,
    math::{V3, hash, hermite3, lerp, settle, spread, track, v3},
    stage::ROOT,
};

/// Every bird calls seven more.
pub const SEVEN: usize = 7;
/// How many birds a level of the tree has: 1, 7, 49, 343, 2,401, 16,807, 117,649.
pub const fn count(level: usize) -> usize {
    SEVEN.pow(level as u32)
}
pub const TOP: usize = 6;

/// The light of the seven families. Together they are white.
pub const FAMILIES: [[f32; 3]; SEVEN] = [
    [1.00, 0.52, 0.06],
    [1.00, 0.17, 0.10],
    [1.00, 0.12, 0.42],
    [0.52, 0.17, 1.00],
    [0.12, 0.30, 1.00],
    [0.04, 0.68, 0.95],
    [0.16, 0.85, 0.30],
];

/// What a bird of a family wears.
pub fn plumage(family: usize) -> Plumage {
    colored(FAMILIES[family])
}

/// What a bird wears whose light has the color `c`.
pub fn colored(c: [f32; 3]) -> Plumage {
    Plumage {
        breast: c,
        belly: c.map(|v| lerp(v, 0.85, 0.45)),
        back: std::array::from_fn(|i| 0.045 + 0.07 * c[i] + [0.0, 0.02, 0.07][i]),
        tips: c.map(|v| lerp(v, 0.9, 0.25)),
    }
}

/// A place in the grown tree, with the root in the origin.
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub at: V3,
    /// Where the branch that ends here points.
    pub ahead: V3,
    pub long: f32,
}

/// The nodes of every level. The parent of node `j` is `j / 7` one level below.
pub static TREE: LazyLock<Vec<Vec<Node>>> = LazyLock::new(|| {
    let mut levels = vec![vec![Node {
        at: V3::ZERO,
        ahead: V3::UP,
        long: 34.0,
    }]];
    // The seven boughs leave the trunk one above the other.
    levels.push(
        (0..SEVEN)
            .map(|i| {
                let turn = i as f32 * 2.399_963 + 0.6;
                let high = lerp(21.0, 33.0, (i as f32 * 0.618).fract());
                let wide = lerp(13.0, 5.0, (high - 21.0) / 12.0);
                let out = v3(turn.cos(), 0.0, turn.sin());
                Node {
                    at: out * wide + V3::UP * high,
                    ahead: (out * 1.0 + V3::UP * lerp(0.55, 1.5, (high - 21.0) / 12.0)).normalize(),
                    long: 26.0,
                }
            })
            .collect(),
    );
    for (level, long) in [(2, 15.5), (3, 9.6), (4, 6.2), (5, 4.1), (6, 2.7)] {
        let parents = &levels[level - 1];
        let nodes = (0..count(level))
            .map(|j| {
                let parent = parents[j / SEVEN];
                let i = j % SEVEN;
                let id = j as u32 * 31 + level as u32 * 7_000_003;
                // One goes on, six leave to all sides.
                let lean = if i == 0 {
                    0.18 * hash(id)
                } else {
                    lerp(0.45, 1.12, hash(id))
                };
                let around = i as f32 * std::f32::consts::TAU / 6.0
                    + hash((id / 217) ^ 0x55) * 6.0
                    + 0.5 * spread(id ^ 1);
                let side = parent.ahead.side();
                let up = side.cross(parent.ahead);
                let out = side * around.cos() + up * around.sin();
                let mut ahead = parent.ahead * lean.cos() + out * lean.sin();
                // Twigs look for the light, and the lowest hang a little.
                ahead += V3::UP * lerp(0.10, 0.20, hash(id ^ 7));
                let ahead = ahead.normalize();
                let long = long * lerp(0.62, 1.25, hash(id ^ 2)) * if i == 0 { 1.15 } else { 1.0 };
                let bend = (parent.ahead + ahead * 1.6).normalize();
                Node {
                    at: parent.at + bend * long,
                    ahead,
                    long,
                }
            })
            .collect();
        levels.push(nodes);
    }
    levels
});

/// The point at `k` of the branch from the parent to node `j` of `level`, in the grown
/// tree.
#[inline]
pub fn branch(level: usize, j: usize, k: f32) -> V3 {
    let node = &TREE[level][j];
    let parent = &TREE[level - 1][j / SEVEN];
    if level == 1 {
        // The trunk: seven threads wound around each other.
        let turn = j as f32 * 2.399_963 + 0.6;
        let start = v3(0.0, 0.0, 0.0);
        let p = hermite3(start, V3::UP * 44.0, node.at, node.ahead * 20.0, k);
        let wind = 6.0 * k + turn;
        let wide = 0.9 * k * (1.0 - k) * 4.0 * (1.0 - 0.6 * k);
        return p + v3(wind.cos(), 0.0, wind.sin()) * wide;
    }
    hermite3(
        parent.at,
        parent.ahead * (node.long * 0.9),
        node.at,
        node.ahead * (node.long * 0.8),
        k,
    )
}

/// The family that node `j` of a level belongs to.
#[inline]
pub fn family(level: usize, j: usize) -> usize {
    if level == 0 { 0 } else { j / count(level - 1) }
}

/// The light of node `j`: its family, a little different in every branch.
#[inline]
pub fn light(level: usize, j: usize) -> [f32; 3] {
    let c = FAMILIES[family(level, j)];
    let id = (j / count(level.saturating_sub(3))) as u32;
    let next = FAMILIES[(family(level, j) + 1) % SEVEN];
    let mix = 0.35 * hash(id ^ 0x3131);
    std::array::from_fn(|i| lerp(c[i], next[i], mix) * lerp(0.75, 1.25, hash(j as u32 ^ 0x991)))
}

// ---- how it grows ----------------------------------------------------------------------

/// The first seven rise from the water.
pub const RISE: f32 = 39.375;

/// When the birds of a level leave their parents.
pub fn born(level: usize) -> f32 {
    if level < 2 { RISE } else { LEVELS[level - 2] }
}

/// How large the tree is at `t`. It grows with every level.
pub fn size(t: f32) -> f32 {
    track(
        &[
            (RISE, 0.030),
            (40.0, 0.062),
            (41.4, 0.105),
            (42.5, 0.118),
            (43.9, 0.205),
            (45.0, 0.228),
            (46.4, 0.375),
            (47.5, 0.410),
            (48.9, 0.640),
            (50.0, 0.690),
            (51.8, 0.970),
            (COMPLETE, 1.0),
        ],
        t,
    )
}

/// When bird `j` of a level leaves its parent.
pub fn called(level: usize, j: usize) -> f32 {
    born(level) + 0.55 * hash(j as u32 ^ 0x4242) + 0.35 * hash((j / SEVEN) as u32 ^ 0x4243)
}

/// How far node `j` of a level has come on its branch.
pub fn grown(level: usize, j: usize, t: f32) -> f32 {
    let start = called(level, j);
    settle(start, start + 1.15, t)
}

/// The tree sways a little, more at its tips.
fn sway(p: V3, t: f32) -> V3 {
    let k = p.y * 0.012;
    p + v3(
        (t * 0.9 + p.y * 0.05 + p.z * 0.03).sin() * k,
        (t * 1.3 + p.x * 0.11).sin() * k * 0.35,
        (t * 0.7 + p.x * 0.04).cos() * k,
    )
}

/// Where node `j` of a level is in the world.
pub fn leaf(level: usize, j: usize, t: f32) -> V3 {
    let k = if t > COMPLETE {
        1.0
    } else {
        grown(level, j, t)
    };
    place(branch(level, j, k), t)
}

pub fn place(p: V3, t: f32) -> V3 {
    ROOT + V3::UP * 0.22 + sway(p, t) * size(t)
}

// ---- far away --------------------------------------------------------------------------

/// A bird too far away for feathers: a small body of light and two wings that beat.
/// `flap` runs from -1 (down) to 1 (up), `span` is the length of one wing in meters.
#[inline]
pub fn glyph(
    out: &mut Vec<Stroke>,
    at: V3,
    ahead: V3,
    flap: f32,
    span: f32,
    radius: f32,
    color: [f32; 3],
) {
    let side = ahead.cross(V3::UP).normalize();
    let up = side.cross(ahead);
    let raise = up * (span * (0.10 + 0.72 * flap));
    let wing = color.map(|c| c * 0.55);
    let tip = color.map(|c| c * 0.10);
    for s in [-1.0, 1.0] {
        out.push(Stroke {
            a: at,
            b: at + side * (s * span * (1.0 - 0.30 * flap.abs())) - ahead * (span * 0.22) + raise,
            radius: [radius, radius * 0.6],
            color: [wing, tip],
            ends: [None; 2],
        });
    }
    out.push(Stroke::line(
        at - ahead * (span * 0.30),
        at + ahead * (span * 0.22),
        radius * 1.3,
        color,
    ));
}
