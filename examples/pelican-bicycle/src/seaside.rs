//! Everything around the pelican: sky, sea, promenade, splash, dust and the lost feather.

use fframes::{Svgr, svgr};

use crate::{Camera, LEAP, WHEELIE, scrolled};

/// A stable pseudo random number in 0..1 for item `i`.
fn noise(i: i64) -> f64 {
    let x = (i as f64 * 127.1 + 11.7).sin() * 43_758.545;
    x - x.floor()
}

/// Items repeated every `step` pixels along a layer that has moved by `offset`, as
/// (index, x) of the visible ones. `margin` is how far an item reaches out of its cell.
fn repeated(step: f64, offset: f64, margin: f64) -> impl Iterator<Item = (i64, f64)> {
    let first = ((offset - margin) / step).floor() as i64;
    let last = ((offset + 1920. + margin) / step).ceil() as i64;
    (first..=last).map(move |i| (i, i as f64 * step - offset))
}

pub fn gradients() -> Svgr<'static> {
    svgr!(
        <defs>
            <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color="#4b4a8f" />
                <stop offset=".38" stop-color="#b2659a" />
                <stop offset=".72" stop-color="#f58e7c" />
                <stop offset="1" stop-color="#ffc98a" />
            </linearGradient>
            <linearGradient id="sea" x1="0" y1="0" x2="0" y2="1">
                <stop offset="0" stop-color="#e98c86" />
                <stop offset=".25" stop-color="#8a6aa3" />
                <stop offset="1" stop-color="#2f4f8a" />
            </linearGradient>
            <radialGradient id="glow">
                <stop offset="0" stop-color="#fff1c4" stop-opacity=".85" />
                <stop offset=".35" stop-color="#ffd08c" stop-opacity=".4" />
                <stop offset="1" stop-color="#ffb27a" stop-opacity="0" />
            </radialGradient>
        </defs>
    )
}

fn cloud(i: i64) -> Svgr<'static> {
    if i % 2 == 0 {
        svgr!(<path fill="#ffc3a6" opacity=".55" d="M0 0 C10 -26 60 -34 86 -18 C104 -54 176 -56 200 -20 C232 -40 286 -26 296 0 C250 10 60 12 0 0 Z" />)
    } else {
        svgr!(<path fill="#e79ab0" opacity=".5" d="M0 0 C40 -16 120 -20 170 -12 C230 -30 330 -22 380 0 C300 9 90 9 0 0 Z" />)
    }
}

fn sailboat() -> Svgr<'static> {
    svgr!(
        <path fill="#fff3df" d="M0 -8 L0 -74 C26 -54 40 -30 44 -8 Z" />
        <path fill="#ffb199" d="M-6 -8 L-6 -62 C-22 -44 -30 -26 -34 -8 Z" />
        <path fill="#5d3b6b" d="M-42 -4 L52 -4 C46 10 36 14 26 14 L-22 14 C-32 12 -38 6 -42 -4 Z" />
    )
}

fn palm(sway: f64) -> Svgr<'static> {
    svgr!(
        <path fill="none" stroke="#4a2f5a" stroke-width="26" d="M0 0 C-6 -170 8 -330 62 -470" />
        <path fill="none" stroke="#6d4470" stroke-width="7" d="M6 -20 C2 -170 16 -330 66 -462" />
        <g transform={format!("translate(62 -470) rotate({sway:.2})")}>
            <path fill="#2f4a5f" d="M0 0 C-70 -70 -170 -70 -232 14 C-160 -22 -80 -20 0 0 Z" />
            <path fill="#2f4a5f" d="M0 0 C70 -80 180 -70 236 22 C160 -24 80 -20 0 0 Z" />
            <path fill="#3b6470" d="M0 0 C-60 -120 -130 -146 -196 -118 C-120 -100 -60 -60 0 0 Z" />
            <path fill="#3b6470" d="M0 0 C40 -130 120 -160 190 -128 C116 -106 60 -64 0 0 Z" />
            <path fill="#2f4a5f" d="M0 0 C-70 -10 -132 50 -146 132 C-104 66 -60 30 0 0 Z" />
            <path fill="#2f4a5f" d="M0 0 C60 -10 128 40 148 124 C100 66 56 30 0 0 Z" />
            <circle cx="-10" cy="10" r="15" fill="#7a4a4c" />
            <circle cx="14" cy="14" r="15" fill="#93585a" />
        </g>
    )
}

