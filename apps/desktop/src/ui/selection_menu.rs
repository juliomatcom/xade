//! Copy / Quote / Search for chat text, from a right click.
//!
//! The selected text is asked of egui at the moment of the click: egui would drop the selection
//! on that click, so it is kept from egui and a copy is requested instead. The menu then offers
//! exactly what Cmd+C would, with nothing remembered from earlier.

use egui::text_selection::LabelSelectionState;
use egui::{Event, Id, Key, LayerId, OutputCommand, PointerButton, Pos2, Rect};

use crate::app::{App, View};
use crate::ui::icons;
use crate::workspace::{win_id, WindowKind};

/// Where chat transcripts were drawn in the last frame.
const CHATS: &str = "xade_chat_areas";
/// A code block holds selected text.
const CODE_SELECTION: &str = "xade_code_selection";
/// The last frame a drag was selecting in a code block.
const CODE_DRAG: &str = "xade_code_block_drag";
/// Where the right click being answered with egui's copy landed.
const READING: &str = "xade_reading_selection";
/// A right click waiting for its menu.
const ASKED: &str = "xade_message_menu";

/// The right-click menu while it is open.
pub struct Pending {
    /// The selected text; `None` greys the actions out.
    text: Option<String>,
    pos: Pos2,
    /// The menu's rect from the last frame it was drawn.
    rect: Option<Rect>,
    /// The chat Quote writes into.
    chat: Option<WindowKind>,
}

#[derive(Clone, Default)]
struct Asked {
    text: Option<String>,
    pos: Pos2,
}

fn has_label_selection(ctx: &egui::Context) -> bool {
    ctx.plugin::<LabelSelectionState>().lock().has_selection()
}

/// Where the right click being answered with a copy request landed, while it is.
pub(crate) fn reading(ctx: &egui::Context) -> Option<Pos2> {
    ctx.data(|d| d.get_temp::<Pos2>(Id::unique(READING)))
}

/// A chat's transcript is drawn at `rect`: a right click there opens Copy / Quote.
pub fn transcript(ui: &egui::Ui, rect: Rect) {
    let area = (ui.layer_id(), rect);
    ui.data_mut(|d| {
        d.get_temp_mut_or_default::<Vec<(LayerId, Rect)>>(Id::unique(CHATS))
            .push(area);
    });
    // One that got here had nothing selected: the others are taken before egui.
    let clicked = ui.input(|i| i.pointer.secondary_clicked()) && ui.rect_contains_pointer(rect);
    if let Some(pos) = ui.input(|i| i.pointer.interact_pos()).filter(|_| clicked) {
        let asked = Asked { text: None, pos };
        ui.data_mut(|d| d.insert_temp(Id::unique(ASKED), asked));
    }
}

/// Answers right clicks on chat text before egui sees them.
#[derive(Default)]
pub struct SelectionWatcher {
    /// The right button's press was taken, so its release is not egui's either.
    taken: bool,
    /// Where the primary button last went down.
    pressed_at: Option<Pos2>,
    /// The latest pointer or key input could have selected text. After a plain click egui still
    /// reports a selection, an empty one, and copies the whole label for it.
    selecting: bool,
}

