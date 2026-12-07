//! A terminal window: the grid, its cursor and selection, input, scrolling and size.

use egui::text::{LayoutJob, TextFormat};
use egui::{
    pos2, vec2, Color32, EventFilter, FontId, Id, PointerButton, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextStyle,
};

use super::input::{self, Input, Mode};
use super::{Cell, Exit, TerminalId, TerminalVm};
use crate::settings::theme;
use crate::ui::icons;
use crate::windows::header;
use crate::windows::session::ViewOut;

const PADDING: f32 = 4.0;

/// The widget that holds the keyboard while the user types into this terminal.
pub fn body_id(id: TerminalId) -> Id {
    Id::unique(("terminal-body", id))
}

/// The size of one character cell.
#[derive(Clone, Copy)]
struct Metrics {
    width: f32,
    height: f32,
}

impl Metrics {
    fn of(ui: &egui::Ui, font: &FontId) -> Metrics {
        // Measured as a run is laid out, so long runs stay on the grid.
        const SAMPLE: usize = 64;
        ui.fonts_mut(|f| Metrics {
            width: f
                .layout_no_wrap("M".repeat(SAMPLE), font.clone(), Color32::WHITE)
                .size()
                .x
                / SAMPLE as f32,
            height: f.row_height(font),
        })
    }

    /// The `(rows, cols)` that fit in `rect`.
    fn grid(self, rect: Rect) -> (u16, u16) {
        let fit = |space: f32, cell: f32| (space / cell).floor().clamp(0.0, 1000.0) as u16;
        (
            fit(rect.height(), self.height).max(1),
            fit(rect.width(), self.width).max(2),
        )
    }

    /// The cell under `pos`, clamped to the grid.
    fn cell_at(self, rect: Rect, pos: Pos2, size: (u16, u16)) -> Cell {
        let index = |offset: f32, cell: f32, count: u16| {
            ((offset / cell).floor().max(0.0) as u16).min(count.saturating_sub(1))
        };
        Cell {
            row: index(pos.y - rect.top(), self.height, size.0),
            col: index(pos.x - rect.left(), self.width, size.1),
        }
    }

    fn rect_of(self, origin: Pos2, row: u16, col: u16, cells: u16) -> Rect {
        Rect::from_min_size(
            pos2(
                origin.x + f32::from(col) * self.width,
                origin.y + f32::from(row) * self.height,
            ),
            vec2(f32::from(cells) * self.width, self.height),
        )
    }
}

pub fn show(
    ui: &mut egui::Ui,
    id: TerminalId,
    vm: &mut TerminalVm,
    maximized: bool,
    focused: bool,
) -> ViewOut {
    let t = &crate::i18n::t().workspace;
    let mut out = ViewOut::default();
    let title = icons::with(icons::TERMINAL, &vm.title);
    header::header(
        ui,
        header::HeaderState {
            maximized,
            collapsed: vm.collapsed,
            focused,
        },
        t.term_close,
        &mut out,
        &|_| {},
        |ui| {
            ui.add(egui::Label::new(egui::RichText::new(title).strong()).truncate());
        },
    );
    if vm.collapsed {
        vm.was_focused = false;
        return out;
    }
    let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
    let body = body_id(id);
    let resp = ui.interact(area, body, Sense::click_and_drag());
    let rect = area.shrink(PADDING);
    let font = TextStyle::Monospace.resolve(ui.style());
    let cell = Metrics::of(ui, &font);

    resize(ui, vm, cell.grid(rect));
    let had_focus = resp.has_focus();
    take_focus(ui, vm, &resp, focused);
    if had_focus && resp.has_focus() {
        handle_input(ui, vm);
    }
    handle_scroll(ui, vm, &resp, cell);
    handle_selection(ui, vm, &resp, rect, cell);
    context_menu(vm, &resp);
    paint(ui, vm, area, rect, cell, &font, resp.has_focus());
    if resp.has_focus() {
        // Without this no input method (dead keys, CJK) composes into the terminal.
        let to_screen = ui
            .ctx()
            .layer_transform_to_global(ui.layer_id())
            .unwrap_or_default();
        let (row, col) = vm.shared.parser().screen().cursor_position();
        let cursor = cell.rect_of(rect.min, row, col, 1);
        ui.output_mut(|o| {
            o.ime = Some(egui::output::IMEOutput {
                purpose: egui::IMEPurpose::Normal,
                rect: to_screen * rect,
                cursor_rect: to_screen * cursor,
                should_interrupt_composition: false,
            });
        });
    }
    out
}

