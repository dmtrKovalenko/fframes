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
    step: f32,
    from: StaggerFrom,
}

impl Stagger {
    /// Start at index zero and wait `seconds` between items.
    pub fn new(seconds: f32) -> Self {
        Self {
            step: seconds,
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
        self.step * rank as f32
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate as fframes;
    use crate::{Frame, animation::Easing, timeline};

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
