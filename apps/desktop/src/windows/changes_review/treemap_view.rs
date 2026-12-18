//! The treemap pane: folder frames, one tile per changed file, and the box of hidden files. It
//! paints what `ChangesReviewState::treemap` laid out and reports which tile was clicked.

use std::sync::Arc;

use egui::text::{LayoutJob, TextFormat, TextWrapping};
use egui::{
    vec2, Align2, Color32, FontId, Galley, Painter, Pos2, Rect, RichText, Sense, Shape, Stroke,
    StrokeKind, TextStyle, Ui, Vec2, WidgetInfo,
};

use super::state::{ChangesReviewState, ColorMode};
use crate::i18n;
use crate::settings::theme;
use crate::ui::{controls, icons};
use crate::workspace::changes_review::treemap::{Layout, HEADER};
use crate::workspace::changes_review::{ChangeStatus, ReviewFile, Risk};

/// Space around the treemap inside its pane.
const MARGIN: f32 = 8.0;
const HIDDEN_BOX_H: f32 = 26.0;
/// A tile smaller than this draws no text.
const MIN_TEXT: Vec2 = vec2(28.0, 18.0);
/// A tile with room for a second line, the changed line counts.
const MIN_STATS: Vec2 = vec2(60.0, 34.0);
/// A tile this big shows its risk chip even when the risk is low.
const BIG: Vec2 = vec2(110.0, 50.0);
const CHIP: Vec2 = vec2(14.0, 12.0);

/// How much a tile of `size` can say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    Nothing,
    Name,
    NameAndLines,
}

fn detail(size: Vec2) -> Detail {
    if size.x < MIN_TEXT.x || size.y < MIN_TEXT.y {
        Detail::Nothing
    } else if size.x >= MIN_STATS.x && size.y >= MIN_STATS.y {
        Detail::NameAndLines
    } else {
        Detail::Name
    }
}

/// Whether a tile of `size` carries the chip of its `risk`: Medium and High always (when it
/// fits), Low only on a big tile.
fn shows_chip(size: Vec2, risk: Risk) -> bool {
    size.x >= 40.0
        && size.y >= 22.0
        && (risk >= Risk::Medium || (size.x >= BIG.x && size.y >= BIG.y))
}

fn tile_color(mode: ColorMode, status: ChangeStatus, risk: Risk) -> Color32 {
    match mode {
        ColorMode::Change => match status {
            ChangeStatus::Added => theme::ok().gamma_multiply(0.42),
            ChangeStatus::Modified => theme::chart_yellow().gamma_multiply(0.42),
            ChangeStatus::Deleted => theme::danger().gamma_multiply(0.42),
            ChangeStatus::Renamed => theme::chart_violet().gamma_multiply(0.42),
        },
        ColorMode::Risk => match risk {
            Risk::Low => theme::text_muted().gamma_multiply(0.16),
            Risk::Medium => theme::warn().gamma_multiply(0.5),
            Risk::High => theme::danger().gamma_multiply(0.6),
        },
    }
}

pub fn risk_color(risk: Risk) -> Color32 {
    match risk {
        Risk::Low => theme::text_muted(),
        Risk::Medium => theme::warn(),
        Risk::High => theme::danger(),
    }
}

pub fn risk_word(risk: Risk) -> &'static str {
    let t = &i18n::t().windows;
    match risk {
        Risk::Low => t.pr_risk_low,
        Risk::Medium => t.pr_risk_medium,
        Risk::High => t.pr_risk_high,
    }
}

pub fn status_word(status: ChangeStatus) -> &'static str {
    let t = &i18n::t().windows;
    match status {
        ChangeStatus::Added => t.pr_status_added,
        ChangeStatus::Modified => t.pr_status_modified,
        ChangeStatus::Deleted => t.pr_status_deleted,
        ChangeStatus::Renamed => t.pr_status_renamed,
    }
}

/// One line of text on one row, cut with an ellipsis at `max_w`.
fn one_line(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_string(), TextFormat::simple(font, color));
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    painter.layout_job(job)
}