fn take_focus(ui: &egui::Ui, vm: &mut TerminalVm, resp: &egui::Response, focused: bool) {
    // Not under a dialog.
    let reachable = ui.memory(|m| m.allows_interaction(ui.layer_id()));
    if focused && reachable {
        // Taken when the window becomes the focused one, from whatever had it.
        if !vm.was_focused
            || resp.clicked()
            || resp.drag_started()
            || ui.memory(|m| m.focused().is_none())
        {
            resp.request_focus();
        }
    } else if resp.has_focus() {
        resp.surrender_focus();
    }
    vm.was_focused = focused && reachable;
    if resp.has_focus() {
        // Tab, the arrows and Esc belong to the shell, not to focus navigation.
        let filter = EventFilter {
            tab: true,
            horizontal_arrows: true,
            vertical_arrows: true,
            escape: true,
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(resp.id, filter));
    }
}

fn handle_input(ui: &egui::Ui, vm: &mut TerminalVm) {
    let (events, ctrl) = ui.input(|i| (i.events.clone(), i.modifiers.ctrl && !i.modifiers.alt));
    let mac = cfg!(target_os = "macos");
    for event in events {
        let mode = {
            let parser = vm.shared.parser();
            Mode {
                mac,
                ctrl,
                app_cursor: parser.screen().application_cursor(),
                bracketed_paste: parser.screen().bracketed_paste(),
                has_selection: vm.selection.is_some(),
            }
        };
        match input::encode(&event, mode) {
            Input::Bytes(bytes) => vm.send(bytes),
            Input::Copy => {
                if let Some(text) = vm.selected_text() {
                    ui.ctx().copy_text(text);
                }
                // Off macOS the next Ctrl+C must interrupt.
                if !mac {
                    vm.selection = None;
                }
            }
            Input::None => {}
        }
    }
}

/// Applies the size the window now has room for, once any drag has ended.
fn resize(ui: &egui::Ui, vm: &mut TerminalVm, size: (u16, u16)) {
    if size == vm.size {
        return;
    }
    if ui.input(|i| i.pointer.primary_down()) {
        ui.ctx().request_repaint();
    } else {
        vm.resize(size.0, size.1);
    }
}

fn handle_scroll(ui: &egui::Ui, vm: &mut TerminalVm, resp: &egui::Response, cell: Metrics) {
    let delta = ui.input(|i| i.smooth_scroll_delta().y);
    if !resp.hovered() || delta == 0.0 {
        return;
    }
    ui.input_mut(|i| i.smooth_scroll_delta.y = 0.0);
    vm.wheel += delta / cell.height;
    let rows = vm.wheel.trunc();
    vm.wheel -= rows;
    if rows != 0.0 {
        vm.scroll(rows as i32);
    }
}

fn handle_selection(
    ui: &egui::Ui,
    vm: &mut TerminalVm,
    resp: &egui::Response,
    rect: Rect,
    cell: Metrics,
) {
    // The pointer is in screen space; the window's layer may be transformed.
    let local = |pos: Pos2| {
        ui.ctx()
            .layer_transform_from_global(ui.layer_id())
            .map_or(pos, |t| t * pos)
    };
    if resp.drag_started_by(PointerButton::Primary) {
        let origin = ui.input(|i| i.pointer.press_origin());
        vm.selection = origin.map(|p| {
            let at = cell.cell_at(rect, local(p), vm.size);
            (at, at)
        });
    }
    if resp.dragged_by(PointerButton::Primary) {
        let pointer = ui.input(|i| i.pointer.latest_pos());
        if let (Some((anchor, _)), Some(pos)) = (vm.selection, pointer) {
            vm.selection = Some((anchor, cell.cell_at(rect, local(pos), vm.size)));
        }
    } else if resp.clicked_by(PointerButton::Primary) {
        vm.selection = None;
    }
}

fn context_menu(vm: &mut TerminalVm, resp: &egui::Response) {
    let t = &crate::i18n::t().workspace;
    resp.context_menu(|ui| {
        if ui
            .add_enabled(vm.selection.is_some(), egui::Button::new(t.term_copy))
            .clicked()
        {
            if let Some(text) = vm.selected_text() {
                ui.ctx().copy_text(text);
            }
            ui.close();
        }
        if ui.button(t.term_paste).clicked() {
            paste_clipboard(vm);
            ui.close();
        }
        if ui.button(t.term_clear).clicked() {
            vm.clear();
            ui.close();
        }
    });
}

fn paste_clipboard(vm: &mut TerminalVm) {
    match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
        Ok(text) => {
            let bracketed = vm.shared.parser().screen().bracketed_paste();
            if let Input::Bytes(bytes) = input::paste(&text, bracketed) {
                vm.send(bytes);
            }
        }
        Err(e) => tracing::warn!("clipboard not read: {e}"),
    }
}

/// Neighbouring cells that are drawn alike.
struct Run {
    col: u16,
    cells: u16,
    text: String,
    style: Style,
    /// A character that may not be one cell wide in its font is drawn on its own.
    alone: bool,
}

#[derive(Clone, Copy, PartialEq)]
struct Style {
    fg: Color32,
    bg: Color32,
    italic: bool,
    underline: bool,
}