pub fn behind(t: f64, camera: Camera) -> Svgr<'static> {
    let way = scrolled(t);
    let clouds: Vec<_> = repeated(520., way * 0.03 + t * 6., 400.)
        .map(|(i, x)| {
            let (y, s) = (90. + 250. * noise(i), 0.7 + 0.7 * noise(i + 50));
            svgr!(<g transform={format!("translate({x:.2} {y:.1}) scale({s:.4})")}>{cloud(i)}</g>)
        })
        .collect();
    // light of the sun on the water: wider and calmer towards the viewer
    let glitter: Vec<_> = (0..26)
        .map(|i| {
            let k = i as f64 / 25.;
            let y = 566. + 230. * k.powf(1.3);
            let wave = (t * (1.6 + noise(i)) + noise(i + 9) * 6.3).sin();
            let half = (26. + 120. * k) * (0.55 + 0.45 * wave);
            let x = 1330. + (noise(i + 31) - 0.5) * (60. + 170. * k);
            svgr!(<path fill="none" stroke="#ffe3ae" stroke-width={2.5 + 4. * k}
                opacity={0.4 + 0.35 * wave.abs()}
                d={format!("M{:.1} {y:.1}H{:.1}", x - half, x + half)} />)
        })
        .collect();
    let waves: Vec<_> = repeated(230., way * 0.35, 200.)
        .map(|(i, x)| {
            let y = 600. + 180. * noise(i);
            let dx = 10. * (t * 1.4 + i as f64).sin();
            svgr!(<path fill="none" stroke="#c98fb4" stroke-width="4" opacity=".45"
                d={format!("M{:.1} {y:.1}q22 -13 44 0q22 13 44 0", x + dx)} />)
        })
        .collect();
    let boats: Vec<_> = repeated(1500., way * 0.1 - 500., 100.)
        .map(|(i, x)| {
            let tilt = 3. * (t * 1.3 + i as f64).sin();
            svgr!(<g transform={format!("translate({x:.2} 584) rotate({tilt:.2})")}>{sailboat()}</g>)
        })
        .collect();
    let palms: Vec<_> = repeated(1050., way * 0.72 - 260., 320.)
        .map(|(i, x)| {
            let s = 0.95 + 0.25 * noise(i + 4);
            let sway = 2.5 * (t * 1.7 + i as f64 * 2.).sin();
            svgr!(<g transform={format!("translate({x:.2} 830) scale({s:.4})")}>{palm(sway)}</g>)
        })
        .collect();
    let posts: Vec<_> = repeated(170., way, 20.)
        .map(|(_, x)| {
            svgr!(<g transform={format!("translate({x:.2} 0)")}>
                <rect x="-8" y="704" width="16" height="112" rx="4" fill="#f4dccf" />
                <rect x="2" y="704" width="6" height="112" fill="#d3a9b4" />
                <circle cy="700" r="13" fill="#f4dccf" />
            </g>)
        })
        .collect();
    let joints: Vec<_> = repeated(340., way, 40.)
        .map(|(_, x)| svgr!(<path stroke="#a8748c" stroke-width="4" d={format!("M{x:.1} 818L{:.1} 846", x - 24.)} />))
        .collect();
    let dashes: Vec<_> = repeated(420., way, 240.)
        .map(|(_, x)| svgr!(<path fill="#ffdca8" d={format!("M{x:.1} 976h210l-14 16h-212Z")} />))
        .collect();

    svgr!(
        <g transform={camera.layer(0.04)}>
            <rect x="-60" y="-60" width="2040" height="1200" fill="url(#sky)" />
            <circle cx="1330" cy="470" r="430" fill="url(#glow)" />
            <circle cx="1330" cy="470" r="104" fill="#fff0c2" />
            {clouds}
        </g>
        <g transform={camera.layer(0.12)}>
            <g transform={format!("translate({:.2} 0)", -way * 0.05)}>
                <path fill="#a4648f" d="M-300 562 C-120 470 30 440 190 520 C280 470 420 430 560 562 Z M1500 562 C1660 500 1760 450 1900 505 C2040 460 2240 480 2500 562 Z" />
                <path fill="#87558a" d="M-300 562 C-160 520 -40 500 90 562 Z M1720 562 C1860 520 2000 500 2200 562 Z" />
            </g>
        </g>
        <g transform={camera.layer(0.2)}>
            <rect x="-300" y="560" width="2520" height="500" fill="url(#sea)" />
            {glitter}
            {boats}
        </g>
        <g transform={camera.layer(0.35)}>{waves}</g>
        <g transform={camera.layer(0.75)}>{palms}</g>
        <g transform={camera.layer(1.)}>
            <rect x="-400" y="812" width="2720" height="36" fill="#d79aa0" />
            {joints}
            <rect x="-400" y="846" width="2720" height="14" fill="#8a587e" />
            <rect x="-400" y="860" width="2720" height="500" fill="#5b4473" />
            <rect x="-400" y="860" width="2720" height="10" fill="#4a3764" />
            {dashes}
            {posts}
            <rect x="-400" y="716" width="2720" height="12" rx="6" fill="#ffe9da" />
            <rect x="-400" y="760" width="2720" height="9" rx="4" fill="#f4dccf" />
        </g>
    )
}

