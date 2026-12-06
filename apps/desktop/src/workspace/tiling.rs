//! Tiling the windows into a grid.

use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SidebarRetile {
    Idle,
    /// Sidebar moved recently; wait for it to settle before re-tiling.
    Waiting(Duration),
    /// Debounce settled: re-tile now even if auto-tiling had been turned off.
    Fire,
}

/// Auto-tiling state: windows are re-tiled while `auto` and the set of windows or the area changes.
/// Any sidebar movement (resize drag or show/hide toggle) schedules a debounced re-tile so windows
/// always reflow cleanly once the sidebar settles.
pub struct Tiling {
    pub auto: bool,
    pub(super) ids: Vec<WindowKind>,
    pub(super) area: Rect,
    /// Last observed `area.left()` (the sidebar's right edge).
    pub(super) sidebar_edge: Option<f32>,
    /// When `area.left()` last moved; cleared once the debounced re-tile fires.
    pub(super) sidebar_moved_at: Option<Instant>,
}

impl Default for Tiling {
    fn default() -> Self {
        Tiling {
            auto: true,
            ids: Vec::new(),
            area: Rect::NOTHING,
            sidebar_edge: None,
            sidebar_moved_at: None,
        }
    }
}

impl Tiling {
    /// The top bar's Tile button.
    pub fn retile(&mut self) {
        self.auto = true;
        self.ids.clear();
        self.sidebar_moved_at = None;
    }

    /// Tracks `area_left` (the sidebar's right edge) and debounces re-tiling when it moves.
    pub(super) fn poll_sidebar(&mut self, area_left: f32, now: Instant) -> SidebarRetile {
        match self.sidebar_edge {
            None => {
                self.sidebar_edge = Some(area_left);
                SidebarRetile::Idle
            }
            Some(prev) if (area_left - prev).abs() > SIDEBAR_MOVE_EPS => {
                self.sidebar_edge = Some(area_left);
                self.sidebar_moved_at = Some(now);
                SidebarRetile::Waiting(SIDEBAR_RETILE_DEBOUNCE)
            }
            Some(_) => {
                let Some(at) = self.sidebar_moved_at else {
                    return SidebarRetile::Idle;
                };
                let elapsed = now.saturating_duration_since(at);
                if elapsed >= SIDEBAR_RETILE_DEBOUNCE {
                    self.retile();
                    SidebarRetile::Fire
                } else {
                    SidebarRetile::Waiting(SIDEBAR_RETILE_DEBOUNCE - elapsed)
                }
            }
        }
    }
}

/// `n` equal-width, full-height columns inside `area`.
pub(super) fn columns(area: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let w = (area.width() - GAP * (n as f32 - 1.0)) / n as f32;
    (0..n)
        .map(|i| {
            let x = area.left() + i as f32 * (w + GAP);
            Rect::from_min_size(egui::pos2(x, area.top()), egui::vec2(w, area.height()))
        })
        .collect()
}

/// Preferred column count for `n` windows: 1x1, 2x1, 3x1, 2x2, 3x2, 3x3, then a square-ish grid.
pub(super) fn base_cols(n: usize) -> usize {
    match n {
        0 | 1 => 1,
        2 => 2,
        3 => 3,
        4 => 2,
        5..=9 => 3,
        _ => (n as f32).sqrt().ceil() as usize,
    }
}

/// `n` tiles filling `area` as a grid, none narrower than `MIN_TILE[0]` or shorter than
/// `MIN_TILE[1]`. Columns drop first when the area is narrow; when even that cannot fit, tiles
/// keep their minimum height and the rows overlap evenly (the last row ends at the bottom).
pub fn tile_rects(area: Rect, n: usize) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let gaps = |k: usize| GAP * (k as f32 - 1.0);
    let max_cols = (((area.width() + GAP) / (MIN_TILE[0] + GAP)).floor() as usize).clamp(1, n);
    let rows_of = |cols: usize| n.div_ceil(cols);
    let mut cols = base_cols(n).min(max_cols);
    // Too short for the rows: spend spare width on more columns.
    while cols < max_cols
        && rows_of(cols) as f32 * MIN_TILE[1] + gaps(rows_of(cols)) > area.height()
    {
        cols += 1;
    }
    let rows = rows_of(cols);
    let h = ((area.height() - gaps(rows)) / rows as f32)
        .max(MIN_TILE[1])
        .min(area.height());
    let stride = if rows > 1 {
        ((area.height() - h) / (rows - 1) as f32).min(h + GAP)
    } else {
        0.0
    };
    (0..n)
        .map(|i| {
            let (row, col) = (i / cols, i % cols);
            // The last row may hold fewer tiles; they share the full width.
            let in_row = if row + 1 == rows {
                n - row * cols
            } else {
                cols
            };
            let w = (area.width() - gaps(in_row)) / in_row as f32;
            let min = egui::pos2(
                area.left() + col as f32 * (w + GAP),
                area.top() + row as f32 * stride,
            );
            Rect::from_min_size(min, egui::vec2(w, h))
        })
        .collect()
}

/// Rect and collapsed flag per window. A maximized window fills the area below a strip of the
/// other windows' collapsed headers.
pub fn layout(area: Rect, n: usize, maximized: Option<usize>) -> Vec<(Rect, bool)> {
    let Some(m) = maximized.filter(|m| *m < n) else {
        return tile_rects(area, n)
            .into_iter()
            .map(|r| (r, false))
            .collect();
    };
    if n == 1 {
        return vec![(area, false)];
    }
    let strip = Rect::from_min_size(area.min, egui::vec2(area.width(), session::HEADER_HEIGHT));
    let mut heads = columns(strip, n - 1).into_iter();
    let body = Rect::from_min_max(egui::pos2(area.left(), strip.bottom() + GAP), area.max);
    (0..n)
        .map(|i| {
            if i == m {
                (body, false)
            } else {
                (heads.next().unwrap_or(strip), true)
            }
        })
        .collect()
}

pub(super) fn differs(a: Rect, b: Rect) -> bool {
    (a.min - b.min).abs().max_elem() > MOVE_TOLERANCE
        || (a.size() - b.size()).abs().max_elem() > MOVE_TOLERANCE
}
