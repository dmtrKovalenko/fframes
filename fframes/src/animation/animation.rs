use std::{ops::Range, sync::OnceLock};

use num::rational::Ratio;

use super::{cubic_bezier::CubicBezierRuntime, spring};

#[derive(Clone, Debug)]
/// Resolved easing function.
pub enum AnimationRuntime {
    /// Holds a value in the gap between keyframes.
    Static(f32),
    SpringRuntime(spring::SpringRuntime, f32),
    Linear(f32),
    CubicBezier(CubicBezierRuntime, f32),
}

impl AnimationRuntime {
    pub fn new(tween_duration: f32, easing: &Easing) -> Self {
        match easing {
            Easing::Spring {
                mass,
                stiffness,
                damping,
            } => {
                let spring_runtime = spring::SpringRuntime::new(*mass, *stiffness, *damping);

                AnimationRuntime::SpringRuntime(
                    spring_runtime,
                    spring_runtime.get_duration().min(tween_duration),
                )
            }
            Easing::Linear => AnimationRuntime::Linear(tween_duration),
            Easing::EaseIn => {
                AnimationRuntime::CubicBezier(CubicBezierRuntime::ease_in(), tween_duration)
            }
            Easing::EaseOut => {
                AnimationRuntime::CubicBezier(CubicBezierRuntime::ease_out(), tween_duration)
            }
            Easing::EaseInOut => {
                AnimationRuntime::CubicBezier(CubicBezierRuntime::ease_in_out(), tween_duration)
            }

            Easing::CubicBezier(x1, y1, x2, y2) => AnimationRuntime::CubicBezier(
                CubicBezierRuntime::new(*x1, *y1, *x2, *y2),
                tween_duration,
            ),
        }
    }
}

impl AnimationRuntime {
    pub fn get_duration(&self) -> f32 {
        match *self {
            AnimationRuntime::Linear(duration)
            | AnimationRuntime::SpringRuntime(_, duration)
            | AnimationRuntime::CubicBezier(_, duration)
            | AnimationRuntime::Static(duration) => duration,
        }
    }

    pub fn solve(&self, t: &f32) -> f32 {
        match &self {
            &AnimationRuntime::Linear(duration) => t / duration,
            &AnimationRuntime::SpringRuntime(spring, _) => spring.solve(t),
            &AnimationRuntime::CubicBezier(cubic_bezier, duration) => {
                cubic_bezier.solve(t / duration)
            }
            AnimationRuntime::Static(_) => 0.,
        }
    }

    pub(crate) fn interpolate<T: Animatable>(&self, from: T, to: T, elapsed: f32) -> T {
        // An oscillating spring can cross either endpoint during motion.
        // Let the value type preserve metadata such as the rotation origin.
        from.apply_progress(&to, self.solve(&elapsed))
    }
}

/// animation easing. Different variants of how value changes over time.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
pub enum Easing {
    /// Specifies an animation with the same speed from start to end.
    /// calculates as Linear(duration): `f(current_time)` = `current_time` / duration
    Linear,
    /// CSS-like ease-in easing function.
    /// Specifies an animation with a slow start.
    EaseIn,
    /// CSS-like ease-out easing function.
    /// Specifies an animation with a slow start and end, and faster in the middle.
    EaseOut,
    /// CSS-like ease-in-out easing function.
    /// Specifies an animation with a slow start and end, and faster in the middle.
    EaseInOut,
    /// CSS-like cubic-bezier easing function.
    /// Defines as a cubic-bezier(x1, y1, x2, y2) where x1, y1, x2, y2 are numbers in the range [0, 1].
    CubicBezier(f32, f32, f32, f32),
    // Inspired by https://webkit.org/demos/spring/spring.js. Copyright (C) 2016 Apple Inc. All rights reserved.
    /// Specifies an animation that calculates value based on spring physics.
    /// Damping is clamped between zero (oscillating) and critical damping.
    /// Invalid mass, stiffness or non-finite parameters give an instant transition.
    /// Learn more about spring physics: <https://www.joshwcomeau.com/animation/a-friendly-introduction-to-spring-physics/>
    Spring {
        mass: f32,
        stiffness: f32,
        damping: f32,
    },
}

