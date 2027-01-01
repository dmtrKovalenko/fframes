use crate::animation::authored_seconds;

/// Which items start first. Items at equal distances start together.
#[derive(Clone, Copy, Debug, Default)]
pub enum StaggerFrom {
    #[default]
    Start,
    End,
    Center,
    Edges,
    /// Start at this zero-based index, clamped to the last item.
    Index(usize),
    /// One item per step, in a repeatable order for this seed.
    Random(u64),
}

/// Space the start times of a sequence of animations in seconds.
///
/// ```
/// let stagger = fframes::Stagger::new(0.1).from(fframes::StaggerFrom::Center);
/// assert_eq!(stagger.delay(1, 4), 0.0);
/// assert_eq!(stagger.delay(3, 4), 0.1);
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Stagger {
    step: f64,
    from: StaggerFrom,
}

impl Stagger {
    /// Start at index zero and wait `seconds` between items.
    pub fn new(seconds: f32) -> Self {
        Self {
            // Recover the source clock before multiplying, as timeline durations do.
            step: authored_seconds(seconds),
            from: StaggerFrom::Start,
        }
    }

    /// Change the starting point without changing the step duration.
    pub fn from(mut self, from: StaggerFrom) -> Self {
        self.from = from;
        self
    }

    /// Return zero for an empty sequence or an out-of-range index.
    pub fn delay(self, index: usize, count: usize) -> f32 {
        if index >= count {
            return 0.;
        }
        let last = count - 1;
        let edge = index.min(last - index);
        let rank = match self.from {
            StaggerFrom::Start => index,
            StaggerFrom::End => last - index,
            StaggerFrom::Center => last / 2 - edge,
            StaggerFrom::Edges => edge,
            StaggerFrom::Index(i) => index.abs_diff(i.min(last)),
            StaggerFrom::Random(seed) => shuffled(index, count, seed),
        };
        (self.step * rank as f64) as f32
    }
}

// An invertible permutation on the next power of two. Skip slots outside
// the sequence so every index gets a different start, without keeping RNG state.
fn shuffled(mut index: usize, count: usize, seed: u64) -> usize {
    let bits = (count - 1).bit_width().max(1);
    let mask = usize::MAX >> (usize::BITS - bits);
    let shift = bits.div_ceil(2);
    loop {
        index = index.wrapping_add(seed as usize) & mask;
        for k in [0x9e37_79b1, 0x85eb_ca77] {
            index ^= index >> shift;
            index = index.wrapping_mul(k) & mask;
        }
        index ^= (seed >> 32) as usize & mask;
        if index < count {
            return index;
        }
    }
}

impl crate::Frame {
    /// Sample a scene timeline after a delay in seconds. Hold the time-zero
    /// sample until the delay expires. A negative delay starts it earlier.
    pub fn animate_delayed<T: crate::animation::Animatable + Default + std::fmt::Debug>(
        &self,
        animation: &crate::animation::KeyFramesAnimation<T>,
        delay: f32,
    ) -> T {
        if delay == 0. {
            return self.animate(animation);
        }
        // Stay on the frame clock for whole-frame offsets. Subtracting
        // 18/30 from 21/30 in f32 lands just before a cut at 3/30.
        let frames = self.second_to_frame(delay.abs());
        if self.frame_to_second(frames) == delay.abs() {
            let mut local = self.clone();
            local.index = if delay.is_sign_negative() {
                self.index.saturating_add(frames)
            } else {
                self.index.saturating_sub(frames)
            };
            return local.animate(animation);
        }

        // A fractional stagger can fall between frames. Sample the latest
        // active tween at that exact phase without snapping to a tick.
        let second = (self.index as f64 / self.fps as f64 - authored_seconds(delay)).max(0.) as f32;
        let started = animation
            .keyframes
            .partition_point(|t| t.seconds_range.start <= second);
        animation.keyframes[..started]
            .iter()
            .rev()
            .find(|t| second < t.seconds_range.end)
            .map_or(animation.final_value, |t| t.sample(second))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Frame, animation::Easing, timeline};

    #[test]
    fn delays_preserve_exact_cuts_and_subframe_progress() {
        let cut = timeline!(at 0.1, duration 0.0, animate 0_i32 => 1, Easing::Linear);
        let frame = Frame::new(21, 121, 30);
        assert_eq!(frame.animate_delayed(&cut, 18. / 30.), 1);
        assert_eq!(frame.animate_delayed(&cut, 19. / 30.), 0);
        let motion = timeline!(at 0.0 => 1.0, animate 0_i32 => 15, Easing::Linear);
        for i in 0..=30 {
            let at = Frame::new(i, 100 + i, 30);
            let later = Frame::new(i + 18, 118 + i, 30);
            assert_eq!(
                later.animate_delayed(&motion, 18. / 30.),
                at.animate(&motion)
            );
            assert_eq!(
                at.animate_delayed(&motion, -18. / 30.),
                later.animate(&motion)
            );
            assert_eq!(at.animate_delayed(&motion, 0.), at.animate(&motion));
        }
        let fade = timeline!(at 0.0 => 1.0, animate 0.0_f32 => 1.0, Easing::Linear);
        assert!((frame.animate_delayed(&fade, 0.25) - 0.45).abs() < 1e-6);
    }

    #[test]
    fn fractional_delay_can_land_on_a_cut() {
        let cut = timeline!(at 0.05, duration 0.0, animate 0_i32 => 1, Easing::Linear);
        let frame = Frame::new(6, 106, 30);
        assert_eq!(frame.animate_delayed(&cut, 0.15), 1);
        assert_eq!(frame.animate_delayed(&cut, 0.15_f32.next_up()), 0);
    }

    #[test]
    fn stagger_multiples_stay_on_the_frame_clock() {
        let delay = Stagger::new(0.1).delay(9, 10);
        let frame = Frame::new(30, 130, 30);
        let cut = timeline!(at 0.1, duration 0.0, animate 0_i32 => 1, Easing::Linear);
        assert_eq!(frame.animate_delayed(&cut, delay), 1);
        assert_eq!(delay, frame.frame_to_second(27));
    }

    #[test]
    fn timing_and_order() {
        let delays = |from| {
            (0..4)
                .map(|i| Stagger::new(1.).from(from).delay(i, 4))
                .collect::<Vec<_>>()
        };
        assert_eq!(delays(StaggerFrom::Start), [0., 1., 2., 3.]);
        assert_eq!(delays(StaggerFrom::End), [3., 2., 1., 0.]);
        assert_eq!(delays(StaggerFrom::Center), [1., 0., 0., 1.]);
        assert_eq!(delays(StaggerFrom::Edges), [0., 1., 1., 0.]);
        assert_eq!(delays(StaggerFrom::Index(2)), [2., 1., 0., 1.]);
        for count in 1..100 {
            let mut order: Vec<_> = (0..count).map(|i| shuffled(i, count, 42)).collect();
            order.sort_unstable();
            assert!(order.into_iter().eq(0..count));
        }
        let fade = timeline!(at 0.0 => 1.0, animate 0.0_f32 => 1.0, Easing::Linear);
        let frame = Frame::new(15, 75, 30);
        assert_eq!(frame.animate_delayed(&fade, 1.), 0.);
        assert_eq!(frame.animate_delayed(&fade, 0.25), 0.25);
        assert_eq!(frame.animate_delayed(&fade, -1.), 1.);
    }
}
