//! The strip under a window's tab bar, shared by every window kind: its badge and what the
//! window shows of itself. Maximize, collapse and close live on the pane's tab bar.

use egui::{Align, Layout};

use crate::windows::session::HEADER_HEIGHT;

/// The header: `badge` (the window's kind) at the right edge, and `left` fills the rest.
pub fn header(ui: &mut egui::Ui, badge: &dyn Fn(&mut egui::Ui), left: impl FnOnce(&mut egui::Ui)) {
    strip(ui, badge, left);
}

/// Like [`header`]; right-clicking the strip opens a context menu of `menu`'s items.
pub fn header_with_menu(
    ui: &mut egui::Ui,
    badge: &dyn Fn(&mut egui::Ui),
    left: impl FnOnce(&mut egui::Ui),
    menu: impl FnOnce(&mut egui::Ui),
) {
    strip(ui, badge, left).container_context_menu(menu);
}

fn strip(
    ui: &mut egui::Ui,
    badge: &dyn Fn(&mut egui::Ui),
    left: impl FnOnce(&mut egui::Ui),
) -> egui::Response {
    egui::Frame::new()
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
                badge(ui);
                ui.with_layout(Layout::left_to_right(Align::Center), left);
            });
        })
        .response
}
