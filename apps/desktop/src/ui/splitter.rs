//! A draggable divider between two panes. The caller owns the size it resizes, draws the panes and
//! keeps the size within `fit`'s bounds.

use egui::{CursorIcon, Id, Rect, Sense, Stroke, Ui};

use crate::settings::theme;

/// Thickness of the grab area, centered on the divider's line.
const HIT: f32 = 7.0;

/// Which way the divider runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    /// A vertical line between a left and a right pane; dragging moves it sideways.
    Vertical,
    /// A horizontal line between a top and a bottom pane; dragging moves it up and down.
    Horizontal,
}

/// What the user did to a divider this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drag {
    None,
    /// The pointer is at this coordinate along the divider's axis (x for `Vertical`, y for
    /// `Horizontal`).
    To(f32),
    /// Double click: back to the default size.
    Reset,
}

/// Draws the divider along the edge of `line` (its center is the line) and reports the drag.
pub fn divider(ui: &mut Ui, id: Id, line: Rect, axis: Axis) -> Drag {
    let hit = match axis {
        Axis::Vertical => line.expand2(egui::vec2((HIT - line.width()).max(0.0) / 2.0, 0.0)),
        Axis::Horizontal => line.expand2(egui::vec2(0.0, (HIT - line.height()).max(0.0) / 2.0)),
    };
    let resp = ui.interact(hit, id, Sense::click_and_drag());
    let icon = match axis {
        Axis::Vertical => CursorIcon::ResizeHorizontal,
        Axis::Horizontal => CursorIcon::ResizeVertical,
    };
    let resp = resp.on_hover_cursor(icon);
    let active = resp.hovered() || resp.dragged();
    let (color, width) = if active {
        (theme::accent(), 2.0)
    } else {
        (theme::border(), 1.0)
    };
    let c = line.center();
    let (a, b) = match axis {
        Axis::Vertical => (egui::pos2(c.x, line.top()), egui::pos2(c.x, line.bottom())),
        Axis::Horizontal => (egui::pos2(line.left(), c.y), egui::pos2(line.right(), c.y)),
    };
    ui.painter().line_segment([a, b], Stroke::new(width, color));
    if resp.double_clicked() {
        return Drag::Reset;
    }
    if resp.dragged() {
        if let Some(p) = ui.ctx().pointer_interact_pos() {
            return Drag::To(match axis {
                Axis::Vertical => p.x,
                Axis::Horizontal => p.y,
            });
        }
    }
    Drag::None
}

/// The size of one pane, `want` (or `default`) kept between its own minimum and what leaves the
/// other pane its minimum. Too little room for both minimums shares `total` in their proportion.
pub fn fit(want: Option<f32>, default: f32, total: f32, min_self: f32, min_other: f32) -> f32 {
    let total = total.max(0.0);
    if total < min_self + min_other {
        return total * min_self / (min_self + min_other);
    }
    want.unwrap_or(default).clamp(min_self, total - min_other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_size_stays_between_both_minimums() {
        assert_eq!(fit(Some(100.0), 300.0, 1000.0, 320.0, 260.0), 320.0);
        assert_eq!(fit(Some(900.0), 300.0, 1000.0, 320.0, 260.0), 740.0);
        assert_eq!(fit(Some(500.0), 300.0, 1000.0, 320.0, 260.0), 500.0);
    }

    #[test]
    fn no_size_asked_gives_the_default_within_bounds() {
        assert_eq!(fit(None, 400.0, 1000.0, 320.0, 260.0), 400.0);
        assert_eq!(fit(None, 900.0, 1000.0, 320.0, 260.0), 740.0);
    }

    #[test]
    fn a_window_too_small_for_both_minimums_shares_the_room() {
        let size = fit(Some(500.0), 400.0, 290.0, 320.0, 260.0);
        assert!((size - 290.0 * 320.0 / 580.0).abs() < 1e-3);
        assert_eq!(fit(None, 1.0, -5.0, 90.0, 90.0), 0.0);
    }
}
