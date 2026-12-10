//! Shared styled controls: message box frame, buttons, toggle and badges.

use egui::class::HasClasses as _;
use egui::RichText;

use crate::settings::theme;

/// The frame of a chat's message box, the same in single and multi-session windows.
pub fn message_box() -> egui::Frame {
    let fill = match theme::mode() {
        theme::Mode::Dark => theme::bg_hover(),
        theme::Mode::Light => theme::bg_raised(),
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(egui::Stroke::new(1.5, theme::border_strong()))
        .corner_radius(theme::MESSAGE_BOX_RADIUS)
        .inner_margin(egui::Margin::same(6))
}

/// A cheap deterministic mix of three integers into `0.0..1.0`.
fn hash01(a: u32, b: u32, c: u32) -> f32 {
    let mut h = a
        .wrapping_mul(0x9E37_79B1)
        .wrapping_add(b.wrapping_mul(0x85EB_CA6B))
        .wrapping_add(c.wrapping_mul(0xC2B2_AE35));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h & 0xFFFF) as f32 / 65536.0
}

/// Bars drawn as a mosaic of small square pixels, with a smooth wave of accent-colored, sparkling
/// pixels sweeping left to right across `[sweep_min_x, sweep_min_x + sweep_width]`, in step on every
/// bar. Keeps repainting for the sweep.
pub fn paint_shimmer_bars(ui: &egui::Ui, bars: &[egui::Rect], sweep_min_x: f32, sweep_width: f32) {
    if bars.is_empty() {
        return;
    }
    const CELL: f32 = 4.5;
    const GAP: f32 = 0.5;
    const STEP: f32 = CELL + GAP;
    let painter = ui.painter();
    let time = ui.input(|i| i.time) as f32;
    // The wave crosses the sweep every ~0.75 s; the sparkle changes ten times a second.
    let phase = (time * 1.35).fract();
    let band = (sweep_width * 0.28).clamp(48.0, 140.0);
    let wave_x = (sweep_min_x - band) + phase * (sweep_width + 2.0 * band);
    let tick = (time * 10.0).floor() as u32;
    for (bar_idx, bar) in bars.iter().enumerate() {
        let cols = ((bar.width() + GAP) / STEP).floor().max(1.0) as usize;
        let rows = ((bar.height() + GAP) / STEP).floor().max(1.0) as usize;
        let y0 = bar.min.y + ((bar.height() - (rows as f32 * STEP - GAP)) / 2.0).max(0.0);
        // A faint strip under the pixels softly bridges the seams between them.
        painter.rect_filled(
            egui::Rect::from_min_size(
                egui::pos2(bar.min.x, y0),
                egui::vec2(cols as f32 * STEP - GAP, rows as f32 * STEP - GAP),
            ),
            egui::CornerRadius::ZERO,
            theme::text_muted().gamma_multiply(0.06),
        );
        for row in 0..rows {
            for col in 0..cols {
                let x = bar.min.x + col as f32 * STEP;
                let y = y0 + row as f32 * STEP;
                let (b, c, r) = (bar_idx as u32, col as u32, row as u32);
                let base = hash01(b, c, r);
                let sparkle = hash01(b ^ tick.rotate_left(16), c, r ^ tick);
                let dist = ((x + CELL / 2.0 - wave_x) / band).abs();
                let wave = if dist < 1.0 {
                    0.5 + 0.5 * (dist * std::f32::consts::PI).cos()
                } else {
                    0.0
                };
                // The ends of a bar fade a little.
                let edge = ((col + 1).min(cols - col) as f32 / 2.0).min(1.0);
                let edge_fade = 0.55 + 0.45 * edge;
                let resting = theme::text_muted().gamma_multiply((0.06 + base * 0.14) * edge_fade);
                let glow = theme::accent()
                    .gamma_multiply((0.18 + 0.22 * wave + 0.10 * sparkle) * wave * edge_fade);
                painter.rect_filled(
                    egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(CELL, CELL)),
                    egui::CornerRadius::ZERO,
                    resting.lerp_to_gamma(glow, wave),
                );
            }
        }
    }
    ui.ctx().request_repaint();
}

