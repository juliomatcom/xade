//! The row under the source picker: totals, what the files are for, how the tiles are colored and
//! how far the review has come.

use egui::{vec2, Align, Color32, FontId, Layout, Rect, RichText, Sense, TextStyle, Ui};

use super::state::{ChangesReviewState, ColorMode};
use crate::i18n;
use crate::settings::theme;
use crate::ui::controls;
use crate::workspace::changes_review::{FileRole, PrState, ReviewFile};

pub const ROW_H: f32 = 76.0;
/// Space above the totals and the bar.
const TOP_PAD: f32 = 12.0;
/// The line with the PR's number and title above the totals, for a PR source.
const TITLE_H: f32 = 20.0;
const BAR_H: f32 = 12.0;
const BAR_GAP: f32 = 2.0;
/// The narrowest a role's segment is drawn, so one file of three hundred still shows.
const MIN_SEGMENT: f32 = 4.0;

/// The roles present in `files`, in a fixed order, with their file counts.
pub fn composition(files: &[ReviewFile]) -> Vec<(FileRole, usize)> {
    [
        FileRole::Source,
        FileRole::Test,
        FileRole::Config,
        FileRole::Docs,
    ]
    .into_iter()
    .filter_map(|role| {
        let n = files.iter().filter(|f| f.role == role).count();
        (n > 0).then_some((role, n))
    })
    .collect()
}

/// Segment widths in proportion to `counts`, each at least `MIN_SEGMENT`, summing to `total`
/// less the gaps between them.
pub fn segment_widths(counts: &[usize], total: f32) -> Vec<f32> {
    let sum: usize = counts.iter().sum();
    if counts.is_empty() || sum == 0 {
        return Vec::new();
    }
    let avail = (total - BAR_GAP * (counts.len() - 1) as f32).max(0.0);
    let wide: Vec<f32> = counts
        .iter()
        .map(|&c| (avail * c as f32 / sum as f32).max(MIN_SEGMENT))
        .collect();
    let scale = avail / wide.iter().sum::<f32>();
    wide.into_iter().map(|w| w * scale).collect()
}

fn role_color(role: FileRole) -> Color32 {
    match role {
        // Blue and violet, then greys: calm, and apart from the tiles' change colors.
        FileRole::Source => theme::chart_blue(),
        FileRole::Test => theme::chart_violet(),
        FileRole::Config => theme::text_muted(),
        FileRole::Docs => theme::text_muted().gamma_multiply(0.5),
    }
}

fn role_name(role: FileRole) -> &'static str {
    let t = &i18n::t().windows;
    match role {
        FileRole::Source => t.pr_role_source,
        FileRole::Test => t.pr_role_tests,
        FileRole::Config => t.pr_role_config,
        FileRole::Docs => t.pr_role_docs,
    }
}

pub fn show(ui: &mut Ui, state: &mut ChangesReviewState) {
    let t = &i18n::t().windows;
    let Some(review) = state.review.as_ref() else {
        return;
    };
    let files_line = (t.pr_summary)(review.files.len());
    let (added, removed) = (review.total_added(), review.total_removed());
    let roles = composition(&review.files);
    // A PR's number and title are always on show, whatever else `gh` could or could not tell.
    let title = review
        .pr_state
        .is_some()
        .then_some(review.source_label.as_str())
        .filter(|l| !l.is_empty());
    let row_h = ROW_H + if title.is_some() { TITLE_H } else { 0.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - 0.5,
        egui::Stroke::new(1.0, theme::border()),
    );
    // The right group (color choice) is drawn first, so that what it takes is known; the totals and the bar under them share what is left of the row.
    let inner_rect = rect.shrink2(vec2(10.0, 0.0));
    let right_room = Rect::from_min_max(
        egui::pos2(
            inner_rect.left() + inner_rect.width() * 0.4,
            inner_rect.top(),
        ),
        inner_rect.max,
    );
    let mut right_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right_room)
            .layout(Layout::right_to_left(Align::Center)),
    );
    right_ui.set_clip_rect(right_room.intersect(ui.clip_rect()));
    let modes = [
        (ColorMode::Change, t.pr_color_change),
        (ColorMode::Risk, t.pr_color_risk),
    ];
    let on = modes.iter().position(|(m, _)| *m == state.color_mode);
    let labels = [modes[0].1, modes[1].1];
    if let Some(i) = segmented(&mut right_ui, &labels, on) {
        state.color_mode = modes[i].0;
    }
    if right_ui.available_width() > 70.0 {
        right_ui.label(
            RichText::new(t.pr_color_by)
                .small()
                .color(theme::text_muted()),
        );
    }
    let left = Rect::from_min_max(
        egui::pos2(inner_rect.left(), inner_rect.top() + TOP_PAD),
        egui::pos2(right_ui.min_rect().left() - 16.0, inner_rect.bottom()),
    );
    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(left)
            .layout(Layout::top_down(Align::Min)),
    );
    left_ui.set_clip_rect(left.intersect(ui.clip_rect()));
    let ui = &mut left_ui;
    if let Some(title) = title {
        ui.add(egui::Label::new(RichText::new(title).strong().color(theme::text())).truncate())
            .on_hover_text(title);
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.label(RichText::new(files_line).strong().color(theme::text()))
            .on_hover_text(t.pr_keys_tip);
        ui.label(RichText::new("\u{b7}").color(theme::text_muted()));
        ui.label(
            RichText::new(format!("+{added}"))
                .strong()
                .color(theme::ok()),
        );
        ui.label(
            RichText::new(format!("\u{2212}{removed}"))
                .strong()
                .color(theme::danger()),
        );
        // Where the PR stands; informs only, the review is the same whatever it says.
        if let Some(pr) = review.pr_state {
            let (word, color) = match pr {
                PrState::Open => (t.pr_state_open, theme::ok()),
                PrState::Draft => (t.pr_state_draft, theme::text_muted()),
                PrState::Merged => (t.pr_state_merged, theme::chart_violet()),
                PrState::Closed => (t.pr_state_closed, theme::danger()),
            };
            ui.scope(|ui| controls::badge(ui, word, color))
                .response
                .on_hover_text(&review.source_label);
        }
    });
    ui.add_space(2.0);
    composition_bar(ui, &roles, ui.available_width().clamp(36.0, 560.0));
}