#[derive(Clone, Copy, Debug)]
pub struct KeyFrame<'a, T: Animatable> {
    /// Start time of the keyframe in seconds
    pub start: f32,
    /// Exclusive end in seconds. Defaults to the next start, or the natural
    /// settling time for a final spring. An explicit end can cut a spring short
    /// or hold its target after it settles.
    pub end: Option<f32>,
    pub to: T,
    pub from: T,
    pub easing: &'a Easing,
}

pub trait Animatable: Copy {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self;
}

impl Animatable for f32 {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        // Adding the difference back can lose a small target to cancellation.
        match progress {
            0.0 => *self,
            1.0 => *to,
            _ => self + (to - self) * progress,
        }
    }
}

impl Animatable for f64 {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        match progress {
            0.0 => *self,
            1.0 => *to,
            _ => self + (to - self) * f64::from(progress),
        }
    }
}

impl Animatable for (f32, f32) {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        (
            self.0.apply_progress(&to.0, progress),
            self.1.apply_progress(&to.1, progress),
        )
    }
}

impl Animatable for (f32, f32, f32) {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        (
            self.0.apply_progress(&to.0, progress),
            self.1.apply_progress(&to.1, progress),
            self.2.apply_progress(&to.2, progress),
        )
    }
}

impl Animatable for (f32, f32, f32, f32) {
    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        (
            self.0.apply_progress(&to.0, progress),
            self.1.apply_progress(&to.1, progress),
            self.2.apply_progress(&to.2, progress),
            self.3.apply_progress(&to.3, progress),
        )
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Tween<T: Animatable + Copy> {
    pub(crate) seconds_range: Range<f32>,
    pub(crate) from: T,
    pub(crate) to: T,
    pub(crate) animation_runtime: AnimationRuntime,
}

#[derive(Debug)]
pub struct KeyFramesAnimation<T: Animatable + Copy + Default> {
    /// Time from zero to the latest end, including initial delays and holds.
    /// An open undamped spring uses `f32::MAX`.
    pub total_duration: f32,
    pub final_value: T,
    pub(crate) keyframes: Vec<Tween<T>>,
    // Most animations never loop. Recover the source clock only on first use.
    loop_period: OnceLock<(f32, Option<Ratio<u32>>)>,
}

impl<T: Animatable + Copy + Default> KeyFramesAnimation<T> {
    /// Resolves keyframes in start order. During overlaps the latest active
    /// start wins, with ties going to the last declaration. An earlier tween
    /// that is still active then resumes at its original elapsed time.
    pub fn new(mut tweens: Vec<KeyFrame<T>>) -> Self {
        if tweens.is_empty() {
            crate::log::warn!("a keyframe animation has no keyframes, its value is undefined");

            return KeyFramesAnimation {
                keyframes: vec![],
                total_duration: 0.,
                final_value: T::default(),
                loop_period: OnceLock::new(),
            };
        }

        tweens.sort_by(|a, b| {
            a.start
                .partial_cmp(&b.start)
                .unwrap_or_else(|| a.start.total_cmp(&b.start))
        });
        let mut keyframes = Vec::with_capacity(tweens.len());
        let mut total_duration = tweens[0].start.min(0.0);
        let mut final_value = tweens[0].from;

        for (i, tween) in tweens.iter().enumerate() {
            // Only a gap in the union of all previous ranges needs a hold.
            // A shorter, nested tween must not cover the rest of the outer one.
            if tween.start > total_duration {
                keyframes.push(Tween {
                    seconds_range: total_duration..tween.start,
                    from: final_value,
                    to: final_value,
                    animation_runtime: AnimationRuntime::Static(tween.start - total_duration),
                });
            }

            let end = tween
                .end
                .or_else(|| tweens.get(i + 1).map(|next| next.start));
            let duration = match end {
                Some(end) => (end - tween.start).max(0.0),
                None if matches!(tween.easing, Easing::Spring { .. }) => f32::MAX,
                None => {
                    crate::log::warn!(
                        "the last keyframe, starting at {:?}, has no duration: it is skipped",
                        tween.start
                    );
                    0.0
                }
            };
            let animation_runtime = AnimationRuntime::new(duration, tween.easing);
            // Keep authored endpoints exact. Reconstructing end as start + (end - start)
            // can move a boundary by one representable float.
            let end = end
                .unwrap_or_else(|| tween.start + animation_runtime.get_duration())
                .max(tween.start);
            if end > tween.start {
                keyframes.push(Tween {
                    seconds_range: tween.start..end,
                    from: tween.from,
                    to: tween.to,
                    animation_runtime,
                });
            }
            if end >= total_duration {
                total_duration = end;
                final_value = tween.to;
            }
        }

        Self {
            keyframes,
            total_duration: total_duration.max(0.0),
            final_value,
            loop_period: OnceLock::new(),
        }
    }

