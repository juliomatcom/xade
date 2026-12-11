//! The header strip shared by every window kind.

use egui::{Align, Layout};

use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::icons;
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
    let t = &crate::i18n::t().windows;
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
                if controls::close_window_button(
                    ui,
                    icons::CLOSE,
                    close_tip,
                    &keymap::shortcut_text(Action::CloseWindow),
                )
                .clicked()
                {
                    out.close = true;
                }
                let (glyph, tip) = if collapsed {
                    (icons::RESTORE, t.win_expand)
                } else {
                    (icons::COLLAPSE, t.win_collapse)
                };
                if controls::window_button(ui, glyph, tip, "").clicked() {
                    out.collapse = true;
                }
                let (glyph, tip) = if maximized {
                    (icons::RESTORE, t.win_restore)
                } else {
                    (icons::MAXIMIZE, t.win_maximize)
                };
                if controls::window_button(ui, glyph, tip, &keymap::shortcut_text(Action::Maximize))
                    .clicked()
                {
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
        let max_label = if maximized {
            t.win_restore
        } else {
            t.win_maximize
        };
        let max_btn =
            egui::Button::new(max_label).shortcut_text(keymap::shortcut_text(Action::Maximize));
        if ui.add(max_btn).clicked() {
            out.maximize = true;
            ui.close();
        }
        let col_label = if collapsed {
            t.win_expand
        } else {
            t.win_collapse
        };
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
