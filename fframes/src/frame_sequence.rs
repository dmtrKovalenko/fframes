use std::ops::Range;

use crate::Frame;

/// Play part of a visual component inside a video, scene or another sequence.
///
/// Pass the same local [`Frame`] to all the component's drawing functions so
/// their animations, frame numbers and visibility checks advance together.
/// Only [`Frame::index`] changes. The frame keeps its global index, frame rate,
/// [scene occurrence](Frame::scene_info) and renderer caches. Scene placement,
/// video duration and audio are unchanged.
///
/// ```rust
/// use fframes::{Frame, FrameSequence};
///
/// // In parent frames 30..120, repeat source frames 10..40 at twice the speed.
/// let title = FrameSequence::new(30..120, 10..40).rate(2, 1).looping();
/// let parent = Frame::new(45, 105, 30);
/// let local = title.frame(&parent).unwrap();
/// assert_eq!(local.index, 10); // First frame of the second pass.
/// assert_eq!(local.global_index, 105);
/// ```
#[derive(Debug, Clone)]
pub struct FrameSequence {
    parent: Range<usize>,
    source: Range<usize>,
    numerator: usize,
    denominator: usize,
    looping: bool,
}

impl FrameSequence {
    /// Show `source` once at normal speed during `parent`. Both ranges are in
    /// frames, start inclusive and end exclusive. The first local index is
    /// `source.start`, so a trimmed animation keeps its original keyframes.
    pub const fn new(parent: Range<usize>, source: Range<usize>) -> Self {
        Self {
            parent,
            source,
            numerator: 1,
            denominator: 1,
            looping: false,
        }
    }

    /// Advance `numerator` source frames per `denominator` parent frames.
    /// For example, `rate(3, 2)` plays at 1.5× and `rate(1, 2)` at half speed.
    /// A zero in either position disables the sequence.
    #[must_use]
    pub const fn rate(mut self, numerator: usize, denominator: usize) -> Self {
        self.numerator = numerator;
        self.denominator = denominator;
        self
    }

    /// Repeat the selected source range until the parent range ends.
    #[must_use]
    pub const fn looping(mut self) -> Self {
        self.looping = true;
        self
    }

    /// Sample at the parent's current local index, in any order.
    /// Each sequence rounds down to a whole source frame before nesting.
    /// Returns `None` outside the parent range, once a non-looping source
    /// ends, or for an empty range or disabled sequence.
    pub fn frame(&self, parent: &Frame) -> Option<Frame> {
        let length = self.source.len() as u128;
        if !self.parent.contains(&parent.index)
            || length == 0
            || self.numerator == 0
            || self.denominator == 0
        {
            return None;
        }

        // Scale before wrapping. Rounding the loop length to whole parent frames
        // would drift when the source spans a fractional number of parent frames.
        let elapsed = (parent.index - self.parent.start) as u128;
        let mut offset = elapsed * self.numerator as u128 / self.denominator as u128;
        if self.looping {
            offset %= length;
        } else if offset >= length {
            return None;
        }

        let mut local = parent.clone();
        local.index = self.source.start + offset as usize;
        Some(local)
    }
}

#[cfg(test)]
mod tests {
    use std::rc::Rc;

    use super::*;
    use crate::{TextCache, VideoDecodersWorker};

    #[test]
    fn the_local_frame_reuses_the_renderers_text_cache() {
        let cache = TextCache::new(1).unwrap();
        let widths = Rc::clone(&cache.text_width_cache);
        let parent = Frame::__internal_make_for_renderer(
            0,
            5,
            25,
            Some(cache),
            VideoDecodersWorker::default(),
        );
        let local = FrameSequence::new(0..10, 10..20).frame(&parent).unwrap();
        assert_eq!(Rc::strong_count(&widths), 3);
        drop(local);
        assert_eq!(Rc::strong_count(&widths), 2);
    }
}
