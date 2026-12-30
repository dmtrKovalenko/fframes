use fframes_three_d::*;

#[test]
fn print_curve_rejects_reversals_and_holds_plateaus() {
    for points in [
        [(0., 0.), (0., 1.)],
        [(0., 0.8), (1., 0.7)],
        [(0., 0.8), (f32::NAN, 1.)],
        [(0., 0.), (1., 1.5)],
        [(-24., 0.), (9., 1.)],
    ] {
        assert!(ToneCurve::from_stops(&points).is_none());
    }
    let curve = ToneCurve::from_stops(&[(-12., 0.02), (-4., 0.4), (-3., 0.4), (0., 0.9), (4., 1.)])
        .unwrap();
    let mut previous = curve.sample(0.);
    assert!((previous - 0.02).abs() < 1e-6);
    for i in 0..8192 {
        let x = (-14. + i as f32 / 400.).exp2();
        let y = curve.sample(x);
        assert!(y >= previous && y <= 1.);
        previous = y;
    }
    assert!((curve.sample(0.1) - 0.4).abs() < 1e-6);
    assert!((curve.sample(1e6) - 1.).abs() < 1e-6);
}

#[test]
fn neutral_patch_exposure_and_gamut() {
    let patch = Rgb::linear(0.52, 0.28, 0.1);
    let film = Film::default().white_balance(patch);
    let mapped = film.map(patch).0;
    assert!(mapped.abs_diff_eq(Vec3::splat(film.curve.sample(patch.luminance())), 1e-5));
    assert_eq!(film.clone().white_balance(Rgb::BLACK).balance, film.balance);
    let brighter = Film {
        exposure: 1.,
        ..film.clone()
    };
    assert!(
        brighter
            .map(patch)
            .0
            .abs_diff_eq(film.map(patch * 2.).0, 1e-6)
    );
    for scale in [1e-9, 1., 1e3, 1e16] {
        let rgb = film.map(Rgb::linear(100., 1., 0.) * scale).0;
        assert!(rgb.is_finite() && rgb.min_element() >= 0. && rgb.max_element() <= 1.00001);
    }
    let gray = Film {
        saturation: 0.,
        ..film
    }
    .map(Rgb(Vec3::X))
    .0;
    assert!(gray.abs_diff_eq(Vec3::splat(gray.x), 1e-6));
}

#[test]
fn halation_preserves_constant_fields_and_scatter_color() {
    for (w, h) in [(1, 1), (1, 13), (18, 17), (65, 63)] {
        let p = vec4(0.13, 0.25, 2., 0.7);
        let mut frame = LinearFrame::from_rgba(w, h, vec![p; (w * h) as usize]).unwrap();
        frame.halation(Halation::default());
        assert!(
            frame
                .pixels()
                .iter()
                .all(|sample| sample.abs_diff_eq(p, 1e-6))
        );
    }
    let mut frame = LinearFrame::from_rgba(64, 64, vec![Vec4::W; 4096]).unwrap();
    frame.pixels_mut()[32 * 64 + 32] = vec4(100., 100., 100., 1.);
    frame.halation(Halation::default());
    let neighbor = frame.pixels()[32 * 64 + 34];
    assert!(neighbor.x > neighbor.y && neighbor.y > neighbor.z && neighbor.z > 0.);
    assert!(frame.pixels().iter().all(|p| (p.w - 1.).abs() < 1e-6));
    assert!(frame.pixels()[32 * 64 + 32].x < 100.);
}

#[test]
fn grain_is_reproducible_and_the_print_is_premultiplied() {
    let mut frame =
        LinearFrame::from_rgba(55, 29, vec![vec4(0.18, 0.1, 0.05, 0.25); 55 * 29]).unwrap();
    frame.pixels_mut()[0] = Vec4::ZERO;
    frame.pixels_mut()[1] = Vec4::X;
    let mut stock = Film {
        grain: 4.,
        ..Film::default()
    };
    let a = stock.print(frame.clone());
    assert_eq!(a.rgba, stock.print(frame.clone()).rgba);
    stock.seed = 47;
    assert_ne!(a.rgba, stock.print(frame).rgba);
    assert_eq!(a.get(0, 0), [0; 4]);
    assert!(a.get(1, 0)[0] > 0);
    for p in a.rgba.as_chunks::<4>().0.iter().skip(2) {
        assert_eq!(p[3], 64);
        assert!(p[..3].iter().all(|channel| *channel <= p[3]));
    }
}