impl egui::Plugin for SelectionWatcher {
    fn debug_name(&self) -> &'static str {
        "XadeSelectionWatcher"
    }

    fn input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        let (chats, code) = ctx.data_mut(|d| {
            (
                d.remove_temp::<Vec<(LayerId, Rect)>>(Id::unique(CHATS))
                    .unwrap_or_default(),
                d.remove_temp::<bool>(Id::unique(CODE_SELECTION))
                    .unwrap_or_default(),
            )
        });
        let mut read = None;
        input.events.retain(|event| {
            let Event::PointerButton {
                pos,
                button: PointerButton::Secondary,
                pressed,
                ..
            } = *event
            else {
                return true;
            };
            if !pressed {
                return !std::mem::take(&mut self.taken);
            }
            let over_chat = chats
                .iter()
                .any(|(layer, rect)| rect.contains(pos) && ctx.layer_id_at(pos) == Some(*layer));
            self.taken = over_chat && (code || (self.selecting && has_label_selection(ctx)));
            if self.taken {
                read = Some(pos);
            }
            !self.taken
        });
        if let Some(pos) = read {
            ctx.data_mut(|d| d.insert_temp(Id::unique(READING), pos));
            input.events.push(Event::Copy);
        }
    }

    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let slop = ui.ctx().options(|o| o.input_options.max_click_dist);
        ui.input(|i| {
            for event in &i.events {
                match *event {
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        modifiers,
                    } => {
                        if pressed {
                            self.pressed_at = Some(pos);
                            self.selecting = modifiers.shift;
                        } else if let Some(from) = self.pressed_at {
                            self.selecting |= from.distance(pos) > slop;
                        }
                    }
                    Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.shift || (modifiers.command && key == Key::A) => {
                        self.selecting = true;
                    }
                    _ => {}
                }
            }
            self.selecting |= i.pointer.button_double_clicked(PointerButton::Primary)
                || i.pointer.button_triple_clicked(PointerButton::Primary);
        });
    }

    /// Pressing on chat text takes focus from a text box, as in any app: egui only does that on
    /// a click, so after a drag the message box would keep it.
    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        if ui.input(|i| i.pointer.primary_pressed()) && has_label_selection(ui.ctx()) {
            ui.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
    }

    /// Takes what egui copied for a right click, which must not reach the clipboard.
    fn output_hook(&mut self, ctx: &egui::Context, output: &mut egui::FullOutput) {
        let Some(pos) = ctx.data_mut(|d| d.remove_temp::<Pos2>(Id::unique(READING))) else {
            return;
        };
        let mut text = None;
        output.platform_output.commands.retain(|command| {
            let OutputCommand::CopyText(copied) = command else {
                return true;
            };
            text = Some(copied.clone());
            false
        });
        let asked = Asked { text, pos };
        ctx.data_mut(|d| d.insert_temp(Id::unique(ASKED), asked));
        // egui repaints only on input, so without this the menu would wait for a mouse move.
        ctx.request_repaint();
    }
}

/// Called while a code block, a read-only text box, holds selected text.
pub fn mark_code_selection(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_temp(Id::unique(CODE_SELECTION), true));
}

/// Called while a drag selects in a code block, which is a read-only text box.
pub fn mark_code_drag(ctx: &egui::Context) {
    let frame = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(Id::unique(CODE_DRAG), frame));
}

/// True as the button comes up from a drag that selected chat text. A message box waiting to take
/// focus (pressing an unfocused window asks for it) must not then: the selection would be lost.
pub fn ends_text_selection(ctx: &egui::Context) -> bool {
    let (released, clicked) =
        ctx.input(|i| (i.pointer.primary_released(), i.pointer.primary_clicked()));
    if !released || clicked {
        return false;
    }
    let dragged = ctx.data(|d| d.get_temp::<u64>(Id::unique(CODE_DRAG)));
    let in_code = dragged.is_some_and(|frame| ctx.cumulative_frame_nr() <= frame + 1);
    in_code || has_label_selection(ctx)
}

