//! The drawn parts of the Usage window: stacked columns, a pie, a grid of shaded cells and a table with
//! bars. Painted directly, so each costs a handful of rectangles.

use std::f32::consts::TAU;

use egui::text::{LayoutJob, TextWrapping};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Mesh, Pos2, Rect, Sense, Stroke, TextStyle,
    Vec2,
};

use crate::settings::theme;

/// Widest a column gets, however few there are.
const COLUMN_MAX: f32 = 22.0;
/// Gap between touching marks.
const GAP: f32 = 2.0;
/// Room for the labels left of a chart.
const GUTTER: f32 = 48.0;
const CHART_HEIGHT: f32 = 180.0;
const AXIS_HEIGHT: f32 = 20.0;
const CELL_HEIGHT: f32 = 16.0;
const ROW_HEIGHT: f32 = 26.0;
const NUMBER_WIDTH: f32 = 84.0;
/// The same in a table short of room.
const NUMBER_WIDTH_TIGHT: f32 = 70.0;
/// Widest a pie gets.
const PIE: f32 = 116.0;

pub struct Column {
    /// Bottom first.
    pub parts: Vec<(Color32, f64)>,
}

/// The round number at or above `max` an axis ends at: 1, 2 or 5 times a power of ten.
fn axis_top(max: f64) -> f64 {
    if max <= 0.0 {
        return 1.0;
    }
    let unit = 10f64.powf(max.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * unit)
        .find(|top| *top >= max)
        .unwrap_or(max)
}

fn small(ui: &egui::Ui) -> FontId {
    TextStyle::Small.resolve(ui.style())
}

/// Stacked columns over a zero baseline; `tip` fills the tooltip of the column pointed at.
pub fn columns(
    ui: &mut egui::Ui,
    columns: &[Column],
    value: impl Fn(f64) -> String,
    label: impl Fn(usize) -> String,
    tip: impl FnOnce(&mut egui::Ui, usize),
) {
    let size = vec2(ui.available_width(), CHART_HEIGHT + AXIS_HEIGHT);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if columns.is_empty() {
        return;
    }
    let font = small(ui);
    let p = ui.painter_at(rect);
    let plot = Rect::from_min_max(
        pos2(rect.left() + GUTTER, rect.top() + 8.0),
        pos2(rect.right(), rect.top() + CHART_HEIGHT),
    );
    if plot.width() <= 0.0 {
        return;
    }
    let max = columns
        .iter()
        .map(|c| c.parts.iter().map(|(_, v)| v).sum())
        .fold(0.0, f64::max);
    let top = axis_top(max);
    for share in [0.0, 0.5, 1.0] {
        let y = plot.bottom() - plot.height() * share as f32;
        p.hline(plot.x_range(), y, Stroke::new(1.0, theme::border()));
        if max > 0.0 {
            p.text(
                pos2(plot.left() - 8.0, y),
                Align2::RIGHT_CENTER,
                value(top * share),
                font.clone(),
                theme::text_muted(),
            );
        }
    }

    let band = plot.width() / columns.len() as f32;
    let width = (band - GAP).clamp(1.0, COLUMN_MAX);
    let hovered = resp
        .hover_pos()
        .filter(|pos| plot.x_range().contains(pos.x))
        .map(|pos| (((pos.x - plot.left()) / band) as usize).min(columns.len() - 1));
    if let Some(i) = hovered {
        let x = plot.left() + band * i as f32;
        p.rect_filled(
            Rect::from_x_y_ranges(x..=x + band, plot.y_range()),
            CornerRadius::ZERO,
            theme::bg_hover(),
        );
    }
    // As many labels as fit without touching.
    let every = (64.0 / band).ceil().max(1.0) as usize;
    for (i, column) in columns.iter().enumerate() {
        let center = plot.left() + band * (i as f32 + 0.5);
        let mut y = plot.bottom();
        for (color, v) in column.parts.iter().filter(|(_, v)| *v > 0.0) {
            let h = plot.height() * (v / top) as f32;
            let gap = if h > 2.0 * GAP { GAP } else { 0.0 };
            p.rect_filled(
                Rect::from_min_max(
                    pos2(center - width / 2.0, y - h + gap),
                    pos2(center + width / 2.0, y),
                ),
                CornerRadius::ZERO,
                *color,
            );
            y -= h;
        }
        // Counted from the right, so today is always named.
        if (columns.len() - 1 - i).is_multiple_of(every) {
            let text = p.layout_no_wrap(label(i), font.clone(), theme::text_muted());
            let x = (center - text.size().x / 2.0).min(rect.right() - text.size().x);
            p.galley(pos2(x, plot.bottom() + 5.0), text, theme::text_muted());
        }
    }
    if let Some(i) = hovered {
        resp.on_hover_ui_at_pointer(|ui| tip(ui, i));
    }
}

