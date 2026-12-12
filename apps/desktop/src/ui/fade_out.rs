//! A short bottom-to-top fade for things that were just removed (the messages a rewind erases):
//! the data is already gone, and this keeps a copy of the last few on screen while their opacity
//! drops, the bottom one first. It runs on egui's clock, so it is the same in tests that step it.

/// How long one item takes to fade, in seconds.
const ITEM: f64 = 0.22;
/// The gap between one item starting and the one above it starting.
const STAGGER: f64 = 0.045;
/// The whole fade never takes longer than this, however many items there are.
const MAX_TOTAL: f64 = 0.42;

pub struct FadeOut<T> {
    items: Vec<T>,
    /// When the first frame with the items was drawn.
    started: Option<f64>,
    stagger: f64,
}

impl<T> Default for FadeOut<T> {
    fn default() -> Self {
        FadeOut {
            items: Vec::new(),
            started: None,
            stagger: STAGGER,
        }
    }
}

impl<T> FadeOut<T> {
    /// Starts fading `items`, in screen order (the last one is the bottom one). The clock starts
    /// at the first `tick`.
    pub fn start(&mut self, items: Vec<T>) {
        let gaps = items.len().saturating_sub(1) as f64;
        self.stagger = if gaps > 0.0 {
            STAGGER.min((MAX_TOTAL - ITEM) / gaps)
        } else {
            0.0
        };
        self.items = items;
        self.started = None;
    }

    /// Drops the items at once.
    pub fn clear(&mut self) {
        self.items.clear();
        self.started = None;
    }

    pub fn is_active(&self) -> bool {
        !self.items.is_empty()
    }

    pub fn items(&self) -> &[T] {
        &self.items
    }

    /// Advances to `now` (seconds). Returns whether items are still on screen; when the last one
    /// has faded they are dropped and this returns `false`.
    pub fn tick(&mut self, now: f64) -> bool {
        if self.items.is_empty() {
            return false;
        }
        let started = *self.started.get_or_insert(now);
        let total = self.items.len().saturating_sub(1) as f64 * self.stagger + ITEM;
        if now - started >= total {
            self.clear();
            return false;
        }
        true
    }

    /// The opacity of item `index` at `now`: 1 before it starts fading, 0 once it is done.
    pub fn alpha(&self, index: usize, now: f64) -> f32 {
        let Some(started) = self.started else {
            return 1.0;
        };
        // The bottom item starts first, each one above it a stagger later.
        let delay = self.items.len().saturating_sub(1 + index) as f64 * self.stagger;
        let progress = ((now - started - delay) / ITEM).clamp(0.0, 1.0);
        (1.0 - progress) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bottom_item_fades_before_the_ones_above_it() {
        let mut f = FadeOut::default();
        f.start(vec!["top", "middle", "bottom"]);
        assert!(f.tick(10.0));
        let at = 10.0 + ITEM / 2.0;
        let (top, middle, bottom) = (f.alpha(0, at), f.alpha(1, at), f.alpha(2, at));
        assert!(bottom < middle && middle < top, "{bottom} {middle} {top}");
        assert_eq!(f.alpha(0, 10.0), 1.0, "nothing has faded at the start");
    }

    #[test]
    fn it_ends_by_itself_and_never_takes_longer_than_the_cap() {
        let mut f = FadeOut::default();
        f.start((0..40).collect());
        assert!(f.tick(0.0));
        assert!(f.tick(MAX_TOTAL - 0.01));
        assert!(!f.tick(MAX_TOTAL + 0.01));
        assert!(!f.is_active());
    }

    #[test]
    fn a_single_item_fades_in_one_item_time_and_clearing_is_immediate() {
        let mut f = FadeOut::default();
        f.start(vec![1]);
        assert!(f.tick(5.0));
        assert!(f.alpha(0, 5.0 + ITEM) < 0.01);
        assert!(!f.tick(5.0 + ITEM + 0.01));
        f.start(vec![1, 2]);
        f.clear();
        assert!(!f.is_active() && !f.tick(6.0));
    }
}
