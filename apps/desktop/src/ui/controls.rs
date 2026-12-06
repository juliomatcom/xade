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
