//! Virtual rows for a long scrolling list: only rows near the viewport are drawn, the rest take
//! the space they had when last drawn, so a frame costs what is on screen, not the whole list.

use std::collections::{HashMap, HashSet};

/// Rows this far above or below the viewport are drawn too, so scrolling never shows a gap.
const OVERSCAN_PX: f32 = 360.0;

/// Heights of a list's rows, kept between frames.
#[derive(Default)]
pub struct VirtualHeights {
    /// Each row's height when last drawn.
    heights: HashMap<u64, f32>,
    /// Rows drawn last frame.
    drawn: HashSet<u64>,
    /// Rows kept drawn while the pointer is held, so a text selection never loses its start.
    held: HashSet<u64>,
    /// The view was not at the end of the list last frame: the reader scrolled up.
    scrolled_up: bool,
}

/// One row of the list.
pub struct RowSpec {
    /// Stable across frames and not changed by the row's state (an expanded card is the same
    /// row), so its height follows it.
    pub key: u64,
    /// The height to assume before the row was ever drawn.
    pub estimate: f32,
    /// Draw it even off screen: the current search match, which is scrolled to.
    pub force: bool,
}

/// The rows of one frame, from `VirtualHeights::begin` to `Rows::end`.
pub struct Rows<'a> {
    heights: &'a mut VirtualHeights,
    /// Screen y of the scroll content's top, which `viewport` is relative to.
    origin_y: f32,
    viewport: egui::Rect,
    /// How much rows above the viewport grew this frame.
    above: f32,
    drawn: HashSet<u64>,
}

impl VirtualHeights {
    /// Starts a frame of `ScrollArea::show_viewport`: `origin_y` is `ui.cursor().min.y` taken
    /// first thing in its closure, `viewport` the rect it passed.
    pub fn begin(&mut self, ui: &egui::Ui, origin_y: f32, viewport: egui::Rect) -> Rows<'_> {
        if ui.input(|i| i.pointer.primary_down()) {
            if self.held.is_empty() {
                self.held = std::mem::take(&mut self.drawn);
            }
        } else {
            self.held.clear();
        }
        Rows {
            heights: self,
            origin_y,
            viewport,
            above: 0.0,
            drawn: HashSet::new(),
        }
    }

    /// Notes where the scroll area ended the frame; call with what `show_viewport` returned.
    pub fn after<R>(&mut self, out: &egui::scroll_area::ScrollAreaOutput<R>) {
        let end = out.content_size.y - out.inner_rect.height();
        self.scrolled_up = out.state.clamped_offset().y < end - 1.0;
    }
}

impl Rows<'_> {
    /// Draws the row with `draw` when it is near the viewport (returning its rect), else takes
    /// its last height in empty space (returning `None`).
    pub fn row(
        &mut self,
        ui: &mut egui::Ui,
        spec: RowSpec,
        draw: impl FnOnce(&mut egui::Ui) -> egui::Rect,
    ) -> Option<egui::Rect> {
        let h = &mut *self.heights;
        let known = h.heights.get(&spec.key).copied();
        let est = known.unwrap_or(spec.estimate);
        let top = ui.cursor().min.y - self.origin_y;
        let near = top + est >= self.viewport.min.y - OVERSCAN_PX
            && top <= self.viewport.max.y + OVERSCAN_PX;
        if !(near || spec.force || h.held.contains(&spec.key)) {
            ui.allocate_space(egui::vec2(ui.available_width(), est));
            return None;
        }
        let rect = draw(ui);
        let measured = rect.height();
        // What changed above the viewport moves what is on screen; `end` scrolls it back.
        if top < self.viewport.min.y {
            self.above += measured - est;
        }
        h.heights.insert(spec.key, measured);
        self.drawn.insert(spec.key);
        Some(rect)
    }

    /// Ends the frame. While the reader is scrolled up (and not performing an explicit jump this
    /// frame), rows above that grew or shrank when drawn are scrolled back so the text on screen
    /// stays put, and the frame is laid out again so the shift never shows. At the end of the list
    /// the scroll area sticks to the bottom instead; a scroll here would unstick it. Skipping on
    /// `jumping` frames also prevents a discard from swallowing one-shot jump triggers.
    pub fn end(self, ui: &mut egui::Ui, jumping: bool) {
        let h = self.heights;
        h.drawn = self.drawn;
        if !jumping && self.above.abs() > 0.5 && h.scrolled_up {
            ui.scroll_with_delta_animation(
                egui::vec2(0.0, -self.above),
                egui::style::ScrollAnimation::none(),
            );
            ui.ctx()
                .request_discard("rows above the viewport changed height");
        }
    }
}