/// Draws the treemap and the hidden-files box inside `pane`. Returns the path of the tile clicked.
pub fn show(ui: &mut Ui, pane: Rect, state: &mut ChangesReviewState) -> Option<String> {
    ui.painter()
        .rect_filled(pane, theme::pane_bottom_radius(), theme::bg_terminal());
    let hidden = state.review.as_ref().map_or(0, |r| r.hidden.len());
    let bottom = if hidden > 0 {
        HIDDEN_BOX_H + 2.0 * MARGIN
    } else {
        MARGIN
    };
    let area = Rect::from_min_max(
        pane.min + vec2(MARGIN, MARGIN),
        pane.max - vec2(MARGIN, bottom),
    );
    let mut clicked = None;
    if area.width() > 0.0 && area.height() > 0.0 {
        let layout = state.treemap(area.size());
        // The canvas is as large as its tiles need, so what exceeds the pane scrolls both ways.
        let mut pane_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        pane_ui.set_clip_rect(area.intersect(ui.clip_rect()));
        egui::ScrollArea::both()
            .id_salt("pr_treemap")
            .auto_shrink([false, false])
            .show(&mut pane_ui, |ui| {
                let (canvas, _) = ui.allocate_exact_size(layout.size, Sense::hover());
                clicked = paint_tiles(ui, canvas, &layout, state);
            });
    }
    if hidden > 0 {
        let box_rect = Rect::from_min_max(
            egui::pos2(pane.left() + MARGIN, pane.bottom() - MARGIN - HIDDEN_BOX_H),
            pane.max - vec2(MARGIN, MARGIN),
        );
        if hidden_box(ui, box_rect, hidden) {
            state.show_hidden = true;
        }
    }
    hidden_window(ui.ctx(), pane, state);
    clicked
}

fn paint_tiles(
    ui: &mut Ui,
    area: Rect,
    layout: &Layout,
    state: &ChangesReviewState,
) -> Option<String> {
    let Some(review) = &state.review else {
        return None;
    };
    let t = &i18n::t().windows;
    let painter = ui
        .painter()
        .with_clip_rect(area.expand(1.0).intersect(ui.clip_rect()));
    let offset = area.min.to_vec2();
    let small = TextStyle::Small.resolve(ui.style());
    let mut clicked = None;
    for frame in &layout.frames {
        let r = frame.rect.translate(offset);
        painter.rect_filled(r, 0.0, theme::bg_panel());
        painter.rect_stroke(
            r,
            0.0,
            Stroke::new(1.0, theme::border()),
            StrokeKind::Inside,
        );
        if r.width() >= 30.0 && r.height() >= HEADER {
            let g = one_line(
                &painter,
                &frame.label,
                small.clone(),
                theme::text_muted(),
                r.width() - 8.0,
            );
            painter.galley(r.min + vec2(4.0, 2.0), g, theme::text_muted());
        }
    }
    let mut selected_rect = None;
    for tile in &layout.tiles {
        let Some(file) = review.files.get(tile.index) else {
            continue;
        };
        let r = tile.rect.translate(offset);
        if !ui.is_rect_visible(r) {
            continue;
        }
        let id = ui.scope_id().with(("pr_tile", &file.path));
        let resp = ui.interact(r, id, Sense::click());
        resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, &file.path));
        let risk = state.risk_of(file);
        let reviewed = state.is_reviewed(&file.path);
        let inner = if r.width() > 3.0 && r.height() > 3.0 {
            r.shrink(0.5)
        } else {
            r
        };
        let dim = if reviewed { 0.45 } else { 1.0 };
        painter.rect_filled(
            inner,
            0.0,
            tile_color(state.color_mode, file.status, risk).gamma_multiply(dim),
        );
        paint_tile_text(&painter, inner, file, risk, reviewed, &small);
        if resp.hovered() {
            painter.rect_filled(inner, 0.0, theme::text().gamma_multiply(0.1));
            painter.rect_stroke(
                inner,
                0.0,
                Stroke::new(1.0, theme::text_muted()),
                StrokeKind::Inside,
            );
        }
        if state.selected.as_deref() == Some(file.path.as_str()) {
            selected_rect = Some(inner);
        }
        if resp.clicked() {
            clicked = Some(file.path.clone());
        }
        resp.on_hover_ui(|ui| {
            ui.label(RichText::new(&file.path).monospace());
            ui.label(
                RichText::new(format!(
                    "{} \u{b7} +{} \u{2212}{} \u{b7} {}",
                    status_word(file.status),
                    file.added,
                    file.removed,
                    role_word(file.role)
                ))
                .color(theme::text_muted()),
            );
            ui.label(RichText::new((t.pr_tip_risk)(risk_word(risk))).color(risk_color(risk)));
            if let Some(v) = state.verdicts.get(&file.path).filter(|v| !v.why.is_empty()) {
                ui.add(egui::Label::new(&v.why).wrap());
            }
            for reason in &file.reasons {
                ui.label(RichText::new(reason_text(*reason)).small());
            }
        });
    }
    // The selection last, so a neighbor's edge never covers it.
    if let Some(r) = selected_rect {
        painter.rect_stroke(r, 0.0, Stroke::new(2.0, theme::text()), StrokeKind::Inside);
    }
    clicked
}

