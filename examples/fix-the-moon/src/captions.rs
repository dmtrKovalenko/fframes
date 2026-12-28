//! The log of the job: one small line in the corner that says what the picture means.

use fframes::{Svgr, svgr};

use crate::{
    clock::{
        ASSEMBLY, BLACK, BURST, CALL, CAUGHT, CHIRP, CLICK, FALTER, HOME, HUSH, IGNITION, LEVELS,
        REVEAL, SNAP, STREAM, answer,
    },
    math::{ramp, unit},
    plan::{PIECES, TEAMS, left_over, placed},
    swarm::{SEVEN, count},
};

/// One line of the log at one moment.
struct Note {
    /// It is typed on from here, and fades out before the end.
    from: f32,
    to: f32,
    text: String,
    /// The color of the light in front of it.
    light: &'static str,
}

const WORKS: &str = "#ff9a3c";
const FAILED: &str = "#ff4f7e";
const HEALED: &str = "#ffd76a";

/// `117649` as `117,649`.
fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn agents(n: usize) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{} agent{s}", thousands(n))
}

/// How many birds there are while the first one sings and the tree grows.
fn hired(t: f32) -> usize {
    LEVELS.iter().rposition(|at| t >= *at).map_or_else(
        || (0..SEVEN).filter(|i| t >= answer(*i) + 0.06).count().max(1),
        |level| count(level + 2),
    )
}

fn note(t: f32) -> Option<Note> {
    let line = |from: f32, to: f32, light: &'static str, text: String| {
        (from..to).contains(&t).then_some(Note {
            from,
            to,
            text,
            light,
        })
    };
    let merged = || format!("{} of {} pieces merged", placed(t), PIECES.len());
    line(CHIRP + 0.5, REVEAL + 1.3, WORKS, agents(1))
        .or_else(|| {
            line(
                19.4,
                22.2,
                WORKS,
                format!("1 moon, {} pieces", PIECES.len()),
            )
        })
        .or_else(|| line(SNAP + 0.75, 34.75, FAILED, "too big for one agent".into()))
        .or_else(|| line(CALL + 0.06, BURST - 0.1, WORKS, agents(hired(t))))
        .or_else(|| line(57.6, 59.75, WORKS, format!("1 plan, {} teams", TEAMS.len())))
        .or_else(|| {
            line(
                STREAM + 0.4,
                62.65,
                WORKS,
                "every agent gets one small piece".into(),
            )
        })
        .or_else(|| {
            line(
                FALTER + 0.25,
                CAUGHT - 0.1,
                FAILED,
                "agent 41,172 lost its thread".into(),
            )
        })
        .or_else(|| line(CAUGHT, 74.4, WORKS, "its neighbours have it".into()))
        .or_else(|| line(ASSEMBLY + 0.62, HUSH - 0.1, WORKS, merged()))
        .or_else(|| line(HUSH + 0.7, CLICK - 0.75, WORKS, "1 piece left".into()))
        .or_else(|| line(CLICK, IGNITION - 0.02, HEALED, merged()))
        .or_else(|| {
            // One after the other becomes a star, until the first one is alone again.
            line(96.9, HOME + 2.2, HEALED, agents(left_over(t)))
        })
}

/// The line in the lower left corner.
pub fn log<'a>(t: f32) -> Svgr<'a> {
    const LETTERS_PER_SECOND: f32 = 48.0;
    let Some(note) = note(t) else {
        return Svgr::empty();
    };
    let typed = ((t - note.from) * LETTERS_PER_SECOND) as usize + 1;
    let text: String = note.text.chars().take(typed).collect();
    let seen = 1.0 - ramp(note.to - 0.22, note.to, t);
    // The light breathes, and flickers when something is wrong.
    let pulse = if note.light == FAILED {
        if ((t * 7.0) as u32).is_multiple_of(2) {
            1.0
        } else {
            0.25
        }
    } else {
        0.72 + 0.28 * (t * 5.0).sin()
    };
    svgr!(
        <g opacity={seen}>
            <defs>
                <radialGradient id="dark" cx="0.5" cy="0.5" r="0.5">
                    <stop offset="0" stop-color="#02060a" stop-opacity="0.62" />
                    <stop offset="0.55" stop-color="#02060a" stop-opacity="0.34" />
                    <stop offset="1" stop-color="#02060a" stop-opacity="0" />
                </radialGradient>
            </defs>
            <ellipse cx="330" cy="978" rx="560" ry="112" fill="url(#dark)" />
            <circle cx="104" cy="977" r="7" fill={note.light} opacity={pulse} />
            <text x="130" y="988" font-family="JetBrains Mono" font-size="31" fill="#eef3f5">
                {text}
            </text>
        </g>
    )
}

/// The end card.
pub fn card<'a>(t: f32) -> Svgr<'a> {
    if t < BLACK + 0.3 {
        return Svgr::empty();
    }
    let seen = unit(BLACK + 0.3, BLACK + 0.65, t) * (1.0 - ramp(119.4, 119.9, t));
    let below = unit(BLACK + 1.1, BLACK + 1.5, t) * (1.0 - ramp(119.4, 119.9, t));
    svgr!(
        <g font-family="JetBrains Mono" text-anchor="middle">
            <text x="960" y="535" font-size="38" fill="#eef3f5" opacity={seen}>
                "1 prompt · 117,649 agents · 1 moon"
            </text>
            <text x="960" y="598" font-size="24" fill="#7d8a92" opacity={below}>
                "every pixel painted by fframes, in Rust"
            </text>
        </g>
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{clock::SECONDS, plan::BIRDS};

    #[test]
    fn numbers_read_well() {
        assert_eq!(thousands(7), "7");
        assert_eq!(thousands(343), "343");
        assert_eq!(thousands(BIRDS), "117,649");
        assert_eq!(agents(1), "1 agent");
        assert_eq!(agents(2401), "2,401 agents");
    }

    #[test]
    fn the_swarm_grows_and_ends_with_one() {
        assert_eq!(hired(CALL), 1);
        assert_eq!(hired(39.0), SEVEN);
        assert_eq!(hired(LEVELS[0]), 49);
        assert_eq!(hired(LEVELS[4]), BIRDS);
        assert_eq!(left_over(96.0), BIRDS);
        assert_eq!(left_over(SECONDS), 1);
    }

    #[test]
    fn every_piece_is_merged_by_the_last_click() {
        assert_eq!(placed(CLICK - 0.01), PIECES.len() - 1);
        assert_eq!(placed(CLICK), PIECES.len());
    }

    #[test]
    fn lines_fit_and_have_time_to_be_read() {
        let mut t = 0.0;
        while t < SECONDS {
            if let Some(note) = note(t) {
                assert!(note.text.len() < 40, "{}", note.text);
                assert!(note.to - note.from > 0.9, "{}", note.text);
            }
            t += 0.05;
        }
    }
}