/// Fill of a cell holding `n` of at most `max`: the empty tone, then the accent from faint to full.
pub fn shade(n: u64, max: u64) -> Color32 {
    if n == 0 {
        return theme::bg_hover();
    }
    let share = n as f32 / max.max(1) as f32;
    theme::bg_hover().lerp_to_gamma(theme::accent_hover(), 0.25 + 0.75 * share)
}

/// A grid of cells shaded by value; a `None` cell is left out. Cells are `(row, column)`.
pub fn cells(
    ui: &mut egui::Ui,
    rows: usize,
    cols: usize,
    cell: impl Fn(usize, usize) -> Option<u64>,
    row_label: impl Fn(usize) -> String,
    col_label: impl Fn(usize) -> Option<String>,
    tip: impl FnOnce(usize, usize, u64) -> String,
) {
    let size = vec2(
        ui.available_width(),
        rows as f32 * (CELL_HEIGHT + GAP) + AXIS_HEIGHT,
    );
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    let font = small(ui);
    let p = ui.painter_at(rect);
    let grid = Rect::from_min_max(
        pos2(rect.left() + GUTTER, rect.top()),
        pos2(rect.right(), rect.bottom() - AXIS_HEIGHT),
    );
    if grid.width() <= 0.0 {
        return;
    }
    let step = vec2(grid.width() / cols as f32, CELL_HEIGHT + GAP);
    let at = |row: usize, col: usize| -> Pos2 {
        grid.min + vec2(step.x * col as f32, step.y * row as f32)
    };
    let max = (0..rows)
        .flat_map(|r| (0..cols).map(move |c| (r, c)))
        .filter_map(|(r, c)| cell(r, c))
        .max()
        .unwrap_or(0);
    let mut hovered = None;
    for row in 0..rows {
        p.text(
            pos2(rect.left(), at(row, 0).y + CELL_HEIGHT / 2.0),
            Align2::LEFT_CENTER,
            row_label(row),
            font.clone(),
            theme::text_muted(),
        );
        for col in 0..cols {
            let Some(n) = cell(row, col) else { continue };
            let size = vec2((step.x - GAP).max(1.0), CELL_HEIGHT);
            let r = Rect::from_min_size(at(row, col), size);
            p.rect_filled(r, CornerRadius::ZERO, shade(n, max));
            if resp.hover_pos().is_some_and(|pos| r.contains(pos)) {
                hovered = Some((row, col, n));
            }
        }
    }
    for col in 0..cols {
        if let Some(text) = col_label(col) {
            p.text(
                pos2(at(0, col).x, grid.bottom() + 3.0),
                Align2::LEFT_TOP,
                text,
                font.clone(),
                theme::text_muted(),
            );
        }
    }
    if let Some((row, col, n)) = hovered {
        resp.on_hover_text_at_pointer(tip(row, col, n));
    }
}

pub struct Slice {
    pub name: String,
    pub color: Color32,
    pub size: f64,
    /// `size` as text.
    pub value: String,
}

/// The slice `offset` from the center points at; slices run clockwise from the top.
fn slice_at(offset: Vec2, sizes: &[f64]) -> Option<usize> {
    let turn = offset.x.atan2(-offset.y).rem_euclid(TAU) / TAU;
    let total: f64 = sizes.iter().sum();
    let mut end = 0.0;
    sizes.iter().position(|size| {
        end += size / total;
        f64::from(turn) < end
    })
}

/// `35%` of `total`; a share too small to round up is not nothing.
pub fn share_text(part: f64, total: f64) -> String {
    let share = if total > 0.0 { part / total } else { 0.0 };
    if share > 0.0 && share < 0.01 {
        "<1%".into()
    } else {
        format!("{:.0}%", share * 100.0)
    }
}