fn paint_tile_text(
    painter: &Painter,
    r: Rect,
    file: &ReviewFile,
    risk: Risk,
    reviewed: bool,
    font: &FontId,
) {
    let level = detail(r.size());
    if level == Detail::Nothing {
        return;
    }
    let fade = if reviewed { 0.55 } else { 1.0 };
    let chip = shows_chip(r.size(), risk);
    if chip {
        let c = Rect::from_min_size(egui::pos2(r.right() - 3.0 - CHIP.x, r.top() + 3.0), CHIP);
        painter.rect_filled(
            c,
            controls::BADGE_RADIUS,
            risk_color(risk).gamma_multiply(fade),
        );
        let letter = risk_word(risk)
            .chars()
            .next()
            .map_or_else(String::new, |ch| ch.to_uppercase().to_string());
        painter.text(
            c.center(),
            Align2::CENTER_CENTER,
            letter,
            font.clone(),
            theme::bg_terminal(),
        );
    }
    let name = file.path.rsplit('/').next().unwrap_or(&file.path);
    let name_w = r.width() - 8.0 - if chip { CHIP.x + 3.0 } else { 0.0 };
    let g = one_line(
        painter,
        name,
        font.clone(),
        theme::text().gamma_multiply(fade),
        name_w,
    );
    painter.galley(r.min + vec2(4.0, 3.0), g, theme::text());
    if level == Detail::NameAndLines {
        let lines = format!("+{} \u{2212}{}", file.added, file.removed);
        let g = one_line(
            painter,
            &lines,
            font.clone(),
            theme::text_muted().gamma_multiply(fade),
            r.width() - 8.0,
        );
        painter.galley(
            r.min + vec2(4.0, 3.0 + font.size + 2.0),
            g,
            theme::text_muted(),
        );
    }
    if reviewed {
        painter.text(
            egui::pos2(r.right() - 4.0, r.bottom() - 3.0),
            Align2::RIGHT_BOTTOM,
            icons::APPROVE,
            FontId::proportional(12.0),
            theme::ok(),
        );
    }
}

pub fn role_word(role: crate::workspace::changes_review::FileRole) -> &'static str {
    use crate::workspace::changes_review::FileRole;
    let t = &i18n::t().windows;
    match role {
        FileRole::Source => t.pr_role_source,
        FileRole::Test => t.pr_role_tests,
        FileRole::Config => t.pr_role_config,
        FileRole::Docs => t.pr_role_docs,
    }
}

