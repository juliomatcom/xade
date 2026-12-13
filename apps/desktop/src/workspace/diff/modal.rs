//! The diff review modal and the VS Code launcher.

use std::ops::Range;
use std::process::{Command, Stdio};

use egui::text::LayoutJob;
use egui::{Align, Color32, Layout, RichText, TextStyle};
use egui_extras::syntax_highlighting::{highlight_with, CodeTheme};
use xade_core::ProviderId;

use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;
use crate::workspace::diff::model::{Cell, DiffData, Kind, Row};
use crate::workspace::editor::SYNTAX;

const GUTTER: f32 = 44.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ModalAction {
    None,
    Accept,
    AcceptAuto,
    Cancel,
    /// Hide the modal without deciding.
    Close,
    /// Hide the modal and open the file in Xade Code's editor.
    OpenInXade,
    /// Hide the modal and ask which model this provider reviews the uncommitted changes with.
    Review(ProviderId),
}

/// Starts `cmd` with no stdio and reaps it in the background.
pub fn spawn_detached(cmd: Command) {
    let program = cmd.get_program().to_owned();
    if let Err(e) = try_spawn_detached(cmd) {
        tracing::warn!(error = %e, "could not start {program:?}");
    }
}

/// Like `spawn_detached`, for a caller that reports a failure itself.
pub fn try_spawn_detached(mut cmd: Command) -> std::io::Result<()> {
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    xade_core::proc::LeadGroup::no_window(&mut cmd);
    let mut child = cmd.spawn()?;
    // Reap the launcher so it does not linger as a zombie.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// Shows the modal. `can_decide` adds Accept / Accept & Enable Auto / Cancel; otherwise it is read-only.
pub fn show(
    ctx: &egui::Context,
    id: egui::Id,
    data: &DiffData,
    rel_path: &str,
    can_decide: bool,
    reviewers: &[(ProviderId, &'static str)],
) -> ModalAction {
    let t = &crate::i18n::t().workspace;
    let mut action = ModalAction::None;
    // The padding sits outside this size, so the whole modal stays within 80%.
    let size = ctx.content_rect().size() * 0.8
        - egui::Vec2::splat(2.0 * f32::from(crate::ui::MODAL_MARGIN));
    let resp = crate::ui::modal(ctx, id).show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.horizontal(|ui| {
            ui.label(RichText::new((t.diff_review_title)(rel_path)).strong());
            if ui
                .button(icons::with(icons::FILE, t.diff_open_in_xade))
                .clicked()
            {
                action = ModalAction::OpenInXade;
            }
            if !reviewers.is_empty() {
                if let Some(by) = crate::windows::session::review_menu_button(ui, reviewers) {
                    action = ModalAction::Review(by);
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if can_decide {
                    if ui
                        .button(icons::with(icons::CANCEL, t.diff_cancel))
                        .clicked()
                    {
                        action = ModalAction::Cancel;
                    }
                    let accept = |t: String| controls::primary_button(t);
                    if ui
                        .add(accept(icons::with(icons::ACCEPT, t.diff_accept)))
                        .clicked()
                    {
                        action = ModalAction::Accept;
                    }
                    if ui
                        .add(accept(icons::with(icons::ACCEPT, t.diff_accept_auto)))
                        .clicked()
                    {
                        action = ModalAction::AcceptAuto;
                    }
                } else if ui.button(icons::with(icons::CLOSE, t.diff_close)).clicked() {
                    action = ModalAction::Close;
                }
            });
        });
        ui.separator();
        if data.too_large {
            ui.label(RichText::new(t.diff_too_large).color(theme::text_muted()));
        } else {
            body(ui, data);
        }
    });
    if action == ModalAction::None && resp.should_close() {
        action = ModalAction::Close;
    }
    action
}

pub fn body(ui: &mut egui::Ui, data: &DiffData) {
    let row_h = ui.text_style_height(&TextStyle::Monospace) + 4.0;
    let code_theme = CodeTheme::from_style(ui.style());
    // Syntect matches a syntax by extension (or file name), not by language name.
    let token = data
        .path
        .extension()
        .or_else(|| data.path.file_name())
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let area_h = ui.available_height();
    // `show_rows` sizes its viewport with this spacing, and the rows are drawn without any.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt(("diff_rows", &data.path))
        .auto_shrink([false, false])
        .max_height(area_h)
        .show_rows(ui, row_h, data.rows.len(), |ui, range| {
            let width = ui.available_width();
            let half = (width - 8.0) / 2.0;
            for row in &data.rows[range] {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(width, row_h), egui::Sense::hover());
                match row {
                    Row::Sep(label) => {
                        ui.painter().text(
                            rect.left_center(),
                            egui::Align2::LEFT_CENTER,
                            label,
                            TextStyle::Small.resolve(ui.style()),
                            theme::text_muted(),
                        );
                    }
                    Row::Pair(l, r) => {
                        let left = egui::Rect::from_min_size(rect.min, egui::vec2(half, row_h));
                        let right = egui::Rect::from_min_size(
                            egui::pos2(rect.min.x + half + 8.0, rect.min.y),
                            egui::vec2(half, row_h),
                        );
                        paint_cell(ui, left, l.as_ref(), &token, &code_theme);
                        paint_cell(ui, right, r.as_ref(), &token, &code_theme);
                    }
                }
            }
        });
}

