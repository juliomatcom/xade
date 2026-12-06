//! The keymaps modal: every shortcut of the current keymap, grouped.

use egui::RichText;

use crate::settings::keymap::{self, Action, Show, GROUPS};
use crate::settings::theme;

/// Draws the modal; returns true when it should close.
pub fn show(ctx: &egui::Context, send_on_enter: bool) -> bool {
    let mac = cfg!(target_os = "macos");
    let km = keymap::current();
    let t = &crate::i18n::t().settings;
    let resp = crate::ui::modal(ctx, egui::Id::unique("keymaps")).show(ctx, |ui| {
        ui.set_width(460.0);
        ui.label(theme::title(t.keymaps_title, 16.0));
        ui.add_space(6.0);
        for group in GROUPS {
            let name = group.name();
            ui.label(RichText::new(name).small().color(theme::text_muted()));
            egui::Grid::new(("keymaps_group", name))
                .num_columns(2)
                .spacing([16.0, 4.0])
                .show(ui, |ui| {
                    for b in km
                        .bindings()
                        .iter()
                        .filter(|b| b.group == group && b.show != Show::Hidden)
                    {
                        ui.label(b.title.get());
                        let key_label = match b.action {
                            Action::Send if send_on_enter => "Enter".to_string(),
                            Action::SendOther if send_on_enter => {
                                keymap::send_other_label(&km, send_on_enter, mac)
                            }
                            _ => km.label(b, mac),
                        };
                        egui::Frame::new()
                            .fill(theme::bg_hover())
                            .inner_margin(egui::Margin::symmetric(6, 1))
                            .show(ui, |ui| {
                                ui.label(RichText::new(key_label).monospace());
                            });
                        ui.end_row();
                    }
                });
            ui.add_space(6.0);
        }
        ui.label(
            RichText::new(t.keymaps_hint)
                .small()
                .color(theme::text_muted()),
        );
    });
    resp.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_headless_and_closes_on_escape() {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let run = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut closed = false;
            ctx.run_pass(input, |ctx| closed = show(ctx, true))
                .drop_without_applying_deltas();
            closed
        };
        assert!(!run(vec![]));
        assert!(!run(vec![]));
        let esc = egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        assert!(run(vec![esc]));
    }
}