/// One control of joined options, the chosen one filled; the index clicked, if any.
fn segmented(ui: &mut Ui, labels: &[&str], on: Option<usize>) -> Option<usize> {
    let font = TextStyle::Button.resolve(ui.style());
    let pad = ui.spacing().button_padding;
    let height = ui.spacing().interact_size.y;
    let cells: Vec<_> = labels
        .iter()
        .map(|l| {
            ui.painter()
                .layout_no_wrap((*l).to_owned(), font.clone(), theme::text())
        })
        .collect();
    let widths: Vec<f32> = cells.iter().map(|g| g.size().x + 2.0 * pad.x).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum(), height), Sense::hover());
    let radius = egui::CornerRadius::same(theme::BUTTON_RADIUS);
    ui.painter().rect_filled(rect, radius, theme::bg_panel());
    let mut clicked = None;
    let mut x = rect.left();
    for (i, (galley, w)) in cells.into_iter().zip(widths).enumerate() {
        let cell = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, height));
        let resp = ui.interact(cell, ui.scope_id().with(("segment", i)), Sense::click());
        let chosen = on == Some(i);
        if chosen {
            ui.painter()
                .rect_filled(cell.shrink(2.0), radius, theme::accent_fill());
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(cell.shrink(2.0), radius, theme::text().gamma_multiply(0.08));
        }
        let color = if chosen {
            theme::on_accent()
        } else {
            theme::text()
        };
        ui.painter()
            .galley(cell.center() - galley.size() / 2.0, galley, color);
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w;
    }
    ui.painter().rect_stroke(
        rect,
        radius,
        egui::Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    clicked
}

/// One segment per role, wide as its share of the files, with its name and count under it when
/// they fit.
fn composition_bar(ui: &mut Ui, roles: &[(FileRole, usize)], width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, BAR_H + 18.0), Sense::hover());
    let counts: Vec<usize> = roles.iter().map(|r| r.1).collect();
    let font: FontId = TextStyle::Small.resolve(ui.style());
    let mut x = rect.left();
    for ((role, count), w) in roles.iter().zip(segment_widths(&counts, width)) {
        let bar = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, BAR_H));
        ui.painter().rect_filled(bar, 0.0, role_color(*role));
        let label = format!("{} {count}", role_name(*role));
        let galley = ui
            .painter()
            .layout_no_wrap(label.clone(), font.clone(), theme::text_muted());
        if galley.size().x <= w {
            ui.painter().galley(
                egui::pos2(x, bar.bottom() + 3.0),
                galley,
                theme::text_muted(),
            );
        }
        let cell = Rect::from_min_size(egui::pos2(x, rect.top()), vec2(w, rect.height()));
        ui.interact(
            cell,
            ui.scope_id().with(("role", *role as u8)),
            Sense::hover(),
        )
        .on_hover_text(label);
        x += w + BAR_GAP;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::changes_review::{ChangeStatus, Risk};

    fn file(role: FileRole) -> ReviewFile {
        ReviewFile {
            path: "x".into(),
            from: None,
            status: ChangeStatus::Modified,
            added: 1,
            removed: 0,
            role,
            risk: Risk::Low,
            reasons: Vec::new(),
        }
    }

    #[test]
    fn the_composition_lists_present_roles_in_a_fixed_order() {
        let files = [
            file(FileRole::Docs),
            file(FileRole::Source),
            file(FileRole::Source),
            file(FileRole::Test),
        ];
        assert_eq!(
            composition(&files),
            vec![
                (FileRole::Source, 2),
                (FileRole::Test, 1),
                (FileRole::Docs, 1)
            ]
        );
        assert!(composition(&[]).is_empty());
    }

    #[test]
    fn segments_share_the_width_by_file_count_and_never_vanish() {
        let w = segment_widths(&[6, 3, 1], 200.0);
        assert_eq!(w.len(), 3);
        assert!((w.iter().sum::<f32>() + 2.0 * BAR_GAP - 200.0).abs() < 1e-3);
        assert!(w[0] > w[1] && w[1] > w[2]);
        let tiny = segment_widths(&[300, 1], 200.0);
        assert!(tiny[1] > 3.0, "{tiny:?}");
        assert!(segment_widths(&[], 100.0).is_empty());
        assert!(segment_widths(&[0], 100.0).is_empty());
    }
}