fn style_of(cell: &vt100::Cell, selected: bool) -> Style {
    let mut fg = theme::terminal_color(cell.fgcolor(), true);
    let mut bg = theme::terminal_color(cell.bgcolor(), false);
    if cell.inverse() {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.dim() {
        fg = fg.lerp_to_gamma(bg, 0.5);
    }
    if selected {
        bg = theme::bg_selected();
    }
    Style {
        fg,
        bg,
        italic: cell.italic(),
        underline: cell.underline(),
    }
}

fn runs(screen: &vt100::Screen, row: u16, selection: Option<(Cell, Cell)>) -> Vec<Run> {
    let selection = selection.map(|(a, b)| (a.min(b), a.max(b)));
    let mut runs: Vec<Run> = Vec::new();
    for col in 0..screen.size().1.get() {
        let Some(cell) = screen.cell(row, col) else {
            continue;
        };
        if cell.is_wide_continuation() {
            continue;
        }
        let at = Cell { row, col };
        let selected = selection.is_some_and(|(start, end)| start <= at && at <= end);
        let style = style_of(cell, selected);
        let text = if cell.has_contents() {
            cell.contents()
        } else {
            " "
        };
        let cells = if cell.is_wide() { 2 } else { 1 };
        let alone = !text.is_ascii() || cells > 1;
        match runs.last_mut() {
            Some(run) if !alone && !run.alone && run.style == style => {
                run.text.push_str(text);
                run.cells += cells;
            }
            _ => runs.push(Run {
                col,
                cells,
                text: text.to_string(),
                style,
                alone,
            }),
        }
    }
    runs
}

fn layout(ui: &egui::Ui, text: &str, font: &FontId, style: Style) -> std::sync::Arc<egui::Galley> {
    let line = |on: bool| {
        if on {
            Stroke::new(1.0, style.fg)
        } else {
            Stroke::NONE
        }
    };
    let mut job = LayoutJob::default();
    job.append(
        text,
        0.0,
        TextFormat {
            font_id: font.clone(),
            color: style.fg,
            italics: style.italic,
            underline: line(style.underline),
            ..Default::default()
        },
    );
    ui.fonts_mut(|f| f.layout_job(job))
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &egui::Ui,
    vm: &TerminalVm,
    area: Rect,
    rect: Rect,
    cell: Metrics,
    font: &FontId,
    has_focus: bool,
) {
    let painter = ui.painter_at(area);
    let background = theme::terminal_bg();
    painter.rect_filled(area, 0.0, background);
    let exit = vm.shared.exit();
    let parser = vm.shared.parser();
    let screen = parser.screen();
    for row in 0..screen.size().0.get() {
        for run in runs(screen, row, vm.selection) {
            let at = cell.rect_of(rect.min, row, run.col, run.cells);
            if run.style.bg != background {
                painter.rect_filled(at, 0.0, run.style.bg);
            }
            if run.style.underline || !run.text.trim().is_empty() {
                let galley = layout(ui, &run.text, font, run.style);
                painter.galley(at.min, galley, run.style.fg);
            }
        }
    }
    if !screen.hide_cursor() && screen.scrollback() == 0 && exit.is_none() && vm.pty.is_some() {
        let (row, col) = screen.cursor_position();
        let col = col.min(screen.size().1.get() - 1);
        let under = screen.cell(row, col);
        let wide = under.is_some_and(vt100::Cell::is_wide);
        let at = cell.rect_of(rect.min, row, col, if wide { 2 } else { 1 });
        if has_focus {
            painter.rect_filled(at, 0.0, theme::terminal_cursor());
            if let Some(under) = under.filter(|c| c.has_contents()) {
                let style = Style {
                    fg: background,
                    ..style_of(under, false)
                };
                painter.galley(
                    at.min,
                    layout(ui, under.contents(), font, style),
                    background,
                );
            }
        } else {
            let outline = Stroke::new(1.0, theme::terminal_cursor());
            painter.rect_stroke(at, 0.0, outline, StrokeKind::Inside);
        }
    }
    drop(parser);
    let t = &crate::i18n::t().workspace;
    let muted = theme::text_muted();
    let Some(exit) = exit else {
        if vm.pty.is_none() {
            let align = egui::Align2::LEFT_TOP;
            painter.text(rect.min, align, t.term_starting, font.clone(), muted);
        }
        return;
    };
    let message = match exit {
        // The window is closing.
        Exit::Code(_) => return,
        Exit::Killed(_) => t.term_killed.to_string(),
        Exit::Failed(e) => format!("{}: {e}", t.term_err_spawn),
    };
    let galley = ui.fonts_mut(|f| f.layout(message, font.clone(), muted, rect.width()));
    let strip = Rect::from_min_max(
        pos2(area.left(), rect.bottom() - galley.size().y - PADDING),
        area.max,
    );
    painter.rect_filled(strip, 0.0, background);
    painter.galley(strip.min + vec2(PADDING, PADDING / 2.0), galley, muted);
}
