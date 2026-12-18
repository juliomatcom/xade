//! Shared UI primitives: icons, controls, loading and scrolling widgets, pickers and modal helpers.

pub mod controls;
pub mod fade_out;
pub mod file_picker;
pub mod icons;
pub mod image_placeholder;
pub mod loading;
pub mod scroll_list;
pub mod scroll_nav;
pub mod search_select;
pub mod selection_menu;
pub mod splitter;
pub mod text_drag;
pub mod working;

/// Redraw interval of a spinner on screen.
pub const SPINNER_FRAME: std::time::Duration = std::time::Duration::from_millis(50);

/// egui's spinner, drawn the same way in the accent color, but it asks for a frame every
/// `SPINNER_FRAME` and none while off screen; egui's asks for every frame, which redraws every
/// window at the monitor rate.
pub fn spinner(ui: &mut egui::Ui, size: f32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_spinner(ui.painter(), rect);
    }
    response
}

/// One frame of `spinner` filling the square `rect`; asks for the next.
pub fn paint_spinner(painter: &egui::Painter, rect: egui::Rect) {
    let stroke_w = (rect.height() * 0.18).clamp(2.0, 3.0);
    let radius = (rect.height() - stroke_w) * 0.5 - 0.5;
    let n_points = ((radius * 4.0).round() as u32).clamp(24, 128);
    let time = painter.ctx().input(|i| i.time);
    let start = time * std::f64::consts::TAU;
    let span = 45f64.to_radians() + 210f64.to_radians() * (0.5 + 0.5 * time.sin());
    let end = start + span;
    let points = (0..=n_points)
        .map(|i| {
            let angle = egui::lerp(start..=end, f64::from(i) / f64::from(n_points));
            let (sin, cos) = angle.sin_cos();
            rect.center() + radius * egui::vec2(cos as f32, sin as f32)
        })
        .collect();
    painter.add(egui::Shape::line(
        points,
        egui::Stroke::new(stroke_w, crate::settings::theme::accent()),
    ));
    painter.ctx().request_repaint_after(SPINNER_FRAME);
}

/// Space between a modal's edge and its content, so dialogs do not feel tight.
pub const MODAL_MARGIN: i8 = 24;

/// Height of a picker's result list: about ten rows.
const RESULTS_HEIGHT: f32 = 360.0;

/// The scrolling result list of a picker modal, always `RESULTS_HEIGHT` tall. A modal sizes
/// itself from the last frame, so a list sized from its content stays as short as it began (one
/// row, when the results arrive after the modal opened).
pub fn result_list() -> egui::ScrollArea {
    egui::ScrollArea::vertical()
        .max_height(RESULTS_HEIGHT)
        .min_scrolled_height(RESULTS_HEIGHT)
        .auto_shrink([false, false])
}

/// The content of one `result_list` row, laid out from the right and one line tall: the list
/// has height to spare, which a plain layout would stretch the row over.
pub fn result_line(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    let size = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
    let layout = egui::Layout::right_to_left(egui::Align::Center);
    ui.allocate_ui_with_layout(size, layout, content);
}

/// A modal with the project's padding; every dialog starts here.
pub fn modal(ctx: &egui::Context, id: egui::Id) -> egui::Modal {
    egui::Modal::new(id).frame(
        egui::Frame::popup(&ctx.global_style()).inner_margin(egui::Margin::same(MODAL_MARGIN)),
    )
}

/// A modal's top row: `title` on the left and a Close button on the right; true when Close is
/// clicked. For dialogs that only inform or offer a few actions, not for confirmations.
pub fn modal_header(ui: &mut egui::Ui, title: impl Into<egui::WidgetText>) -> bool {
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label(title);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            close = ui.button(crate::i18n::t().app.dialog_close).clicked();
        });
    });
    close
}

/// A modal's bottom CTA row, centered: gives primary and secondary action buttons extra
/// breathing room without changing inputs, pickers, or inline row buttons elsewhere in the
/// dialog. The row's width is measured and remembered, so the next frame pads by half the free
/// space (the first frame draws it at the left).
pub fn modal_actions(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let width_id = ui
        .scope_id()
        .with(ui.next_auto_id())
        .with("modal_actions_width");
    let row_width = ui.data(|d| d.get_temp::<f32>(width_id)).unwrap_or(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().button_padding += egui::vec2(3.0, 2.0);
        ui.add_space(((ui.available_width() - row_width) / 2.0).max(0.0));
        let left = ui.next_widget_position().x;
        add_contents(ui);
        let measured = ui.min_rect().right() - left;
        if (measured - row_width).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(width_id, measured));
            ui.ctx().request_repaint();
        }
    });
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
                spinner(ui, 12.0);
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
