use std::{ops::Range, sync::OnceLock};

use num::rational::Ratio;

use super::{cubic_bezier::CubicBezierRuntime, spring};

/// Compute the exclusive end of a resolved animation runtime.
/// A positive duration must include the start even when the sum rounds
/// back to it. Use the next representable timestamp as the minimum end.
#[doc(hidden)]
pub const fn end_after(start: f32, duration: f32) -> f32 {
    if duration > 0.0 {
        (start + duration).max(start.next_up())
    } else {
        start
    }
}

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
        Self::resolve(tween_duration, easing, spring::SpringRuntime::get_duration)
    }

    fn resolve(
        tween_duration: f32,
        easing: &Easing,
        spring_duration: impl FnOnce(&spring::SpringRuntime) -> f32,
    ) -> Self {
        match easing {
            Easing::Spring {
                mass,
                stiffness,
                damping,
            } => {
                let spring_runtime = spring::SpringRuntime::new(*mass, *stiffness, *damping);

                AnimationRuntime::SpringRuntime(
                    spring_runtime,
                    spring_duration(&spring_runtime).min(tween_duration),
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

    /// The exclusive end of this easing when it starts at `start`, for a sample at `second`.
    pub(crate) fn end_near(&self, start: f32, second: f32) -> f32 {
        let end = end_after(start, self.get_duration());
        // Recovering the authored seconds is slow. It moves the end by less than this, so it
        // only matters for the frame at the end.
        let noise = 4.0 * f32::EPSILON * end.abs().max(start.abs());
        if (second - end).abs() < noise {
            duration_end(start, self.get_duration())
        } else {
            end
        }
    }

    pub(crate) fn sample<T: Animatable>(
        &self,
        from: T,
        to: T,
        start: f32,
        end: f32,
        second: f32,
    ) -> T {
        if second < start {
            // The delay shows the tween at progress zero: a rotation can take its
            // pivot from `to`. A cut shows `from` until it happens.
            return if self.get_duration() > 0.0 {
                from.apply_progress(&to, 0.0)
            } else {
                from
            };
        }
        let progress = if second < end {
            self.solve(&(second - start))
        } else {
            1.0
        };
        // Keep the interpolated endpoint (including its rotation origin) when
        // a spring settles before the keyframe ends.
        from.apply_progress(&to, progress)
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

/// A value sampled by a timeline. Use i32 or i64 for whole-pixel positions.
/// Integers round to nearest, with ties toward the higher index and saturation
/// at the type limits. Use floating-point positions for subpixel motion.
pub trait Animatable: Copy {
    /// Optionally interpolate an exact frame fraction on a linear timeline.
    /// Return `None` to use the usual floating-point progress instead.
    fn apply_linear_frame(&self, _to: &Self, _elapsed: u32, _duration: u32) -> Option<Self> {
        None
    }

    /// Time after which every sample has the interpolated endpoint value.
    /// Override only when the output precision permits an earlier guarantee.
    fn spring_duration(&self, _to: &Self, spring: &spring::SpringRuntime) -> f32 {
        spring.get_duration()
    }

    /// Interpolate the value, including any metadata shared by the endpoints.
    /// The value at progress 1 is also held after the tween finishes.
    fn apply_progress(&self, to: &Self, progress: f32) -> Self;
}

impl Animatable for i64 {
    fn apply_linear_frame(&self, to: &Self, elapsed: u32, duration: u32) -> Option<Self> {
        if duration == 0 || elapsed > duration {
            return None;
        }
        // The weighted sum fits in 96 bits. Round ties toward the higher
        // coordinate, including for negative positions and descending moves.
        let sum = i128::from(*self) * i128::from(duration - elapsed)
            + i128::from(*to) * i128::from(elapsed);
        Some((sum + i128::from(duration / 2)).div_euclid(i128::from(duration)) as i64)
    }

    fn spring_duration(&self, to: &Self, spring: &spring::SpringRuntime) -> f32 {
        spring.integer_duration(self.abs_diff(*to))
    }

    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        // Multiply the exact integer displacement by the binary f32 fraction.
        // Converting absolute coordinates to floats loses pixels above 2^53.
        let delta = i128::from(*to) - i128::from(*self);
        let (mantissa, exponent, sign) = num::Float::integer_decode(progress);
        let step = if exponent >= 0 {
            delta.saturating_mul(progress as i128)
        } else {
            // The product uses at most 64 + 24 bits. Smaller fractions round
            // to zero, so the shift can be capped safely within i128.
            let shift = (-exponent).min(126);
            let product = delta * i128::from(mantissa) * i128::from(sign);
            (product + (1_i128 << (shift - 1))) >> shift
        };
        step.saturating_add(i128::from(*self))
            .clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    }
}

impl Animatable for i32 {
    fn apply_linear_frame(&self, to: &Self, elapsed: u32, duration: u32) -> Option<Self> {
        i64::from(*self)
            .apply_linear_frame(&i64::from(*to), elapsed, duration)
            .map(|value| value as i32)
    }

    fn spring_duration(&self, to: &Self, spring: &spring::SpringRuntime) -> f32 {
        spring.integer_duration(u64::from(self.abs_diff(*to)))
    }

    fn apply_progress(&self, to: &Self, progress: f32) -> Self {
        i64::from(*self)
            .apply_progress(&i64::from(*to), progress)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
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

impl<T: Animatable> Tween<T> {
    pub(crate) fn linear_frame(&self, index: usize, fps: usize) -> Option<T> {
        if !matches!(self.animation_runtime, AnimationRuntime::Linear(_))
            || fps == 0
            || fps > 1 << 24
        {
            return None;
        }
        // Only accept times that round-trip through the frame clock. Beyond
        // this range adjacent frames can have the same f32 timestamp.
        let frame_at = |second: f32| {
            let tick = (f64::from(second) * fps as f64).round() as i32;
            (tick.unsigned_abs() < 1 << 23 && tick as f32 / fps as f32 == second).then_some(tick)
        };
        let start = frame_at(self.seconds_range.start)?;
        let end = frame_at(self.seconds_range.end)?;
        let elapsed = i32::try_from(index).ok()?.checked_sub(start)?;
        self.from.apply_linear_frame(
            &self.to,
            u32::try_from(elapsed).ok()?,
            u32::try_from(end - start).ok()?,
        )
    }

    pub(crate) fn sample(&self, second: f32) -> T {
        let Range { start, end } = self.seconds_range;
        let duration = self.animation_runtime.get_duration();
        // Only a spring that settles inside its keyframe ends before it.
        let end = if duration < end - start {
            end_after(start, duration)
        } else {
            end
        };
        self.animation_runtime
            .sample(self.from, self.to, start, end, second)
    }
}

#[derive(Debug)]
pub struct KeyFramesAnimation<T: Animatable + Copy + Default> {
    /// Time from zero to the latest end, including initial delays and holds.
    /// An open undamped spring uses `f32::MAX`.
    pub total_duration: f32,
    /// Interpolated endpoint of the last keyframe to finish.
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
        // The value of an initial delay, see `AnimationRuntime::sample`.
        let first = &tweens[0];
        let mut final_value = if first.end.is_some_and(|end| end <= first.start) {
            first.from
        } else {
            first.from.apply_progress(&first.to, 0.0)
        };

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
            let animation_runtime = AnimationRuntime::resolve(duration, tween.easing, |spring| {
                let rest = tween.from.spring_duration(&tween.to, spring);
                // A delayed spring's natural end must allow at least this much
                // elapsed time. Authored cuts still take precedence in resolve.
                let end = tween.start + rest;
                if end - tween.start < rest {
                    end.next_up() - tween.start
                } else {
                    rest
                }
            });
            // Keep authored endpoints exact. Reconstructing end as start + (end - start)
            // can move a boundary by one representable float.
            let end = end
                .unwrap_or_else(|| end_after(tween.start, animation_runtime.get_duration()))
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
                final_value = tween.from.apply_progress(&tween.to, 1.0);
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

/// A lower bound for the denominators of the fractions from `lower` to `upper`, found with the
/// continued fraction both ends share. Above 1000 the value only says so.
fn smallest_denominator(lower: f64, upper: f64) -> u32 {
    // The margin covers the rounding of the reciprocals. A wider range never has a larger
    // smallest denominator.
    let (mut lower, mut upper) = (lower * (1. - 1e-12), upper * (1. + 1e-12));
    let (mut previous, mut denominator) = (1., 0.);
    while denominator <= 1000. {
        let term = lower.ceil();
        if term <= upper {
            return (term * denominator + previous).max(1.) as u32;
        }
        let term = lower.floor();
        (previous, denominator) = (denominator, term * denominator + previous);
        (lower, upper) = (1. / (upper - term), 1. / (lower - term));
    }
    u32::MAX
}

fn source_period(duration: f32) -> Option<Ratio<u32>> {
    // Fractions that round to duration lie between the two midpoints.
    // Round the quotient once to settle ties at the ends of the interval.
    let seconds = f64::from(duration);
    let lower = seconds.midpoint(f64::from(duration.next_down()));
    let upper = seconds.midpoint(f64::from(duration.next_up()));
    let periods_at = |rate: u32| {
        let first = (lower * f64::from(rate)).ceil() as u32;
        let last = (upper * f64::from(rate)).floor() as u32;
        (first..=last)
            .filter(move |&ticks| {
                ticks > 0 && (f64::from(ticks) / f64::from(rate)) as f32 == duration
            })
            .map(move |ticks| Ratio::new(ticks, rate))
    };

    // Prefer video rates, then milliseconds, then faster video rates.
    // Equivalent periods (1/24 = 5/120) agree. Distinct matches are
    // ambiguous, so keep the binary duration.
    let min_rate = smallest_denominator(lower, upper);
    if min_rate > 1000 {
        return None;
    }
    for rates in [min_rate..=120, 1000..=1000, min_rate.max(121)..=999] {
        let mut periods = rates.flat_map(periods_at);
        if let Some(first) = periods.next() {
            return periods.all(|other| other == first).then_some(first);
        }
    }
    None
}

pub(crate) fn authored_seconds(value: f32) -> f64 {
    let Some(period) = source_period(value.abs()) else {
        return f64::from(value);
    };
    let (ticks, rate) = period.into_raw();
    (f64::from(ticks) / f64::from(rate)).copysign(f64::from(value))
}

/// Resolve both timeline inputs before rounding the exclusive end. An explicit
/// end already carries the author's chosen timestamp and bypasses this step.
#[doc(hidden)]
pub fn duration_end(start: f32, duration: f32) -> f32 {
    if duration > 0.0 {
        let end = authored_seconds(start) + authored_seconds(duration);
        (end as f32).max(start.next_up())
    } else {
        start
    }
}

/// Build a timeline. Each keyframe can specify an exclusive end with `=> end`,
/// a length with `, duration seconds`, or neither. An omitted end uses the next
/// start or, for a final spring, its natural settling time.
#[macro_export]
macro_rules! timeline {
    ($(
        at $start:expr $(=> $end:expr)? $(, duration $duration:expr)?,
        animate $from:expr => $to:expr, $easing:expr
    ),+ $(,)?) => {
        $crate::animation::KeyFramesAnimation::new(vec![
            $(
                // Keep temporary easing values alive through the call to new.
                match (
                    $crate::timeline!(@timing $start $(=> $end)? $(, duration $duration)?),
                    $from, $to, &$easing,
                ) {
                    (__fframes_time, __fframes_from, __fframes_to, __fframes_easing) => $crate::animation::KeyFrame {
                        start: __fframes_time.0,
                        end: __fframes_time.1,
                        from: __fframes_from,
                        to: __fframes_to,
                        easing: __fframes_easing,
                    },
                }
            ),+
        ])
    };
    (@timing $start:expr, duration $duration:expr) => {{
        let __fframes_start = $start;
        (__fframes_start, $crate::option_duration!(__fframes_start, $duration))
    }};
    (@timing $start:expr $(=> $end:expr)?) => {
        ($start, $crate::option_literal!($($end)?))
    };
    (@timing $start:expr => $end:expr, duration $duration:expr) => {
        compile_error!("choose either an end time or a duration for each keyframe")
    };
}

#[macro_export]
macro_rules! option_duration {
    ($start: expr) => {
        None
    };
    ($start: expr, $duration:expr) => {
        Some($crate::animation::duration_end($start, $duration))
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
    use std::collections::BTreeMap;

    use super::*;
    use crate::Frame;
    use approx::assert_relative_eq;

    const FPS: usize = 60;

    #[test]
    fn recover_only_unambiguous_frame_periods() {
        // Build the inverse independently by rounding every frame timestamp
        // forward. Float spacing doubles at each power of two.
        for second in [0, 511, 512, 1024, 2048, 4096, 8192, 16_384] {
            let mut periods = BTreeMap::new();
            for rate in 1..=120 {
                for offset in 1..rate {
                    let ticks = second * rate + offset;
                    let time = ticks as f32 / rate as f32;
                    let period = Ratio::new(ticks, rate);
                    let entry = periods.entry(time.to_bits()).or_insert(Some(period));
                    if *entry != Some(period) {
                        *entry = None;
                    }
                }
            }
            for (bits, expected) in periods {
                let duration = f32::from_bits(bits);
                assert_eq!(source_period(duration), expected, "duration={duration}");
            }
        }
    }

    #[test]
    fn skipped_rates_have_no_period() {
        let mut durations = vec![f32::MIN_POSITIVE, 1e-3, 1.0, 20_000.5, 1e9, f32::MAX];
        let authored = (1..2000).map(|i| i as f32 * 0.05);
        // Sums like `index * 0.05 + 0.1` miss the decimal value by a few representable floats.
        durations.extend(authored.flat_map(|d| [d, d.next_up(), d + 0.1, d.sqrt()]));
        for duration in durations {
            let seconds = f64::from(duration);
            let lower = seconds.midpoint(f64::from(duration.next_down()));
            let upper = seconds.midpoint(f64::from(duration.next_up()));
            for rate in 1..smallest_denominator(lower, upper).min(1001) {
                let ticks = (seconds * f64::from(rate)).round();
                assert_ne!(
                    (ticks / f64::from(rate)) as f32,
                    duration,
                    "{duration} is {ticks}/{rate}"
                );
            }
        }
        for invalid in [f32::NAN, f32::INFINITY, 0.0, -1.0] {
            assert_eq!(source_period(invalid), None);
        }
    }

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