/// A heuristic reason as a sentence.
pub fn reason_text(reason: crate::workspace::changes_review::RiskReason) -> &'static str {
    use crate::workspace::changes_review::RiskReason;
    let t = &i18n::t().windows;
    match reason {
        RiskReason::SensitivePath => t.pr_reason_sensitive,
        RiskReason::Manifest => t.pr_reason_manifest,
        RiskReason::DeletedCode => t.pr_reason_deleted,
        RiskReason::LargeChange => t.pr_reason_large,
        RiskReason::NoTestChange => t.pr_reason_no_tests,
    }
}

/// The dashed box under the treemap: how many files are left off, and a link to list them.
fn hidden_box(ui: &mut Ui, rect: Rect, count: usize) -> bool {
    let t = &i18n::t().windows;
    let pts = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
        rect.left_top(),
    ];
    ui.painter().extend(Shape::dashed_line(
        &pts,
        Stroke::new(1.0, theme::border_strong()),
        4.0,
        3.0,
    ));
    let mut show = false;
    let inner = egui::UiBuilder::new()
        .max_rect(rect.shrink2(vec2(10.0, 0.0)))
        .layout(egui::Layout::left_to_right(egui::Align::Center));
    ui.scope_builder(inner, |ui| {
        ui.label(
            RichText::new((t.pr_hidden)(count))
                .small()
                .color(theme::text_muted()),
        );
        let link = egui::Label::new(
            RichText::new(t.pr_hidden_show)
                .small()
                .underline()
                .color(theme::accent()),
        )
        .sense(Sense::click());
        let resp = ui.add(link).on_hover_cursor(egui::CursorIcon::PointingHand);
        resp.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, t.pr_hidden_show));
        show = resp.clicked();
    });
    show
}

/// The list of the hidden files, in a small window over the pane's bottom left.
fn hidden_window(ctx: &egui::Context, pane: Rect, state: &mut ChangesReviewState) {
    if !state.show_hidden {
        return;
    }
    let t = &i18n::t().windows;
    let mut open = true;
    let hidden = state
        .review
        .as_ref()
        .map(|r| r.hidden.clone())
        .unwrap_or_default();
    egui::Window::new(t.pr_hidden_title)
        .open(&mut open)
        .collapsible(false)
        .resizable(true)
        // Above the app's windows: they come to the top when clicked, and this one (a `Middle`
        // window like them) would sink behind its own pane, still open but out of sight.
        .order(egui::Order::Foreground)
        .default_width(420.0)
        .pivot(Align2::LEFT_BOTTOM)
        .default_pos(Pos2::new(pane.left() + 8.0, pane.bottom() - 44.0))
        .show(ctx, |ui| {
            ui.label(
                RichText::new(t.pr_hidden_note)
                    .small()
                    .color(theme::text_muted()),
            );
            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .max_height(240.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for file in &hidden {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(format!("+{}", file.added)).color(theme::ok()));
                            ui.label(
                                RichText::new(format!("\u{2212}{}", file.removed))
                                    .color(theme::danger()),
                            );
                            ui.add(
                                egui::Label::new(RichText::new(&file.path).monospace()).truncate(),
                            );
                        });
                    }
                });
        });
    state.show_hidden = open;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiny_tiles_draw_no_text_and_roomy_ones_draw_more() {
        assert_eq!(detail(vec2(27.0, 40.0)), Detail::Nothing);
        assert_eq!(detail(vec2(60.0, 17.0)), Detail::Nothing);
        assert_eq!(detail(vec2(28.0, 18.0)), Detail::Name);
        assert_eq!(detail(vec2(59.0, 60.0)), Detail::Name);
        assert_eq!(detail(vec2(60.0, 34.0)), Detail::NameAndLines);
    }

    #[test]
    fn the_chip_marks_risky_tiles_and_big_ones() {
        let (small, mid, big) = (vec2(50.0, 30.0), vec2(30.0, 30.0), vec2(150.0, 80.0));
        assert!(shows_chip(small, Risk::High));
        assert!(shows_chip(small, Risk::Medium));
        assert!(!shows_chip(small, Risk::Low));
        assert!(shows_chip(big, Risk::Low));
        assert!(!shows_chip(mid, Risk::High), "no room beside a name");
    }
}