/// A pie with its legend beside it: names and shares, and the values when there is room.
/// `surface` is what it is drawn on, for the gaps between slices.
pub fn pie(ui: &mut egui::Ui, slices: &[Slice], surface: Color32) {
    let sizes: Vec<f64> = slices.iter().map(|s| s.size).collect();
    let total: f64 = sizes.iter().sum();
    if total <= 0.0 {
        return;
    }
    let side = PIE.min(ui.available_width() * 0.4);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        let (center, radius) = (rect.center(), side / 2.0);
        let hovered = resp
            .hover_pos()
            .map(|pos| pos - center)
            .filter(|offset| offset.length() <= radius)
            .and_then(|offset| slice_at(offset, &sizes));
        let p = ui.painter();
        let rim = |turn: f64| {
            let angle = turn as f32 * TAU;
            center + radius * vec2(angle.sin(), -angle.cos())
        };
        let mut start = 0.0;
        let mut edges = Vec::new();
        for (i, slice) in slices.iter().enumerate().filter(|(_, s)| s.size > 0.0) {
            let share = slice.size / total;
            let color = if hovered.is_some_and(|h| h != i) {
                slice.color.gamma_multiply(0.5)
            } else {
                slice.color
            };
            // A fan of triangles: a slice past half the pie is not convex.
            let steps = (share * 96.0).ceil().max(1.0) as u32;
            let mut fan = Mesh::default();
            fan.colored_vertex(center, color);
            for step in 0..=steps {
                let turn = start + share * f64::from(step) / f64::from(steps);
                fan.colored_vertex(rim(turn), color);
            }
            for step in 1..=steps {
                fan.add_triangle(0, step, step + 1);
            }
            p.add(fan);
            edges.push(rim(start));
            start += share;
        }
        // Meshes have hard edges: the gaps and the rim, drawn over them, smooth those out.
        let gap = Stroke::new(1.5, surface);
        if edges.len() > 1 {
            for edge in edges {
                p.line_segment([center, edge], gap);
            }
        }
        p.circle_stroke(center, radius, Stroke::new(2.0, surface));
        if let Some(slice) = hovered.and_then(|i| slices.get(i)) {
            let share = share_text(slice.size, total);
            resp.on_hover_text_at_pointer(format!("{}: {} ({share})", slice.name, slice.value));
        }

        let values = ui.available_width() >= 3.5 * NUMBER_WIDTH;
        let rows: Vec<Row> = slices
            .iter()
            .filter(|s| s.size > 0.0)
            .map(|s| Row {
                name: s.name.clone(),
                swatch: Some(s.color),
                bar: Vec::new(),
                values: values
                    .then(|| s.value.clone())
                    .into_iter()
                    .chain([share_text(s.size, total)])
                    .collect(),
            })
            .collect();
        ui.vertical(|ui| table(ui, None, &rows));
    });
}

pub struct Row {
    pub name: String,
    /// The square before the name.
    pub swatch: Option<Color32>,
    /// The bar's parts, each a share of the widest bar.
    pub bar: Vec<(Color32, f32)>,
    /// One per heading after the first.
    pub values: Vec<String>,
}

