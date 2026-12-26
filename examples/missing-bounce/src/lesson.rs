use super::*;

fn header(c: &mut Canvas, title: &str, meta: &str) {
    c.text(86., 112., 61., S, WHITE, "start", title);
    c.text(1514., 103., 25., D, GREY, "end", meta);
}
fn mark(c: &mut Canvas, x: f64, y: f64, s: &str, col: Ink) {
    c.disk(x, y - 9., 6., col, 1.);
    c.text(x + 18., y, 25., D, col, "start", s);
}
fn label(c: &mut Canvas, x: f64, y: f64, h: f64, col: Ink, s: impl ToString) {
    c.text(x, y, h, D, col, "start", s);
}
fn band(c: &mut Canvas, x: f64, right: f64, y: f64, d: f64) {
    c.band(x, y - d, right - x, 2. * d, GOLD, 0.095);
    for h in [y - d, y + d] {
        c.line(x, h, right, h, 1.7, GOLD);
    }
    c.dash(x, y, right, y, GREY);
}
fn signed(v: f64) -> String {
    format!("{}{:.2} px", if v >= 0. { "+" } else { "−" }, v.abs())
}

impl Lesson {
    pub(super) fn picture(&self, c: &mut Canvas, i: usize, t: f64) {
        match i {
            0 => self.open(c, t),
            1 => self.code(c, t),
            2 if t < 12.86 => self.question(c, t),
            2 => self.forces(c, -1.),
            3 => self.forces(c, t),
            4 => self.trace(c, t),
            5 => self.factors(c, t),
            6 => self.envelopes(c, t),
            7 => self.logarithm(c, t),
            _ => self.ending(c, t),
        }
    }
    fn open(&self, c: &mut Canvas, t: f64) {
        if t < CODE_ON {
            self.teaser(c, t);
        } else if t < CODE_OFF {
            self.definition(c, t);
        } else {
            self.difference(c, t);
        }
    }
    fn teaser(&self, c: &mut Canvas, t: f64) {
        let f = (355. + 25. * unit(t, 0., 3.24) + 99. * ease(t, 3.27, 5.56)).round() as usize;
        let x = |n: usize| 401. + (n as f64 - 355.) * 8.5;
        let y = |err: f64| 425. - err * 12.1;
        c.txt(807., 132., 72., S, WHITE, "Who cut the bounce short?");
        c.dash(356., 425., 1492., 425., GREY);
        c.spring(211., y(self.limited[f]), 790., 34.);
        c.dash(271., y(self.limited[f]), x(f), y(self.limited[f]), BLUE);
        for j in 356..=f {
            if j > 380 {
                c.line(
                    x(j - 1),
                    y(self.samples[j - 1]),
                    x(j),
                    y(self.samples[j]),
                    4.,
                    RED,
                );
            }
            c.line(
                x(j - 1),
                y(self.limited[j - 1]),
                x(j),
                y(self.limited[j]),
                5.,
                BLUE,
            );
        }
        c.group(ease(t, 3.16, 3.52), |g| {
            g.dash(x(380), y(self.samples[380]) + 12., x(380), 624., GOLD);
            g.txt(x(380), 672., 35., S, GOLD, "the cut");
            g.flash(x(380), y(self.samples[380]), (t - 3.33) / 0.64);
        });
        if f >= 381 {
            c.dot(x(f), y(self.samples[f]), 12., RED);
            c.group(ease(t, 3.92, 4.55), |g| {
                g.txt(x(442), 229., 36., S, RED, "the missing bounce")
            });
        }
        c.dot(x(f), y(self.limited[f]), 16., BLUE);
        c.txt(907., 801., 25., D, GREY, "Near the target  ·  magnified");
    }
    fn definition(&self, c: &mut Canvas, t: f64) {
        header(c, "Take Remotion.", "v4.0.550     /     60 fps");
        c.band(71., 194., 981., 523., "#101a26", 1.);
        for (y, a) in [(339., 9.8), (594., 11.62)] {
            let on = ease(t, a, a + 0.46);
            c.group(on, |g| {
                g.band(71., y - 24., 981., 51., GOLD, 0.10);
                g.line(72., y - 23., 72., y + 25., 3., GOLD);
            });
        }
        let f = (380. * unit(t, 6.06, 12.4)).round() as usize;
        let y = 327. - 0.283 * self.limited[f];
        c.spring(1306., y, 720., 32.);
        c.dash(1126., 327., 1247., 327., GREY);
        c.dash(1366., 327., 1497., 327., GREY);
        c.txt(1446., 305., 24., D, GREY, "1,000 px");
        c.txt(1306., 196., 33., D, BLUE, format!("frame {f}"));
        c.txt(
            1306.,
            792.,
            33.,
            S,
            WHITE,
            format!("{:.2} px", 1000. + self.limited[f]),
        );
        if t < 10.18 {
            c.txt(
                559.,
                796.,
                31.,
                D,
                GREY,
                "Move a dot from 0 to 1,000 pixels.",
            );
        } else {
            c.txt(
                559.,
                796.,
                34.,
                D,
                GOLD,
                "measureSpring() returns 380 frames.",
            );
        }
    }
    fn difference(&self, c: &mut Canvas, t: f64) {
        let f =
            (371. + 9. * ease(t, CODE_OFF, 15.4) + 62. * ease(t, 16.32, 19.27)).round() as usize;
        let x = |n: usize| 266. + (n as f64 - 366.) * 13.05;
        let y = |d: f64| 469. - d * 17.;
        let both = f > 380;
        header(
            c,
            "Same spring, two runs",
            "Remotion 4.0.550    /    vertical scale magnified",
        );
        mark(c, 94., 180., "With the measured duration", BLUE);
        mark(c, 556., 180., "Without durationInFrames", RED);
        c.text(1490., 180., 33., D, WHITE, "end", format!("Frame {f}"));
        for n in (370..=450).step_by(10) {
            c.line(x(n), 223., x(n), 700., 1., GRID);
            c.txt(x(n), 748., 26., D, GREY, n);
        }
        c.text(216., 748., 26., D, GREY, "end", "frame");
        c.dash(245., 469., 1501., 469., GREY);
        c.text(207., 477., 29., D, WHITE, "end", "target");
        c.group(ease(t, 20.36, 21.21), |g| {
            band(g, 245., 1501., 469., 85.);
            for sign in [1., -1.] {
                g.text(
                    210.,
                    477. - 85. * sign,
                    27.,
                    D,
                    GOLD,
                    "end",
                    if sign > 0. { "+5 px" } else { "−5 px" },
                );
            }
        });
        for j in 367..=f {
            if j >= 381 {
                c.line(
                    x(j - 1),
                    y(self.samples[j - 1]),
                    x(j),
                    y(self.samples[j]),
                    4.,
                    RED,
                );
            }
            c.line(
                x(j - 1),
                y(self.limited[j - 1]),
                x(j),
                y(self.limited[j]),
                4.,
                BLUE,
            );
        }
        c.group(ease(t, 15., 15.64), |g| {
            g.dash(x(380), y(self.limited[380]) + 19., x(380), 630., GOLD);
            g.txt(x(380), 669., 28., D, GOLD, "estimated end");
        });
        if both {
            c.dot(x(f), y(self.samples[f]), 13., RED);
        }
        c.dot(x(f), y(self.limited[f]), 14., BLUE);
        c.flash(x(381), 469., (t - 16.49) / 0.62);
        c.group(ease(t, 19.11, 19.67), |g| {
            let u = x(442) + 40.;
            let hi = y(self.samples[442]);
            g.line(u, hi, u, 469., 2., RED);
            for v in [hi, 469.] {
                g.line(u - 7., v, u + 7., v, 2., RED);
            }
            g.txt(u + 111., 338., 39., S, RED, "12.09 px");
        });
        let caption = if t < 16.53 {
            "Both runs match through frame 380."
        } else if t < 19.42 {
            "From frame 381, the timed spring stays at 1,000 px."
        } else {
            "At frame 442, the untimed spring reaches 1,012.09 px."
        };
        c.txt(808., 825., 32., S, WHITE, caption);
    }
    fn code(&self, c: &mut Canvas, t: f64) {
        if t < 14.58 {
            header(
                c,
                "How far does Remotion look?",
                "GitHub   /   remotion-dev/remotion   /   v4.0.550",
            );
            label(
                c,
                86.,
                212.,
                26.,
                GREY,
                "packages/core/src/spring/measure-spring.ts",
            );
            let f = if t >= 12.43 {
                401
            } else {
                380 + (20. * ease(t, 7.47, 10.2)).round() as usize
            };
            let color = if f == 401 { RED } else { BLUE };
            let xx = |n: usize| 1035. + (n as f64 - 380.) * 20.;
            let yy = |n: usize| 423. - self.samples[n] * 22.;
            band(c, 1005., 1490., 423., 110.);
            c.txt(1246., 256., 36., S, GOLD, "Untimed run  ·  within 5 px?");
            for n in 380..f {
                c.disk(xx(n), yy(n), 5., BLUE, 0.94);
            }
            c.dot(xx(f), yy(f), 11., color);
            c.flash(xx(401), yy(401), (t - 12.43) / 0.6);
            c.txt(
                1250.,
                610.,
                30.,
                D,
                color,
                format!("Frame {f}    /    {}", signed(self.samples[f])),
            );
            let note = if f == 401 {
                "Frame 401 breaks the limit."
            } else if f >= 381 {
                "Frames 381–400 all pass."
            } else {
                "Default limit    0.5% of 1,000 px  =  5 px"
            };
            c.txt(800., 746., 43., S, if f == 401 { RED } else { WHITE }, note);
        } else {
            header(
                c,
                "Anime.js checks a window of time",
                "GitHub   /   juliangarnier/anime   /   5.1.0",
            );
            label(c, 84., 207., 26., GREY, "src/easings/spring/index.js");
            c.txt(1310., 330., 31., S, WHITE, "One sample every");
            c.txt(1310., 395., 54., M, BLUE, "20 ms");
            for j in 0..=10 {
                c.disk(
                    1130. + 36. * j as f64,
                    474.,
                    7.,
                    if t > 15.85 + 0.21 * j as f64 {
                        BLUE
                    } else {
                        GRID
                    },
                    1.,
                );
            }
            c.brace(1130., 1490., 508., GOLD);
            c.txt(1310., 590., 39., S, GOLD, "200 ms");
            c.txt(
                800.,
                769.,
                33.,
                S,
                GREY,
                "Anime.js uses its own limit of 0.05%.",
            );
        }
    }
    fn question(&self, c: &mut Canvas, t: f64) {
        let z = ease(t, 8.09, 8.65);
        c.txt(800., 199., 67., S, WHITE, "How long is long enough?");
        let left = 228.;
        let right = 1372.;
        band(c, left, right, 431., 51.);
        c.text(199., 385., 26., D, GOLD, "end", "+5 px");
        c.text(199., 490., 26., D, GOLD, "end", "−5 px");
        let xpos = |n: usize| left + 5.01 * (n as f64 - 380.);
        let f = 380 + (222. * ease(t, 4.51, 8.)) as usize;
        for n in 381..=f {
            c.line(
                xpos(n - 1),
                431. - 10.2 * self.samples[n - 1],
                xpos(n),
                431. - 10.2 * self.samples[n],
                3.6,
                if self.samples[n].abs() > 5. {
                    RED
                } else {
                    BLUE
                },
            );
        }
        c.dot(xpos(f), 431. - 10.2 * self.samples[f], 14., BLUE);
        c.group(z, |c| {
            c.txt(800., 648., 51., D, BLUE, "fframes");
            c.txt(
                800.,
                718.,
                39.,
                S,
                WHITE,
                "Predict the biggest swing still to come.",
            );
        });
    }
    fn forces(&self, c: &mut Canvas, t: f64) {
        let p = if t < 4.95 {
            1. - 0.5 * ease(t, 0.6, 1.55) - 0.5 * ease(t, 2.1, 3.55)
        } else if t < 9.76 {
            self.p((t - 4.95) * 0.565)
        } else {
            self.p((t - 9.76) * 0.59)
        };
        let y = 333. + 289. * (1. - p);
        c.spring(309., y, 769., 37.);
        c.dash(130., 333., 237., 333., GREY);
        c.dash(381., 333., 571., 333., GREY);
        c.txt(167., 310., 27., D, GREY, "target");
        if t >= 0. {
            c.arrow(419., y, 419., y - 200. * (1. - p), 5.6, BLUE);
            if t >= 9.76 {
                let s = (t - 9.76) * 0.59;
                let velocity = 2. / freq() * (-RATE * s).exp() * (freq() * s).sin();
                c.arrow(499., y, 499., y + 120. * velocity, 5.6, RED);
            }
        }
        if t < 0. {
            header(c, "What makes it bounce?", "The same spring");
            c.txt(1010., 437., 53., S, WHITE, "A weight on a spring");
            return;
        }
        header(
            c,
            "What makes it bounce?",
            if (9.76..14.8).contains(&t) {
                "Replay  /  with both forces shown"
            } else {
                "mass 1   ·   stiffness 2   ·   damping 1.2"
            },
        );
        label(c, 668., 270., 34., BLUE, "Pull toward the target");
        c.text(668., 337., 48., S, WHITE, "start", "stiffness × distance");
        if t < 9.76 {
            c.group(ease(t, 4.9, 5.57), |g| {
                g.text(
                    668.,
                    535.,
                    45.,
                    S,
                    GREY,
                    "start",
                    "At the target, it still has speed.",
                );
            });
        } else {
            label(c, 668., 444., 34., RED, "Brake against the motion");
            c.text(668., 511., 48., S, WHITE, "start", "damping × speed");
            c.group(ease(t, 14.69, 15.65), |g| {
                g.text(668., 704., 41., S, WHITE, "start", "acceleration  =");
                g.txt(1166., 659., 43., S, GOLD, "sum of the forces");
                g.line(959., 687., 1373., 687., 2., WHITE);
                g.txt(1166., 745., 42., S, WHITE, "mass");
            });
        }
    }
    fn trace(&self, c: &mut Canvas, t: f64) {
        header(
            c,
            "Where did the wobble go?",
            "Distance above or below the target",
        );
        let z = ease(t, 6.57, 8.16);
        let l = lerp(348., 224., z);
        let mid = lerp(325., 468., z);
        let mag = 0.33 * 55f64.powf(z);
        let t0 = 6. * z;
        let x = |v: f64| l + (1490. - l) * (v - t0) / (13. - t0);
        let y = |v: f64| mid - mag * 1000. * (self.p(v) - 1.);
        let cursor = 13. * unit(t, 0.66, 5.20);
        for j in 0..14 {
            let v = j as f64;
            if v >= t0 {
                c.line(x(v), 221., x(v), 710., 1., GRID);
                if j % 2 == 0 || z > 0.995 {
                    c.txt(x(v), 752., 25., D, GREY, format!("{j} s"));
                }
            }
        }
        band(c, l, 1490., mid, mag * 5.);
        c.group(1. - ease(z, 0., 0.36), |g| {
            let h = 325. - 330. * (self.p(cursor) - 1.);
            g.spring(185., h, 792., 28.);
            g.dash(220., h, x(cursor), h, BLUE);
            g.text(l, 180., 26., D, BLUE, "start", "position");
            g.text(1490., 815., 27., D, GREY, "end", "elapsed time");
        });
        c.plot(l, x(cursor), 216., 710., BLUE, 4., |u| {
            y(t0 + (u - l) * (13. - t0) / (1490. - l))
        });
        let now = if t < 8.19 {
            cursor
        } else {
            6.31 + 6.69 * ease(t, 8.19, 13.8)
        };
        let opacity = if t < 8.19 {
            1. - ease(t, 6.7, 7.6)
        } else {
            ease(t, 8.19, 8.58)
        };
        c.group(opacity, |g| g.dot(x(now), y(now), 14., BLUE));
        c.group(ease(z, 0.74, 1.), |g| {
            g.text(194., mid - 5. * mag + 9., 27., D, GOLD, "end", "+5 px");
            g.text(194., mid + 5. * mag + 9., 27., D, GOLD, "end", "−5 px");
            g.text(194., mid + 9., 27., D, WHITE, "end", "target");
            mark(g, l, 180., "55× vertical zoom", BLUE);
            g.txt(
                844.,
                827.,
                33.,
                S,
                WHITE,
                if t < 12.83 {
                    "The swings keep getting smaller."
                } else {
                    "How big could the next one be?"
                },
            );
        });
    }
    fn factors(&self, c: &mut Canvas, t: f64) {
        header(
            c,
            "Two parts to the wobble",
            "Our spring    /    t in seconds    /    values rounded",
        );
        let focus = ease(t, 5.62, 6.18);
        let green = ease(t, 9.10, 9.68);
        let both = ease(t, 11.15, 11.8);
        let product = lerp(1., 0.29, focus) + 0.71 * both;
        let time = 13. * unit(t, 5.73, 8.88);
        let time2 = 13. * unit(t, 9.31, 11.23);
        let together = 13. * unit(t, 11.6, 15.95);
        let sets = [
            (670., product, BLUE, "offset from target"),
            (247., 1., WHITE, "wave"),
            (453., 1. - 0.62 * (focus - green), GREEN, "shrinking limit"),
        ];
        for (row, (base, opacity, col, title)) in sets.into_iter().enumerate() {
            c.group(opacity, |g| {
                label(g, 135., base - 20., 31., col, title);
                match row {
                    0 => g.text(135., base + 39., 36., M, BLUE, "start", "wave  ×  limit"),
                    1 => g.text(
                        135.,
                        base + 39.,
                        35.,
                        M,
                        WHITE,
                        "start",
                        "−cos(1.281𝑡 − 0.438)",
                    ),
                    _ => {
                        g.text(135., base + 39., 37., M, GREEN, "start", "1,104.3  ×");
                        g.exponent(304., base + 39., 39., GREEN);
                        label(g, 405., base + 39., 27., GREEN, "px");
                    }
                }
                let zero = if row == 2 { base + 59. } else { base };
                let at = |s: f64| match row {
                    0 => zero - 88. * (self.p(s) - 1.),
                    1 => zero - wave(s) * 62.,
                    _ => zero - 118. * bound(s) / peak(),
                };
                let x = |s: f64| 635. + 64. * s;
                g.dash(x(0.), zero, x(13.), zero, GRID);
                if row == 1 {
                    for sign in [-1., 1.] {
                        g.dash(x(0.), zero - sign * 62., x(13.), zero - sign * 62., GREY);
                        g.text(
                            610.,
                            zero - sign * 62. + 7.,
                            24.,
                            D,
                            WHITE,
                            "end",
                            if sign > 0. { "+1" } else { "−1" },
                        );
                    }
                }
                if row == 2 {
                    g.text(610., zero + 8., 24., D, GREY, "end", "0");
                }
                let now = if both > 0.1 {
                    together
                } else if row == 1 {
                    time
                } else {
                    time2
                };
                g.plot(x(0.), x(13.), base - 140., base + 130., col, 3.6, |u| {
                    at((u - 635.) / 64.)
                });
                if both > 0.1 || row == 1 && focus > 0. || row == 2 && green > 0. {
                    g.dot(x(now), at(now), 11., col);
                }
            });
        }
        c.txt(82., 462., 56., M, GREY, "×");
        c.line(82., 564., 1482., 564., 2., GRID);
        c.txt(82., 687., 43., M, GREY, "=");
        c.group(both, |g| {
            g.dash(
                635. + together * 64.,
                167.,
                635. + together * 64.,
                759.,
                GREY,
            );
        });
        c.txt(
            800.,
            837.,
            27.,
            D,
            GREY,
            "The fade rate is damping ÷ (2 × mass)  =  1.2 ÷ 2  =  0.6 per second.",
        );
    }
    fn envelopes(&self, c: &mut Canvas, t: f64) {
        let z = ease(t, 7.2, 8.65);
        let h = 0.221 * 51f64.powf(z);
        let t0 = 6. * z;
        let x = |s: f64| 230. + 1250. * (s - t0) / (12. - t0);
        let inv = |u: f64| t0 + (u - 230.) * (12. - t0) / 1250.;
        let mid = 463.;
        header(c, "Between two curves", "1,000 px move    /    same spring");
        mark(c, 239., 173., "spring", BLUE);
        mark(c, 441., 173., "limits of the swing", GREEN);
        mark(c, 805., 173., "5 px allowance", GOLD);
        for i in 0..=12 {
            let s = i as f64;
            if s >= t0 {
                c.line(x(s), 198., x(s), 722., 1., GRID);
                if i % 2 == 0 || z > 0.99 {
                    c.txt(x(s), 762., 27., D, GREY, format!("{i} s"));
                }
            }
        }
        band(c, 230., 1480., mid, h * 5.);
        c.text(198., mid + 9., 29., D, GREY, "end", "target");
        c.group(ease(z, 0.86, 1.), |g| {
            g.text(198., mid - 5. * h + 9., 27., D, GOLD, "end", "+5 px");
            g.text(198., mid + 5. * h + 9., 27., D, GOLD, "end", "−5 px");
        });
        for (sign, a, b) in [(1., 1.85, 3.39), (-1., 3.47, 4.67)] {
            c.plot(
                x(t0),
                x(lerp(t0, 12., ease(t, a, b))),
                205.,
                722.,
                GREEN,
                3.8,
                |u| mid - sign * h * bound(inv(u)),
            );
        }
        let cursor = 400. / 60. * ease(t, 4.85, 7.24)
            + (442. - 400.) / 60. * ease(t, 10.57, 11.87)
            + (safe() - 442. / 60.) * ease(t, 12.73, 15.48)
            + (12. - safe()) * ease(t, 16.52, 18.66);
        c.plot(x(t0), x(12.), 205., 722., BLUE, 4., |u| {
            mid - 1000. * h * (self.p(inv(u)) - 1.)
        });
        let yy = mid - 1000. * h * (self.p(cursor) - 1.);
        if t >= 7.2 {
            let xx = x(cursor);
            let lim = h * bound(cursor);
            c.line(
                xx,
                (mid - lim).max(205.),
                xx,
                (mid + lim).min(722.),
                2.,
                GREEN,
            );
            for v in [mid - lim, mid + lim] {
                if (205. ..=722.).contains(&v) {
                    c.disk(xx, v, 6., GREEN, 1.);
                }
            }
        }
        c.group(ease(t, 15., 15.51), |g| {
            let xx = x(safe());
            g.dash(xx, 292., xx, 689., GOLD);
            g.text(xx + 20., 281., 34., S, GOLD, "start", "Inside for good");
            for v in [mid - h * 5., mid + h * 5.] {
                g.disk(xx, v, 7., GOLD, 1.);
                g.flash(xx, v, (t - 15.47) / 0.64);
            }
        });
        c.dot(
            x(cursor),
            yy,
            13.,
            if (10.67..12.9).contains(&t) {
                RED
            } else {
                BLUE
            },
        );
        if t > 7.8 && t < 12.69 {
            c.text(
                1477.,
                174.,
                29.,
                D,
                WHITE,
                "end",
                format!("frame {}", (cursor * 60.).round()),
            );
            c.txt(
                820.,
                837.,
                32.,
                S,
                WHITE,
                format!(
                    "Offset    {}          Largest possible distance    {:.2} px",
                    signed((self.p(cursor) - 1.) * 1000.),
                    bound(cursor)
                ),
            );
        }
    }
    fn logarithm(&self, c: &mut Canvas, t: f64) {
        header(
            c,
            "How long for a 5-pixel limit?",
            "Same allowance as the Remotion example",
        );
        let reveal = ease(t, 5.91, 6.7);
        let answer = ease(t, 9.38, 10.17);
        let y = lerp(381., 271., reveal);
        c.text(479., y, 70., M, GREEN, "start", "1,104.3 ×");
        c.exponent(773., y, 72., GREEN);
        c.txt(958., y, 65., M, GREY, "=");
        c.txt(1052., y, 68., M, GOLD, "5");
        c.group(1. - reveal, |g| {
            g.brace(477., 905., y + 26., GREEN);
            g.txt(690., y + 104., 33., D, GREEN, "maximum distance in pixels");
        });
        c.group(reveal, |g| {
            let left = lerp(560., 392., answer);
            g.txt(left, 458., 58., M, WHITE, "𝑡 =");
            g.txt(left + 292., 415., 53., M, WHITE, "ln(1,104.3 ÷ 5)");
            g.line(left + 77., 440., left + 507., 440., 2.3, WHITE);
            g.txt(left + 292., 503., 53., M, GREEN, "0.6");
            g.group(answer, |g| {
                g.txt(963., 455., 52., M, GREY, "≈");
                g.txt(1127., 463., 81., S, GOLD, "9 s");
            });
        });
        c.group(answer, |g| {
            g.txt(
                800.,
                640.,
                38.,
                S,
                WHITE,
                "By frame 540, every future swing is within 5 pixels.",
            );
            g.group(ease(t, 12.55, 13.42), |g| {
                g.txt(
                    800.,
                    729.,
                    31.,
                    D,
                    BLUE,
                    "In the actual samples, it stays inside from frame 501.",
                );
            });
        });
    }
    fn ending(&self, c: &mut Canvas, t: f64) {
        if t < 13.91 {
            header(
                c,
                "Which limit does fframes use?",
                "Automatic duration   /   final spring",
            );
            let change = ease(t, 2.1, 7.15);
            let limit = 0.005 * (2f64.powi(-26) / 0.005).powf(change);
            let seconds = (peak() / 1000. / limit).ln() / RATE;
            c.txt(
                800.,
                238.,
                32.,
                D,
                GREY,
                "Allowed distance from the target, as a fraction of the move",
            );
            let cutoff = if change < 0.00001 {
                "0.005".to_string()
            } else {
                format!("≈ {limit:.9}")
            };
            c.txt(800., 335., 66., M, GOLD, cutoff);
            c.group(ease(t, 4.35, 5.4), |g| {
                g.txt(
                    800.,
                    417.,
                    35.,
                    S,
                    WHITE,
                    "Small enough that stored progress rounds to 1.0 for good.",
                )
            });
            let x = |s: f64| 230. + 36. * s;
            c.line(x(0.), 570., x(32.), 570., 2., GRID);
            c.line(x(0.), 570., x(seconds), 570., 5., GREEN);
            for s in (0..=32).step_by(4) {
                let u = x(s as f64);
                c.line(u, 581., u, 592., 2., GREY);
                c.txt(u, 630., 24., D, GREY, format!("{s} s"));
            }
            c.dot(x(seconds), 570., 12., GREEN);
            c.txt(x(seconds), 527., 42., S, GREEN, format!("{:.2} s", seconds));
            let end = ease(t, 10.76, 11.53);
            c.group((1. - 2. * end).max(0.), |g| {
                g.txt(
                    800.,
                    759.,
                    31.,
                    D,
                    GREY,
                    if change < 0.025 {
                        "Five pixels on a 1,000 px move"
                    } else {
                        "A tighter limit means a longer wait."
                    },
                )
            });
            c.group((2. * end - 1.).max(0.), |g| {
                g.txt(
                    800.,
                    765.,
                    42.,
                    S,
                    WHITE,
                    "For a shorter loop, choose an explicit end time.",
                )
            });
        } else {
            let x = |s: f64| 217. + s * 95.;
            let reached = 12.27 * ease(t, 13.99, 20.28);
            c.txt(800., 198., 62., S, WHITE, "How far can it still go?");
            c.dash(215., 475., 1384., 475., GREY);
            for sign in [-1., 1.] {
                c.plot(x(0.), x(12.27), 277., 682., GREEN, 3., |u| {
                    475. - sign * 0.176 * bound((u - 217.) / 95.)
                });
            }
            let y = |s| 475. - 176. * (self.p(s) - 1.);
            c.plot(x(0.), x(reached), 277., 682., BLUE, 4.6, |u| {
                y((u - 217.) / 95.)
            });
            c.dot(x(reached), y(reached), 14., BLUE);
            c.txt(800., 785., 40., D, BLUE, "fframes");
        }
    }
}