fn paint_cell(
    ui: &egui::Ui,
    rect: egui::Rect,
    cell: Option<&Cell>,
    language: &str,
    code_theme: &CodeTheme,
) {
    let Some(cell) = cell else {
        ui.painter().rect_filled(rect, 0.0, theme::bg_app());
        return;
    };
    let bg = match cell.kind {
        Kind::Same => Color32::TRANSPARENT,
        Kind::Del => theme::diff_del_bg(),
        Kind::Add => theme::diff_add_bg(),
    };
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, bg);
    let font = TextStyle::Monospace.resolve(ui.style());
    painter.text(
        egui::pos2(rect.left() + GUTTER - 6.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        cell.line_no.to_string(),
        font,
        theme::text_muted(),
    );
    let mut job = highlight_with(
        ui.ctx(),
        ui.style(),
        code_theme,
        &cell.text,
        language,
        &SYNTAX,
    );
    if cell.kind != Kind::Same {
        legible_on_diff(&mut job, bg, cell.kind);
    }
    if !cell.highlights.is_empty() && cell.kind != Kind::Same {
        let emphasis = match cell.kind {
            Kind::Add => blend_over(theme::diff_add_bg(), theme::ok(), 0.28),
            Kind::Del => blend_over(theme::diff_del_bg(), theme::danger(), 0.30),
            Kind::Same => Color32::TRANSPARENT,
        };
        job = apply_highlights(job, &cell.highlights, emphasis, theme::text_muted());
    }
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let pos = egui::pos2(
        rect.left() + GUTTER,
        rect.center().y - galley.size().y / 2.0,
    );
    painter.galley(pos, galley, theme::text());
}

/// Syntax colors are picked for a neutral background: on a red or green diff row a red or green
/// token (e.g. markdown list markers) vanishes into the fill. Such tokens, and any too faint for
/// the row, fall back to the plain text color.
fn legible_on_diff(job: &mut LayoutJob, bg: Color32, kind: Kind) {
    let plain = theme::text();
    let (clash_hue, emphasis) = match kind {
        Kind::Add => (120.0, blend_over(bg, theme::ok(), 0.28)),
        _ => (0.0, blend_over(bg, theme::danger(), 0.30)),
    };
    for sec in &mut job.sections {
        let c = sec.format.color;
        if clashes_with_row(c, clash_hue) || contrast(c, bg) < 4.5 || contrast(c, emphasis) < 3.0 {
            sec.format.color = plain;
        }
    }
}

