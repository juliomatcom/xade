//! Reusable pieces of the session windows.

pub mod about_modal;
pub mod changes_summary;
pub mod delete_modal;
pub mod diff_modal;
pub mod file_picker;
pub mod help_modal;
pub mod keymaps_modal;
pub mod markdown;
pub mod multi_modal;
pub mod path_links;
pub mod quit_modal;
pub mod rich_blocks;
pub mod rich_message;
pub mod scroll_list;
pub mod scroll_nav;
pub mod selection_menu;
pub mod session_picker;
pub mod status_modal;
pub mod tool_card;
pub mod working;

/// Redraw interval of a spinner on screen.
pub const SPINNER_FRAME: std::time::Duration = std::time::Duration::from_millis(50);

/// egui's spinner, drawn the same way, but it asks for a frame every `SPINNER_FRAME` and none
/// while off screen; egui's asks for every frame, which redraws every window at the monitor rate.
pub fn spinner(ui: &mut egui::Ui, size: f32, color: Option<egui::Color32>) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let color = color.unwrap_or_else(|| ui.visuals().strong_text_color());
    let radius = size * 0.5 - 2.0;
    let n_points = (radius.round() as u32).clamp(8, 128);
    let time = ui.input(|i| i.time);
    let start = time * std::f64::consts::TAU;
    let end = start + 240f64.to_radians() * time.sin();
    let points = (0..n_points)
        .map(|i| {
            let angle = egui::lerp(start..=end, f64::from(i) / f64::from(n_points));
            let (sin, cos) = angle.sin_cos();
            rect.center() + radius * egui::vec2(cos as f32, sin as f32)
        })
        .collect();
    ui.painter()
        .add(egui::Shape::line(points, egui::Stroke::new(3.0, color)));
    ui.ctx().request_repaint_after(SPINNER_FRAME);
    response
}

/// Space between a modal's edge and its content, so dialogs do not feel tight.
pub const MODAL_MARGIN: i8 = 24;

/// A modal with the project's padding; every dialog starts here.
pub fn modal(ctx: &egui::Context, id: egui::Id) -> egui::Modal {
    egui::Modal::new(id).frame(
        egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::same(MODAL_MARGIN)),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The repaint delay the last of a few passes asks for, with a 12 px spinner placed at `y`
    /// in a 100 px tall screen.
    fn delay(y: f32) -> Option<std::time::Duration> {
        let ctx = egui::Context::default();
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(100.0, 100.0),
            )),
            ..Default::default()
        };
        let mut out = None;
        // The first passes may repaint for their own setup; the last one settles.
        for _ in 0..3 {
            let full = ctx.run_ui(input(), |ui| {
                ui.add_space(y);
                spinner(ui, 12.0, None);
            });
            out = full
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map(|v| v.repaint_delay);
            full.drop_without_applying_deltas();
        }
        out
    }

    #[test]
    fn a_spinner_asks_for_throttled_frames_only_while_on_screen() {
        let shown = delay(10.0).unwrap();
        assert!(
            shown <= SPINNER_FRAME && !shown.is_zero(),
            "on screen: {shown:?}"
        );
        let hidden = delay(500.0).unwrap();
        assert!(hidden > SPINNER_FRAME, "off screen: {hidden:?}");
    }
}
