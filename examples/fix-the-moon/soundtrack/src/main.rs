//! Makes the soundtrack of "fix the moon" from recorded samples.
//!
//! `fix-the-moon-soundtrack SAMPLES OUTPUT [SCENE ...]` writes `music.flac` and
//! `effects.flac` into the folder OUTPUT. With names of effect scenes it writes only those.

mod action;
mod band;
mod birds;
#[path = "../../src/clock.rs"]
#[allow(dead_code)]
mod clock;
mod dsp;
mod effects;
mod foley;
mod master;
mod midi;
mod mix;
mod mixer;
mod orchestra;
mod sample;
mod score;
mod space;
mod wings;

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use crate::sample::{Library, Stereo};

/// The peak that the sum of both files may reach, in dBTP.
const CEILING: f32 = -1.2;

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let (Some(samples), Some(output)) = (args.next(), args.next()) else {
        eprintln!("usage: fix-the-moon-soundtrack SAMPLES OUTPUT [SCENE ...]");
        return ExitCode::from(2);
    };
    match run(
        &Library::new(PathBuf::from(samples)),
        &PathBuf::from(output),
        &args.collect::<Vec<_>>(),
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

fn run(lib: &Library, output: &std::path::Path, only: &[String]) -> Result<(), String> {
    std::fs::create_dir_all(output)
        .map_err(|e| format!("can not make {}: {e}", output.display()))?;
    let started = Instant::now();
    let step = |what: &str| eprintln!("{:5.1} s  {what}", started.elapsed().as_secs_f32());
    let spaces = mixer::Spaces::build();
    let effects = || {
        effects::play(lib, only)
            .ride(mix::effects)
            .finish(&spaces)
            .shape(|t| mix::hole(t) * mix::breath(t))
    };
    if !only.is_empty() {
        let sound = effects();
        println!("{}", master::table(&sound, &mix::SCENES));
        report(lib);
        return master::write_flac(&output.join("effects.flac"), &sound, 2);
    }
    let music = || {
        let band = band::Band::load(lib);
        score::play(lib, &band)
            .ride(mix::music)
            .finish(&spaces)
            .shape(|t| score::hole(t) * mix::breath(t))
    };
    let (mut music, mut effects) = rayon::join(music, effects);
    step("played");
    let sum = add(&music, &effects);
    println!(
        "music\n{}\neffects\n{}",
        master::table(&music, &mix::SCENES),
        master::table(&effects, &mix::SCENES)
    );
    let gain = master::limiter(&sum, CEILING, 0.12);
    for sound in [&mut music, &mut effects] {
        for x in [&mut sound.l, &mut sound.r] {
            for (i, (v, g)) in x.iter_mut().zip(&gain).enumerate() {
                *v *= g * mix::curtain(i as f32 / dsp::SR);
            }
        }
    }
    let sum = add(&music, &effects);
    println!(
        "both\n{}\n{}",
        master::table(&sum, &mix::SCENES),
        master::limited(&gain, &mix::SCENES)
    );
    println!(
        "integrated {:.1} LUFS, true peak {:.1} dBTP",
        master::integrated(&sum),
        master::true_peak(&sum)
    );
    report(lib);
    master::write_flac(&output.join("music.flac"), &music, 1)?;
    master::write_flac(&output.join("effects.flac"), &effects, 2)?;
    step("written");
    Ok(())
}

fn report(lib: &Library) {
    for problem in lib.problems() {
        eprintln!("problem: {problem}");
    }
}

fn add(a: &Stereo, b: &Stereo) -> Stereo {
    let sum = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a + b).collect();
    Stereo {
        l: sum(&a.l, &b.l),
        r: sum(&a.r, &b.r),
        lead: 0.0,
    }
}