/// Rows of a name, a bar and right-aligned values. `heads` names the first column and the values;
/// without it there is no heading row. The bar goes when there is no room for it.
pub fn table(ui: &mut egui::Ui, heads: Option<&[&str]>, rows: &[Row]) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let width = ui.available_width();
    let count = rows.first().map_or(0, |r| r.values.len()) as f32;
    let number_width = if count <= 1.0 {
        // Only a share.
        48.0
    } else if width - NUMBER_WIDTH * count < 200.0 {
        NUMBER_WIDTH_TIGHT
    } else {
        NUMBER_WIDTH
    };
    let numbers = number_width * count;
    // A short list keeps its bars in a narrow card; a full table keeps its names.
    let least = if count > 2.0 { 140.0 } else { 90.0 };
    let name_width = ((width - numbers) * 0.45).clamp(least, 220.0);
    let bar_width = (width - numbers - name_width - 12.0).max(0.0);
    let show_bar = bar_width >= 40.0 && rows.iter().any(|r| !r.bar.is_empty());
    let name_width = if show_bar {
        name_width
    } else {
        (width - numbers).max(60.0)
    };
    let body = TextStyle::Body.resolve(ui.style());
    let small = small(ui);

    let value_at = |rect: Rect, i: usize, n: usize| {
        pos2(
            rect.right() - number_width * (n - 1 - i) as f32,
            rect.center().y,
        )
    };
    if let Some([first, rest @ ..]) = heads {
        let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
        let p = ui.painter();
        let muted = theme::text_muted();
        p.text(
            rect.left_center(),
            Align2::LEFT_CENTER,
            first,
            small.clone(),
            muted,
        );
        for (i, head) in rest.iter().enumerate() {
            let pos = value_at(rect, i, rest.len());
            p.text(pos, Align2::RIGHT_CENTER, head, small.clone(), muted);
        }
    }
    for row in rows {
        let (rect, resp) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::hover());
        let p = ui.painter();
        if heads.is_some() {
            p.hline(
                rect.x_range(),
                rect.top(),
                Stroke::new(1.0, theme::border()),
            );
        }
        let mut x = rect.left();
        if let Some(color) = row.swatch {
            let square = Rect::from_center_size(pos2(x + 4.5, rect.center().y), vec2(9.0, 9.0));
            p.rect_filled(square, CornerRadius::ZERO, color);
            x += 17.0;
        }
        let mut job = LayoutJob::simple_singleline(row.name.clone(), body.clone(), theme::text());
        job.wrap = TextWrapping::truncate_at_width(rect.left() + name_width - x - 8.0);
        let name = ui.fonts_mut(|f| f.layout_job(job));
        let elided = name.elided;
        let p = ui.painter();
        p.galley(
            pos2(x, rect.center().y - name.size().y / 2.0),
            name,
            theme::text(),
        );
        if show_bar {
            let mut left = rect.left() + name_width;
            for (color, share) in row.bar.iter().filter(|(_, share)| *share > 0.0) {
                let w = (bar_width * share).max(1.0);
                let gap = if w > 2.0 * GAP { GAP } else { 0.0 };
                p.rect_filled(
                    Rect::from_min_size(pos2(left, rect.center().y - 4.0), vec2(w - gap, 8.0)),
                    CornerRadius::ZERO,
                    *color,
                );
                left += w;
            }
        }
        for (i, value) in row.values.iter().enumerate() {
            let pos = value_at(rect, i, row.values.len());
            p.text(
                pos,
                Align2::RIGHT_CENTER,
                value,
                body.clone(),
                theme::text(),
            );
        }
        if elided {
            resp.on_hover_text(&row.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sliver_of_a_pane_draws_nothing_inside_out() {
        let ctx = egui::Context::default();
        for width in [10.0, GUTTER, GUTTER + 1.0, 80.0, 400.0] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                ui.set_max_width(width);
                let bars: Vec<Column> = (0..53)
                    .map(|_| Column {
                        parts: vec![(Color32::RED, 3.0)],
                    })
                    .collect();
                columns(ui, &bars, |v| v.to_string(), |i| i.to_string(), |_, _| {});
                cells(
                    ui,
                    7,
                    26,
                    |_, _| Some(1),
                    |row| row.to_string(),
                    |_| None,
                    |_, _, _| String::new(),
                );
            });
            out.textures_delta.clear();
            for shape in &out.shapes {
                if let egui::Shape::Rect(r) = &shape.shape {
                    assert!(!r.rect.is_negative(), "{width}: {:?}", r.rect);
                }
            }
        }
    }

    #[test]
    fn slices_run_clockwise_from_the_top() {
        let sizes = [1.0, 1.0, 0.0, 2.0];
        assert_eq!(slice_at(vec2(1.0, -1.0), &sizes), Some(0));
        assert_eq!(slice_at(vec2(1.0, 1.0), &sizes), Some(1));
        assert_eq!(slice_at(vec2(-1.0, 1.0), &sizes), Some(3));
        assert_eq!(slice_at(vec2(-1.0, -1.0), &sizes), Some(3));
        assert_eq!(share_text(1.0, 250.0), "<1%");
        assert_eq!(share_text(35.4, 100.0), "35%");
        assert_eq!(share_text(0.0, 0.0), "0%");
    }

    #[test]
    fn an_axis_ends_at_a_round_number_above_the_data() {
        assert_eq!(axis_top(0.0), 1.0);
        assert_eq!(axis_top(1.0), 1.0);
        assert_eq!(axis_top(13.0), 20.0);
        assert_eq!(axis_top(430_000.0), 500_000.0);
        assert_eq!(axis_top(7.2), 10.0);
    }
}
