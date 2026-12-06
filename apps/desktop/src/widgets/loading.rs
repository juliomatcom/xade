//! The loading overlay: the app, or one window, washed out under a spinner and what is being
//! waited for.

use egui::{
    Align2, Color32, CornerRadius, FontId, Id, LayerId, Order, Painter, Rect, Sense, Stroke,
    StrokeKind,
};

use crate::settings::theme;

const SPINNER: f32 = 22.0;
const GAP: f32 = 14.0;
const PADDING: egui::Vec2 = egui::vec2(28.0, 22.0);

/// Covers the app and takes its clicks. Call it every frame for as long as the wait lasts.
pub fn show(ctx: &egui::Context, label: &str) {
    let id = Id::unique("loading_overlay");
    egui::Modal::new(id.with("clicks"))
        .backdrop_color(Color32::TRANSPARENT)
        .frame(egui::Frame::NONE)
        .show(ctx, |_| {});
    // Painted straight onto a layer: an area or a modal is invisible on its first frame and
    // then fades in, while the work behind this overlay may block the very next frame.
    let painter = ctx.layer_painter(LayerId::new(Order::Tooltip, id));
    paint(&painter, ctx.content_rect(), label);
}

/// Like `show`, over `area` of one window only; call it after that window's content.
pub fn show_over(ui: &mut egui::Ui, area: Rect, label: &str) {
    ui.interact(
        area,
        ui.scope_id().with("loading_overlay"),
        Sense::click_and_drag(),
    );
    paint(ui.painter(), area, label);
}

fn paint(painter: &Painter, area: Rect, label: &str) {
    painter.rect_filled(
        area,
        CornerRadius::ZERO,
        theme::bg_app().gamma_multiply(0.8),
    );
    let text = painter.layout_no_wrap(label.to_owned(), FontId::proportional(18.0), theme::text());
    let content = egui::vec2(SPINNER + GAP + text.size().x, SPINNER.max(text.size().y));
    let card = Rect::from_center_size(area.center(), content + 2.0 * PADDING);
    painter.rect(
        card,
        CornerRadius::ZERO,
        theme::bg_raised(),
        Stroke::new(1.0, theme::border_strong()),
        StrokeKind::Inside,
    );
    let inner = card.shrink2(PADDING);
    let spinner = Align2::LEFT_CENTER.align_size_within_rect(egui::Vec2::splat(SPINNER), inner);
    crate::widgets::paint_spinner(painter, spinner);
    let at = egui::pos2(
        spinner.right() + GAP,
        inner.center().y - text.size().y / 2.0,
    );
    painter.galley(at, text, theme::text());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The work it covers may block the next frame, so the first one has to show it.
    #[test]
    fn the_overlay_is_fully_visible_on_its_first_frame() {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| show(ui.ctx(), "Working"));
        out.textures_delta.clear();
        let label = out.shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "Working" => Some(t.opacity_factor),
            _ => None,
        });
        assert_eq!(label, Some(1.0));
    }
}