/// True when `c` is a saturated color within 50 degrees of `hue` (the row's fill hue).
fn clashes_with_row(c: Color32, hue: f32) -> bool {
    let (r, g, b) = (
        f32::from(c.r()) / 255.0,
        f32::from(c.g()) / 255.0,
        f32::from(c.b()) / 255.0,
    );
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let delta = max - min;
    if max <= 0.0 || delta / max < 0.3 {
        return false;
    }
    let h = if max == r {
        60.0 * (((g - b) / delta).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let d = (h - hue).abs();
    d.min(360.0 - d) <= 50.0
}

/// WCAG contrast ratio between two opaque colors.
fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |c: Color32| {
        let lin = |v: u8| {
            let v = f32::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn blend_over(base: Color32, tint: Color32, alpha: f32) -> Color32 {
    let mix = |b: u8, t: u8| ((b as f32) * (1.0 - alpha) + (t as f32) * alpha).round() as u8;
    Color32::from_rgb(
        mix(base.r(), tint.r()),
        mix(base.g(), tint.g()),
        mix(base.b(), tint.b()),
    )
}

fn is_invisible(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t' | '\r' | '\u{00A0}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}'
    )
}

fn push_invisible_marker(out: &mut String, c: char) {
    match c {
        ' ' => out.push('\u{00B7}'),        // middle dot
        '\t' => out.push('\u{2192}'),       // right arrow
        '\r' => out.push('\u{21B5}'),       // return symbol
        '\u{00A0}' => out.push('\u{237D}'), // NBSP
        '\u{200B}' => out.push_str("[ZWSP]"),
        '\u{200C}' => out.push_str("[ZWNJ]"),
        '\u{200D}' => out.push_str("[ZWJ]"),
        '\u{2060}' => out.push_str("[WJ]"),
        '\u{FEFF}' => out.push_str("[BOM]"),
        other => out.push(other),
    }
}

/// Applies inline highlight backgrounds to `job` and renders invisible characters (` `, `\t`, `\r`)
/// inside highlighted spans as visible glyphs (`·`, `→`, `↵`) so whitespace-only edits stand out.
fn apply_highlights(
    job: LayoutJob,
    highlights: &[Range<usize>],
    emphasis_bg: Color32,
    ws_fg: Color32,
) -> LayoutJob {
    let mut out = LayoutJob {
        wrap: job.wrap,
        first_row_min_height: job.first_row_min_height,
        break_on_newline: job.break_on_newline,
        halign: job.halign,
        justify: job.justify,
        round_output_to_gui: job.round_output_to_gui,
        ..Default::default()
    };
    let mut hi_idx = 0usize;
    for sec in job.sections {
        let mut cursor: usize = sec.byte_range.start.into();
        let sec_end: usize = sec.byte_range.end.into();
        while cursor < sec_end {
            while hi_idx < highlights.len() && highlights[hi_idx].end <= cursor {
                hi_idx += 1;
            }
            let (next_end, highlighted) = if let Some(h) = highlights.get(hi_idx) {
                if h.start <= cursor {
                    (sec_end.min(h.end), true)
                } else {
                    (sec_end.min(h.start), false)
                }
            } else {
                (sec_end, false)
            };
            let slice = &job.text[cursor..next_end];
            if !highlighted {
                out.append(slice, 0.0, sec.format.clone());
            } else {
                let mut pos = 0usize;
                while pos < slice.len() {
                    let Some(first) = slice[pos..].chars().next() else {
                        break;
                    };
                    let inv = is_invisible(first);
                    let run_end = slice[pos..]
                        .char_indices()
                        .find(|&(_, c)| is_invisible(c) != inv)
                        .map_or(slice.len(), |(i, _)| pos + i);
                    let run = &slice[pos..run_end];
                    let mut fmt = sec.format.clone();
                    fmt.background = emphasis_bg;
                    if inv {
                        fmt.color = ws_fg;
                        let mut rendered = String::new();
                        for c in run.chars() {
                            push_invisible_marker(&mut rendered, c);
                        }
                        out.append(&rendered, 0.0, fmt);
                    } else {
                        out.append(run, 0.0, fmt);
                    }
                    pos = run_end;
                }
            }
            cursor = next_end;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::TextFormat;

    #[test]
    fn red_and_green_tokens_fall_back_on_diff_rows() {
        let mut job = LayoutJob::default();
        let fmt = |color| egui::TextFormat {
            color,
            ..Default::default()
        };
        job.append("-", 0.0, fmt(Color32::from_rgb(229, 86, 107)));
        job.append("x", 0.0, fmt(Color32::from_rgb(120, 200, 120)));
        job.append("y", 0.0, fmt(Color32::from_rgb(120, 170, 255)));
        legible_on_diff(&mut job, theme::diff_del_bg(), Kind::Del);
        assert_eq!(job.sections[0].format.color, theme::text());
        assert_eq!(
            job.sections[2].format.color,
            Color32::from_rgb(120, 170, 255)
        );
        legible_on_diff(&mut job, theme::diff_add_bg(), Kind::Add);
        assert_eq!(job.sections[1].format.color, theme::text());
    }

    #[test]
    fn apply_highlights_renders_invisible_chars_only_inside_changed_spans() {
        let mut job = LayoutJob::default();
        job.append("  foo  \t\r", 0.0, TextFormat::default());
        let bg = Color32::from_rgb(40, 90, 60);
        let ws = Color32::from_rgb(150, 150, 150);
        // Highlight only the trailing "  \t\r" (bytes 5..9), leaving leading "  " untouched.
        let out = apply_highlights(job, std::slice::from_ref(&(5..9)), bg, ws);
        assert_eq!(out.text, "  foo\u{00B7}\u{00B7}\u{2192}\u{21B5}");
        assert_eq!(out.sections.len(), 2);
        assert_eq!(out.sections[0].format.background, Color32::TRANSPARENT);
        assert_eq!(out.sections[1].format.background, bg);
        assert_eq!(out.sections[1].format.color, ws);

        // Zero-width BOM and NBSP also render visibly when highlighted.
        let mut bom_job = LayoutJob::default();
        bom_job.append("\u{FEFF}foo\u{00A0}", 0.0, TextFormat::default());
        let bom_out = apply_highlights(bom_job, &[0..3, 6..8], bg, ws);
        assert_eq!(bom_out.text, "[BOM]foo\u{237D}");
    }
}