    pub(crate) fn fractional_period(&self) -> Option<(u32, u32)> {
        let duration = self.total_duration;
        let &(cached_duration, cached) = self
            .loop_period
            .get_or_init(|| (duration, source_period(duration)));
        // total_duration is public and may have been edited since the first sample.
        let ratio = if cached_duration == duration {
            cached
        } else {
            source_period(duration)
        }?;
        Some(ratio.into_raw())
    }
}

fn source_period(duration: f32) -> Option<Ratio<u32>> {
    let ratio = Ratio::<u32>::approximate_float_unsigned(duration)?;
    // A u32 can lose bits when cast to f32. Round only the quotient.
    let rate = f64::from(*ratio.denom());
    let seconds = f64::from(*ratio.numer()) / rate;

    // Distinct fractions with denominators <= rate differ by at least 1/rate².
    // Accept the candidate only if it is the sole such fraction between the
    // adjacent floats. Otherwise keep the authored binary period.
    let span = f64::from(duration.next_up()) - f64::from(duration.next_down());
    let reliable = seconds > 0.0 && seconds as f32 == duration && span * rate * rate < 1.0;

    // Several clocks can round to the same f32. Prefer common video rates
    // through 120 fps, then timestamps that fit in f32's six reliable decimal
    // digits of milliseconds (16.013 s also fits 14780/923).
    if !reliable || rate > 120.0 {
        const MILLIS_LIMIT: f64 = 10_u32.pow(f32::DIGITS) as f64;
        let millis = (f64::from(duration) * 1000.0).round();
        if (1.0..MILLIS_LIMIT).contains(&millis) && (millis / 1000.0) as f32 == duration {
            return Some(Ratio::new(millis as u32, 1000));
        }
    }
    reliable.then_some(ratio)
}

#[macro_export]
macro_rules! timeline {
    ($(at $start:expr $(=> $end:expr)?, animate $from:expr => $to:expr, $easing:expr),+ $(,)?) => {
        fframes::animation::KeyFramesAnimation::new(vec![
            $(
                fframes::animation::KeyFrame {
                    start: $start,
                    end: $crate::option_literal!($($end)?),
                    from: $from,
                    to: $to,
                    easing: &$easing,
                },
            )+
        ])
    };

    ($(at $start:expr $(, duration $duration:expr)?, animate $from:expr => $to:expr, $easing:expr),+ $(,)?) => {
        fframes::animation::KeyFramesAnimation::new(vec![
            $(
                fframes::animation::KeyFrame {
                    start: $start,
                    end: $crate::option_duration!($start, $($duration)?),
                    from: $from,
                    to: $to,
                    easing: &$easing,
                },
            )+
        ])
    };
}

#[macro_export]
macro_rules! option_duration {
    ($start: expr) => {
        None
    };
    ($start: expr, $end:expr) => {
        Some($start + $end)
    };
}

#[macro_export]
macro_rules! option_literal {
    () => {
        None
    };
    ($e:expr) => {
        Some($e)
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Frame;
    use approx::assert_relative_eq;

    const FPS: usize = 60;

    fn looped(animation: &KeyFramesAnimation<f32>, seconds: f32) -> f32 {
        let index = (seconds * FPS as f32).round() as usize;
        Frame::new(index, index, FPS).animate_loop(animation)
    }

    fn keyframe(
        start: f32,
        end: Option<f32>,
        from: f32,
        to: f32,
        easing: &Easing,
    ) -> KeyFrame<'_, f32> {
        KeyFrame {
            start,
            end,
            to,
            from,
            easing,
        }
    }

    #[test]
    fn loop_plays_an_animation_that_starts_late() {
        let animation =
            KeyFramesAnimation::new(vec![keyframe(1.0, Some(2.0), 0.0, 100.0, &Easing::Linear)]);

        assert_relative_eq!(animation.total_duration, 2.0);
        for cycle in [0.0, 2.0, 4.0] {
            assert_relative_eq!(looped(&animation, cycle + 0.5), 0.0);
            assert_relative_eq!(looped(&animation, cycle + 1.5), 50.0, epsilon = 1e-3);
            assert_relative_eq!(looped(&animation, cycle + 1.75), 75.0, epsilon = 1e-3);
        }
    }

    #[test]
    fn loop_reaches_the_end_of_the_last_keyframe() {
        let animation = KeyFramesAnimation::new(vec![
            keyframe(1.0, Some(2.0), 0.0, 100.0, &Easing::Linear),
            keyframe(3.0, Some(4.0), 100.0, 0.0, &Easing::Linear),
        ]);

        assert_relative_eq!(animation.total_duration, 4.0);
        assert_relative_eq!(looped(&animation, 3.5), 50.0, epsilon = 1e-3);
        assert_relative_eq!(looped(&animation, 7.5), 50.0, epsilon = 1e-3);
    }

    #[test]
    fn loop_plays_a_spring_without_an_end() {
        let spring = Easing::Spring {
            mass: 1.0,
            stiffness: 180.0,
            damping: 20.0,
        };
        let settle = AnimationRuntime::new(f32::MAX, &spring).get_duration();

        for start in [0.0, 0.5] {
            let animation =
                KeyFramesAnimation::new(vec![keyframe(start, None, 0.0, 100.0, &spring)]);

            assert_relative_eq!(animation.total_duration, start + settle);
            assert_relative_eq!(looped(&animation, start), 0.0, epsilon = 1e-3);
            let moving = looped(&animation, start + 0.1);
            assert!(moving > 1.0 && moving < 99.0, "{moving} at start {start}");
        }
    }

    #[test]
    fn slow_spring_does_not_jump_at_its_end() {
        let spring = Easing::Spring {
            mass: 1.0,
            stiffness: 4.0,
            damping: 0.5,
        };
        let animation = KeyFramesAnimation::new(vec![keyframe(0.0, None, 0.0, 1000.0, &spring)]);
        let end = (animation.keyframes[0].seconds_range.end * FPS as f32) as usize;

        let value = |index| Frame::new(index, index, FPS).animate(&animation);
        assert_relative_eq!(value(end), value(end + 1), epsilon = 1e-2);
    }

    #[test]
    fn undamped_spring_oscillates_forever() {
        let spring = Easing::Spring {
            mass: 1.0,
            stiffness: 100.0,
            damping: 0.0,
        };
        let animation = KeyFramesAnimation::new(vec![keyframe(0.0, None, 0.0, 100.0, &spring)]);

        let values: Vec<f32> = (3600..3720)
            .map(|index| Frame::new(index, index, FPS).animate(&animation))
            .collect();
        assert!(values.iter().any(|value| *value < 10.0));
        assert!(values.iter().any(|value| *value > 190.0));
    }
}