/// `> ` before every line, ready to type under.
fn quoted(text: &str) -> String {
    let mut out: String = text
        .trim_end()
        .lines()
        .map(|l| {
            if l.is_empty() {
                ">".to_string()
            } else {
                format!("> {l}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    out.push_str("\n\n");
    out
}

/// Appends a quote to a prompt box's text, on its own paragraph.
pub fn append_quote(input: &mut String, text: &str) {
    if !input.is_empty() && !input.ends_with("\n\n") {
        input.push_str(if input.ends_with('\n') { "\n" } else { "\n\n" });
    }
    input.push_str(&quoted(text));
}

/// Characters of a selection that go into a search, which keeps the address a sane length.
const SEARCH_LIMIT: usize = 500;

/// Google's results for `text`, on one line.
fn search_url(text: &str) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let query: String = words.chars().take(SEARCH_LIMIT).collect();
    format!(
        "https://www.google.com/search?q={}",
        crate::app::errors::percent_encode(&query)
    )
}

/// The open, uncollapsed workspace window directly at `pos` (not the top bar, sidebar, status
/// bar, or a floating modal).
fn window_at(app: &App, ctx: &egui::Context, pos: Pos2) -> Option<WindowKind> {
    let layer = ctx.layer_id_at(pos)?;
    app.open_windows.iter().copied().find(|&kind| {
        let collapsed = match kind {
            WindowKind::Session(id) => app.sessions.get(&id).is_none_or(|vm| vm.collapsed),
            WindowKind::MultiSession(id) => {
                app.multi_sessions.get(&id).is_none_or(|vm| vm.collapsed)
            }
            WindowKind::Editor(id) => app.editors.map.get(&id).is_none_or(|vm| vm.collapsed),
            WindowKind::Terminal(id) => app.terminals.get(id).is_none_or(|vm| vm.collapsed),
            WindowKind::Guide => app.guide.as_ref().is_none_or(|vm| vm.collapsed),
        };
        !collapsed && layer.id == win_id(kind)
    })
}

/// The chat Quote writes into: the one the text is in, else the focused one.
fn quote_target(app: &App, from: Option<WindowKind>) -> Option<WindowKind> {
    let chat = |kind: &WindowKind| match kind {
        WindowKind::Session(id) => app.sessions.contains_key(id),
        WindowKind::MultiSession(id) => app.multi_sessions.contains_key(id),
        _ => false,
    };
    from.filter(chat).or_else(|| app.focused.filter(chat))
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let asked = ctx.data_mut(|d| d.remove_temp::<Asked>(Id::unique(ASKED)));
    if app.view != View::Workspace {
        app.selection_menu = None;
        return;
    }
    if let Some(asked) = asked {
        app.selection_menu = Some(Pending {
            chat: quote_target(app, window_at(app, ctx, asked.pos)),
            text: asked.text,
            pos: asked.pos,
            rect: None,
        });
    }
    let Some(pending) = app.selection_menu.as_mut() else {
        return;
    };
    let pressed_outside = ctx.input(|i| {
        i.pointer.any_pressed()
            && pending
                .rect
                .zip(i.pointer.interact_pos())
                .is_some_and(|(r, p)| !r.contains(p))
    });
    if pressed_outside || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        app.selection_menu = None;
        return;
    }
    let (mut copy, mut quote, mut search) = (false, false, false);
    let at =
        (pending.pos + egui::vec2(2.0, 2.0)).min(ctx.content_rect().max - egui::vec2(200.0, 100.0));
    let (chat, selected) = (pending.chat, pending.text.is_some());
    let area = egui::Area::new(Id::unique("selection_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let layout = egui::Layout::top_down_justified(egui::Align::Min);
                ui.allocate_ui_with_layout(egui::vec2(180.0, 0.0), layout, |ui| {
                    let t = &crate::i18n::t().ui;
                    let button = egui::Button::new(icons::with(icons::COPY, t.selection_copy))
                        .shortcut_text(crate::settings::keymap::command_text(egui::Key::C));
                    copy = ui.add_enabled(selected, button).clicked();
                    let button = egui::Button::new(icons::with(icons::QUOTE, t.selection_quote));
                    quote = ui.add_enabled(selected && chat.is_some(), button).clicked();
                    let button = egui::Button::new(icons::with(icons::SEARCH, t.selection_search));
                    search = ui.add_enabled(selected, button).clicked();
                });
            });
        });
    pending.rect = Some(area.response.rect);
    if copy || quote || search {
        let text = pending.text.take().unwrap_or_default();
        app.selection_menu = None;
        if search {
            ctx.open_url(egui::OpenUrl::new_tab(search_url(&text)));
        } else if copy {
            ctx.copy_text(text);
        } else if let Some(kind) = chat {
            app.focus(kind);
            match kind {
                WindowKind::Session(id) => {
                    if let Some(vm) = app.sessions.get_mut(&id) {
                        append_quote(&mut vm.input, &text);
                        vm.focus_input = true;
                    }
                }
                WindowKind::MultiSession(id) => {
                    if let Some(vm) = app.multi_sessions.get_mut(&id) {
                        append_quote(&mut vm.input, &text);
                        vm.focus_input = true;
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_is_one_encoded_line_of_bounded_length() {
        assert_eq!(
            search_url("  a&b\n\n c#d "),
            "https://www.google.com/search?q=a%26b%20c%23d"
        );
        let long = "x".repeat(2 * SEARCH_LIMIT);
        assert!(search_url(&long).ends_with(&format!("q={}", "x".repeat(SEARCH_LIMIT))));
    }

    #[test]
    fn quotes_every_line_and_leaves_room_to_type() {
        assert_eq!(quoted("a\n\nb"), "> a\n>\n> b\n\n");
    }

    #[test]
    fn a_quote_starts_its_own_paragraph() {
        let mut s = String::new();
        append_quote(&mut s, "x");
        assert_eq!(s, "> x\n\n");
        let mut s = "hi".to_string();
        append_quote(&mut s, "x");
        assert_eq!(s, "hi\n\n> x\n\n");
        let mut s = "hi\n".to_string();
        append_quote(&mut s, "x");
        assert_eq!(s, "hi\n\n> x\n\n");
    }
}