/// The start of `text` a skeleton can show: at most `SKELETON_LINES` lines and
/// `SKELETON_BYTES` bytes, so a huge prompt is not laid out again every frame.
fn visible_prefix(text: &str) -> &str {
    const SKELETON_LINES: usize = 20;
    const SKELETON_BYTES: usize = 2000;
    let mut end = text.len().min(SKELETON_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text[..end];
    text.match_indices('\n')
        .nth(SKELETON_LINES - 1)
        .map_or(text, |(i, _)| &text[..i])
}

/// A shimmering placeholder for `text` inside `area`: one bar per line, as long as the line;
/// two stand-in bars when `text` is blank. Blank lines leave a gap and lines past the bottom
/// of `area` are dropped.
pub fn paint_text_skeleton(ui: &egui::Ui, area: egui::Rect, text: &str) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut bars = Vec::new();
    let bar = |y: f32, width: f32, height: f32| {
        egui::Rect::from_min_size(egui::pos2(area.min.x, y), egui::vec2(width, height))
    };
    if text.trim().is_empty() {
        let row_h = ui.text_style_height(&egui::TextStyle::Body);
        let bar_h = (row_h * 0.62).clamp(8.0, 14.0);
        for (i, share) in [0.55, 0.35].into_iter().enumerate() {
            let y = area.min.y + i as f32 * row_h + (row_h - bar_h) / 2.0;
            bars.push(bar(y, area.width() * share, bar_h));
        }
    } else {
        let job = egui::text::LayoutJob::simple(
            visible_prefix(text).to_owned(),
            font,
            egui::Color32::TRANSPARENT,
            area.width(),
        );
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        for placed in &galley.rows {
            let row = placed.rect();
            if area.min.y + row.max.y > area.max.y {
                break;
            }
            if row.width() < 2.0 {
                continue;
            }
            let bar_h = (row.height() * 0.62).clamp(8.0, 14.0);
            let y = area.min.y + row.min.y + (row.height() - bar_h) / 2.0;
            bars.push(bar(y, row.width().clamp(24.0, area.width()), bar_h));
        }
    }
    paint_shimmer_bars(ui, &bars, area.min.x, area.width());
}

/// Covers a message box while a pasted image is being saved: a veil over the box and a
/// pixelated shimmering skeleton of `text`, clear of the send button.
pub fn paint_message_box_skeleton(ui: &egui::Ui, rect: egui::Rect, text: &str) {
    let fill = match theme::mode() {
        theme::Mode::Dark => theme::bg_hover(),
        theme::Mode::Light => theme::bg_raised(),
    };
    ui.painter()
        .rect_filled(rect, theme::MESSAGE_BOX_RADIUS, fill.gamma_multiply(0.92));
    let inset = 8.0;
    let area = egui::Rect::from_min_max(
        rect.min + egui::vec2(inset, inset),
        egui::pos2(
            rect.min.x + inset + (rect.width() - 72.0).max(0.0),
            rect.max.y - inset,
        ),
    );
    paint_text_skeleton(ui, area, text);
}

/// A button for the main action: filled, with `on_accent` text.
pub fn primary_button<'a>(text: impl Into<RichText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(theme::on_accent())).fill(theme::accent_fill())
}

/// A composer's Stop button (`text` includes its glyph).
pub fn stop_button<'a>(text: impl Into<RichText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(theme::danger())).with_class(theme::STOP_CLASS)
}

/// An on/off button on a header. On, it takes the primary fill, so the state stands out.
pub fn toggle(ui: &mut egui::Ui, on: bool, label: &str) -> egui::Response {
    let button = if on {
        primary_button(label)
    } else {
        egui::Button::new(label)
    };
    ui.add(button)
}

/// Corner radius of every badge: the square UI keeps them as pills.
pub const BADGE_RADIUS: u8 = 8;

/// A small outlined pill, like the session origin badge.
pub fn badge(ui: &mut egui::Ui, text: &str, color: egui::Color32) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, color))
        .corner_radius(BADGE_RADIUS)
        .inner_margin(egui::Margin::symmetric(6, 0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).small().color(color));
        });
}

/// The neutral badge editor windows carry where sessions show their origin.
pub fn file_badge(ui: &mut egui::Ui) {
    badge(ui, crate::i18n::t().ui.badge_file, theme::text_muted());
}