/// A row key from anything hashable, e.g. `(message id, "changes")`.
pub fn key(of: impl std::hash::Hash) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault};
    BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default().hash_one(of)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const ROWS: usize = 200;
    const VIEW_H: f32 = 300.0;

    /// One frame of `ROWS` rows, row `i` really `height(i)` tall; returns the rows drawn and
    /// the screen top of each drawn row.
    fn frame(
        ctx: &egui::Context,
        heights: &mut VirtualHeights,
        height: &dyn Fn(usize) -> f32,
        force: Option<usize>,
        jump: bool,
        scroll: f32,
    ) -> HashMap<usize, f32> {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, VIEW_H),
            )),
            ..Default::default()
        };
        let mut tops = HashMap::new();
        // Taken by the first pass only, should the frame be laid out twice.
        let scroll = std::cell::Cell::new(scroll);
        ctx.run_ui(input, |ui| {
            tops.clear();
            let out = egui::ScrollArea::vertical()
                .id_salt("list")
                .auto_shrink([false, false])
                .animated(false)
                .show_viewport(ui, |ui, viewport| {
                    let origin = ui.cursor().min.y;
                    ui.scroll_with_delta_animation(
                        egui::vec2(0.0, scroll.take()),
                        egui::style::ScrollAnimation::none(),
                    );
                    let mut rows = heights.begin(ui, origin, viewport);
                    for i in 0..ROWS {
                        let spec = RowSpec {
                            key: key(i),
                            estimate: 48.0,
                            force: force == Some(i),
                        };
                        let drawn = rows.row(ui, spec, |ui| {
                            let (r, _) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), height(i)),
                                egui::Sense::hover(),
                            );
                            r
                        });
                        if let Some(r) = drawn {
                            tops.insert(i, r.top());
                            if jump && force == Some(i) {
                                ui.scroll_to_rect(r, Some(egui::Align::Center));
                            }
                        }
                    }
                    rows.end(ui, jump);
                });
            heights.after(&out);
        })
        .drop_without_applying_deltas();
        tops
    }

    #[test]
    fn only_rows_near_the_viewport_are_drawn() {
        let ctx = egui::Context::default();
        let mut h = VirtualHeights::default();
        let mut tops = HashMap::new();
        for _ in 0..3 {
            tops = frame(&ctx, &mut h, &|_| 50.0, None, false, 0.0);
        }
        assert!(tops.len() < 30, "drew {} of {ROWS}", tops.len());
        assert!(tops.contains_key(&0));
    }

    #[test]
    fn rows_measured_above_the_viewport_do_not_move_what_is_on_screen() {
        let ctx = egui::Context::default();
        let mut h = VirtualHeights::default();
        // Every row is really 140 px; unmeasured ones are assumed 48.
        let tall = |_: usize| 140.0;
        let target = 120;
        // Land on a row far down, then settle.
        frame(&ctx, &mut h, &tall, Some(target), true, 0.0);
        for _ in 0..3 {
            frame(&ctx, &mut h, &tall, None, false, 0.0);
        }
        // Scroll up step by step: unmeasured rows above enter the overscan and grow.
        const STEP: f32 = 60.0;
        for _ in 0..6 {
            // The scroll asked for in this frame shows in the next ones.
            let before = frame(&ctx, &mut h, &tall, None, false, STEP);
            let mut after = HashMap::new();
            for _ in 0..3 {
                after = frame(&ctx, &mut h, &tall, None, false, 0.0);
            }
            // What was on screen moved down by the scroll and nothing more, although the rows
            // above it were measured meanwhile.
            let mut seen: Vec<_> = before
                .iter()
                .filter(|(i, y)| after.contains_key(i) && (0.0..VIEW_H).contains(*y))
                .collect();
            seen.sort_by_key(|(i, _)| **i);
            let (i, y) = seen.first().copied().unwrap();
            assert!(
                (after[i] - (y + STEP)).abs() < 1.0,
                "row {i} moved from {y} to {}",
                after[i]
            );
        }
    }

    #[test]
    fn a_forced_row_off_screen_is_drawn_and_can_be_scrolled_to() {
        let ctx = egui::Context::default();
        let mut h = VirtualHeights::default();
        let tops = frame(&ctx, &mut h, &|_| 50.0, Some(150), true, 0.0);
        assert!(tops.contains_key(&150), "drawn although far off screen");
        let mut tops = HashMap::new();
        for _ in 0..3 {
            tops = frame(&ctx, &mut h, &|_| 50.0, None, false, 0.0);
        }
        let y = tops.get(&150).copied().unwrap();
        assert!((0.0..VIEW_H).contains(&y), "scrolled to: {y}");
    }
}
