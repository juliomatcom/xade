//! Window chrome shared by every window kind: the header strip and its badge.

use egui::class::HasClasses as _;
use egui::{Align, Layout, RichText};

use crate::icons;
use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::windows::session::{ViewOut, HEADER_HEIGHT};

/// What the header shows of its window.
pub struct HeaderState {
    pub maximized: bool,
    pub collapsed: bool,
    pub focused: bool,
}

/// The header: maximize / collapse / close on the right, then `badge` (the window's kind) right
/// beside them, and `left` fills the rest. Right-clicking opens the window's header menu.
pub fn header(
    ui: &mut egui::Ui,
    state: HeaderState,
    close_tip: &str,
    out: &mut ViewOut,
    badge: &dyn Fn(&mut egui::Ui),
    left: impl FnOnce(&mut egui::Ui),
) {
    header_with_menu(ui, state, close_tip, out, badge, left, |_| {});
}

/// Like [`header`], adding `menu` items at the top of the right-click context menu.
pub fn header_with_menu(
    ui: &mut egui::Ui,
    state: HeaderState,
    close_tip: &str,
    out: &mut ViewOut,
    badge: &dyn Fn(&mut egui::Ui),
    left: impl FnOnce(&mut egui::Ui),
    menu: impl FnOnce(&mut egui::Ui),
) {
    let HeaderState {
        maximized,
        collapsed,
        focused,
    } = state;
    let resp = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 10,
            right: 10,
            top: 8,
            bottom: 6,
        })
        .show(ui, |ui| {
            // The bar's text is chrome, not content: selecting it must not offer Copy / Quote.
            ui.style_mut().interaction.selectable_labels = false;
            ui.set_height(HEADER_HEIGHT - 14.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .small_button(icons::CLOSE)
                    .on_hover_text(close_tip)
                    .clicked()
                {
                    out.close = true;
                }
                let (glyph, tip) = if collapsed {
                    (icons::RESTORE, "Expand")
                } else {
                    (icons::COLLAPSE, "Collapse")
                };
                if ui.small_button(glyph).on_hover_text(tip).clicked() {
                    out.collapse = true;
                }
                let (glyph, tip) = if maximized {
                    (icons::RESTORE, "Restore")
                } else {
                    (icons::MAXIMIZE, "Maximize")
                };
                if ui.small_button(glyph).on_hover_text(tip).clicked() {
                    out.maximize = true;
                }
                badge(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), left);
            });
        })
        .response;
    if focused {
        let line = egui::Rect::from_min_size(resp.rect.min, egui::vec2(resp.rect.width(), 2.0));
        ui.painter().rect_filled(line, 0.0, theme::accent());
    }
    resp.container_context_menu(|ui| {
        menu(ui);
        let max_label = if maximized { "Restore" } else { "Maximize" };
        let max_btn =
            egui::Button::new(max_label).shortcut_text(keymap::shortcut_text(Action::Maximize));
        if ui.add(max_btn).clicked() {
            out.maximize = true;
            ui.close();
        }
        let col_label = if collapsed { "Expand" } else { "Collapse" };
        if ui.button(col_label).clicked() {
            out.collapse = true;
            ui.close();
        }
        let close_btn =
            egui::Button::new(close_tip).shortcut_text(keymap::shortcut_text(Action::CloseWindow));
        if ui.add(close_btn).clicked() {
            out.close = true;
            ui.close();
        }
    });
}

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

/// A button for the main action: filled, with `on_accent` text.
pub fn primary_button<'a>(text: impl Into<RichText>) -> egui::Button<'a> {
    egui::Button::new(text.into().color(theme::on_accent())).fill(theme::accent_fill())
}

/// A composer's Stop button (`label` includes its glyph).
pub fn stop_button<'a>(label: String) -> egui::Button<'a> {
    egui::Button::new(RichText::new(label).color(theme::danger())).with_class(theme::STOP_CLASS)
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
    badge(ui, "File", theme::text_muted());
}

/// A window header's badge: every kind shares one muted color, focused or not.
pub fn header_badge(ui: &mut egui::Ui, text: &str) {
    badge(ui, text, theme::text_muted());
}