/// Agaves that pass between the camera and the road.
pub fn in_front(t: f64, camera: Camera) -> Svgr<'static> {
    let agaves: Vec<_> = repeated(1700., scrolled(t) * 1.6 - 1300., 300.)
        .map(|(i, x)| {
            let s = 0.9 + 0.35 * noise(i + 77);
            svgr!(<g transform={format!("translate({x:.2} 1130) scale({s:.4})")}>
                <path fill="#2b2148" d="M-20 0 C-120 -40 -200 -40 -260 -96 C-160 -84 -90 -70 -30 -30 C-90 -110 -130 -150 -140 -216 C-80 -160 -40 -110 -10 -50 C-20 -130 -10 -190 20 -250 C36 -180 36 -120 20 -50 C60 -120 100 -160 160 -196 C140 -130 100 -80 44 -28 C110 -70 180 -80 262 -80 C190 -36 120 -30 40 0 Z" />
            </g>)
        })
        .collect();
    svgr!(<g transform={camera.layer(1.4)}>{agaves}</g>)
}

/// Drops and rings where the fish leaves the water.
pub fn splash(t: f64) -> Svgr<'static> {
    let age = t - LEAP;
    if !(0. ..1.1).contains(&age) {
        return Svgr::empty();
    }
    let x = 1560. - (scrolled(t) - scrolled(LEAP)) * 0.35;
    let fade = (1. - age / 1.1).powf(0.7);
    let drops: Vec<_> = (0..16)
        .map(|i| {
            let vx = (noise(i) - 0.5) * 420.;
            let vy = -260. - 330. * noise(i + 40);
            let y = (690. + vy * age + 620. * age * age).min(700.);
            let r = (4. + 8. * noise(i + 80)) * fade;
            svgr!(<circle cx={x + vx * age} cy={y} r={r} fill="#ffe6d6" />)
        })
        .collect();
    let ring = |delay: f64| {
        let a = (age - delay).max(0.);
        svgr!(<ellipse cx={x} cy="694" rx={1. + 170. * a.sqrt()} ry={1. + 26. * a.sqrt()}
            fill="none" stroke="#ffe6d6" stroke-width="5" opacity={0.7 * fade} />)
    };
    svgr!({ring(0.)} {ring(0.16)} {drops})
}

/// Kicked up by the rear wheel when the wheelie starts.
pub fn dust(t: f64) -> Svgr<'static> {
    let puffs: Vec<_> = (0..18)
        .filter_map(|i| {
            let born = WHEELIE + i as f64 * 0.04;
            let age = (t - born) / 0.75;
            (0. ..1.).contains(&age).then(|| {
                let x = 655. + crate::travelled(born) - scrolled(t) - 40. * age;
                let y = 872. - (26. + 50. * noise(i)) * age;
                svgr!(<circle cx={x} cy={y} r={(16. + 40. * age.sqrt()) * (1. - age.powi(4))} />)
            })
        })
        .collect();
    // one cloud: the group fades, not each puff
    svgr!(<g fill="#f3cdb9" opacity=".45">{puffs}</g>)
}

/// All that is left at the end.
pub fn feather(t: f64) -> Svgr<'static> {
    let age = t - 9.9;
    if age < 0. {
        return Svgr::empty();
    }
    let swing = (age * 3.1).sin();
    let x = 880. + scrolled(12.) - scrolled(t) + 85. * swing;
    let y = 330. + 190. * age - 16. * (age * 6.2).cos();
    svgr!(
        <g transform={format!("translate({x:.2} {y:.2}) rotate({:.2})", 28. * swing - 20.)}
           opacity={(age * 5.).min(1.)}>
            <path fill="#fffaf2" d="M-62 8 C-40 -26 20 -30 66 -8 C36 16 -20 26 -62 8 Z" />
            <path fill="none" stroke="#c9b3c9" stroke-width="3" d="M-84 14 C-40 4 10 -4 58 -8" />
        </g>
    )
}
