// A sparse set of soft struck notes. Their own partials decay exponentially.
use super::{Lesson, MEDIA};
use std::{f64::consts::TAU, io::Write};
pub fn score(v: &Lesson) {
    let rate = 24000u32;
    let mut audio = vec![0.0; (v.seconds * rate as f64) as usize];
    let motifs = [
        [50, 57, 64, 69, 74],
        [45, 57, 64, 68, 73],
        [47, 54, 61, 66, 73],
        [43, 55, 59, 66, 71],
    ];
    for (j, (n, t)) in [
        (0, 0.2),
        (0, 5.71),
        (0, 13.88),
        (0, 18.85),
        (1, 1.),
        (1, 14.8),
        (2, 8.18),
        (3, 4.8),
        (3, 14.85),
        (4, 0.7),
        (4, 7.3),
        (5, 4.5),
        (5, 11.4),
        (6, 1.71),
        (6, 8.),
        (6, 16.6),
        (7, 9.75),
        (8, 1.0),
        (8, 8.9),
        (8, 15.),
    ]
    .into_iter()
    .enumerate()
    {
        let chord = motifs[if j == 19 { 0 } else { (j + 2) % 4 }];
        for (k, &note) in chord.iter().enumerate() {
            let start = ((v.start[n] + t - super::OFFSET[n] + [0., 0.24, 0.62, 1.48, 2.19][k])
                * rate as f64) as usize;
            let pitch = 440. * 2_f64.powf((note - 69) as f64 / 12.);
            for (i, sample) in audio
                .iter_mut()
                .skip(start)
                .take(rate as usize * 12)
                .enumerate()
            {
                let t = i as f64 / rate as f64;
                let phase = TAU * t * pitch;
                let fundamental = phase.sin() + 0.40 * (phase * 1.0019).sin();
                let upper = 0.23 * (phase * 2.003).sin()
                    + 0.13 * (phase * 4.017).sin()
                    + 0.07 * (phase * 6.09).sin();
                let attack = 1. - (-t * 80.).exp();
                *sample += 0.095
                    * [1., 0.60, 0.48, 0.63, 0.50][k]
                    * attack
                    * (fundamental * (-t * (0.43 + 0.06 * k as f64)).exp()
                        + upper * (-1.9 * t).exp());
            }
        }
    }
    let bytes = (audio.len() * 2) as u32;
    let mut f =
        std::io::BufWriter::new(std::fs::File::create(format!("{MEDIA}/score.wav")).unwrap());
    for b in [
        b"RIFF".as_slice(),
        &(36 + bytes).to_le_bytes(),
        b"WAVEfmt ",
        &16u32.to_le_bytes(),
        &[1, 0, 1, 0],
        &rate.to_le_bytes(),
        &(rate * 2).to_le_bytes(),
        &[2, 0, 16, 0],
        b"data",
        &bytes.to_le_bytes(),
    ] {
        f.write_all(b).unwrap();
    }
    for (i, s) in audio.iter().enumerate() {
        let fade = ((audio.len() - i) as f64 / (1.5 * rate as f64)).min(1.);
        f.write_all(&((s * fade * 32767.) as i16).to_le_bytes())
            .unwrap();
    }
}