/// A window header's badge: every kind shares one muted color, focused or not.
pub fn header_badge(ui: &mut egui::Ui, text: &str) {
    badge(ui, text, theme::text_muted());
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: f32 = 4.5;

    struct Frame {
        /// The mosaic's pixel cells with their colors, in paint order.
        cells: Vec<(egui::Rect, egui::Color32)>,
        /// Rect shapes of any size, the veil among them.
        rects: usize,
        repaint: bool,
    }

    impl Frame {
        /// Pixel columns and top and bottom of each line of pixels, top to bottom.
        fn lines(&self) -> Vec<(usize, f32, f32)> {
            let mut ys: Vec<f32> = self.cells.iter().map(|(r, _)| r.min.y).collect();
            ys.sort_by(f32::total_cmp);
            ys.dedup();
            let mut lines: Vec<Vec<f32>> = Vec::new();
            for y in ys {
                match lines.last_mut() {
                    // Pixel rows of one bar are one step apart.
                    Some(line) if y - line[line.len() - 1] < 7.5 => line.push(y),
                    _ => lines.push(vec![y]),
                }
            }
            lines
                .into_iter()
                .map(|line| {
                    let (top, bottom) = (line[0], line[line.len() - 1] + CELL);
                    let mut xs: Vec<f32> = self
                        .cells
                        .iter()
                        .filter(|(r, _)| r.min.y >= top && r.max.y <= bottom)
                        .map(|(r, _)| r.min.x)
                        .collect();
                    xs.sort_by(f32::total_cmp);
                    xs.dedup();
                    (xs.len(), top, bottom)
                })
                .collect()
        }
    }

    /// One frame at `time` with the skeleton over a 300x120 box (`None`: no skeleton).
    fn frame(ctx: &egui::Context, time: f64, text: Option<&str>) -> Frame {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 200.0),
            )),
            time: Some(time),
            ..Default::default()
        };
        let full = ctx.run_ui(raw, |ui| {
            if let Some(text) = text {
                let rect =
                    egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(300.0, 120.0));
                paint_message_box_skeleton(ui, rect, text);
            }
        });
        let repaint = full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|v| v.repaint_delay.is_zero());
        let mut cells = Vec::new();
        let mut rects = 0;
        for clipped in &full.shapes {
            if let egui::Shape::Rect(r) = &clipped.shape {
                rects += 1;
                if (r.rect.width() - CELL).abs() < 0.01 && (r.rect.height() - CELL).abs() < 0.01 {
                    cells.push((r.rect, r.fill));
                }
            }
        }
        full.drop_without_applying_deltas();
        Frame {
            cells,
            rects,
            repaint,
        }
    }

    fn settled() -> egui::Context {
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        // The first passes may repaint for their own setup; let them settle.
        for _ in 0..3 {
            frame(&ctx, 0.0, None);
        }
        ctx
    }

    #[test]
    fn an_empty_box_shows_a_veil_and_two_rows_of_pixels_and_keeps_repainting() {
        let ctx = settled();
        let plain = frame(&ctx, 0.0, None);
        assert!(!plain.repaint && plain.cells.is_empty());
        let f = frame(&ctx, 0.0, Some(""));
        // The veil, a soft strip under each of the two bars, and the pixels.
        assert_eq!(f.rects, plain.rects + 1 + 2 + f.cells.len());
        let lines = f.lines();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].0 > lines[1].0, "the second stand-in is shorter");
        assert!(f.repaint);
    }

    #[test]
    fn each_text_line_gets_pixels_as_wide_as_the_line() {
        let ctx = settled();
        let f = frame(&ctx, 0.0, Some("a much longer first line of text\n\nshort"));
        let lines = f.lines();
        assert_eq!(lines.len(), 2, "the blank line draws nothing: {lines:?}");
        let ((long, _, long_bottom), (short, short_top, _)) = (lines[0], lines[1]);
        assert!(long > short * 2, "{long} vs {short} columns");
        assert!(
            short_top > long_bottom + 8.0,
            "the blank line keeps its space"
        );
        // Many lines stop at the bottom of the box.
        let many = "line\n".repeat(50);
        let f = frame(&ctx, 0.0, Some(&many));
        let lines = f.lines();
        assert!(lines.len() > 2 && lines.len() < 12, "{}", lines.len());
        assert!(f.cells.iter().all(|(r, _)| r.max.y <= 130.0));
    }

    #[test]
    fn a_huge_text_is_cut_to_what_the_box_can_show() {
        assert_eq!(visible_prefix("a\nb"), "a\nb");
        let lines = "x\n".repeat(100);
        assert_eq!(visible_prefix(&lines).lines().count(), 20);
        // Never inside a character.
        let wide = "é".repeat(5000);
        let cut = visible_prefix(&wide);
        assert!(cut.len() <= 2000 && cut.chars().all(|c| c == 'é'));
        let ctx = settled();
        let f = frame(&ctx, 0.0, Some(&"word ".repeat(10_000)));
        assert!(!f.cells.is_empty() && f.cells.iter().all(|(r, _)| r.max.y <= 130.0));
    }

    #[test]
    fn nothing_to_draw_asks_for_no_repaints() {
        let ctx = settled();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(100.0, 100.0),
            )),
            ..Default::default()
        };
        let full = ctx.run_ui(raw, |ui| paint_shimmer_bars(ui, &[], 0.0, 100.0));
        let repaint = full
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|v| v.repaint_delay.is_zero());
        full.drop_without_applying_deltas();
        assert!(!repaint);
    }

    #[test]
    fn the_pixel_wave_moves_as_time_advances() {
        let ctx = settled();
        let colors = |time| {
            let f = frame(&ctx, time, Some("some text on a line"));
            f.cells.iter().map(|(_, c)| *c).collect::<Vec<_>>()
        };
        let (early, later) = (colors(0.1), colors(0.2));
        assert_eq!(early.len(), later.len());
        assert!(early != later, "the same pixels at both times");
    }
}
