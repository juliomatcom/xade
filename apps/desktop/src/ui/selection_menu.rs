//! Copy / Quote / Search for chat text, from a right click.
//!
//! The selected text is asked of egui at the moment of the click: egui would drop the selection
//! on that click, so it is kept from egui and a copy is requested instead. The menu then offers
//! exactly what Cmd+C would, with nothing remembered from earlier.

use egui::text_selection::LabelSelectionState;
use egui::{Event, Id, Key, LayerId, OutputCommand, PointerButton, Pos2, Rect};

use crate::app::{App, View};
use crate::settings::keymap::Action;
use crate::ui::icons;
use crate::workspace::{win_id, WindowKind};

/// Where chat transcripts were drawn in the last frame.
const CHATS: &str = "xade_chat_areas";
/// The layer whose code block or text box holds selected text.
const CODE_SELECTION: &str = "xade_code_selection";
/// The last frame a drag was selecting in a code block.
const CODE_DRAG: &str = "xade_code_block_drag";
/// Where the right click being answered with egui's copy landed.
const READING: &str = "xade_reading_selection";
/// The button came up from a label selection that holds text.
const SELECTED: &str = "xade_label_selected";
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
    /// The window the click landed in: what Find selected text searches.
    source: Option<WindowKind>,
    /// Text currently on the system clipboard when right-clicking an editable file.
    paste: Option<String>,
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

/// A chat's transcript is drawn at `rect`: a right click there opens Copy / Quote, and a drag in
/// its blank space selects text.
pub fn transcript(ui: &egui::Ui, rect: Rect) {
    crate::ui::text_drag::area(ui, rect);
    if ui.input(|i| i.pointer.primary_released())
        && has_label_selection(ui.ctx())
        && crate::ui::text_drag::shows_selection(ui)
    {
        ui.data_mut(|d| d.insert_temp(Id::unique(SELECTED), true));
    }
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
    /// The layer that pointer input was aimed at: label selections elsewhere are not its.
    selecting_layer: Option<LayerId>,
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
                d.remove_temp::<Option<LayerId>>(Id::unique(CODE_SELECTION))
                    .flatten(),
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
            let clicked = chats
                .iter()
                .map(|(layer, rect)| (*layer, rect))
                .find(|(layer, rect)| rect.contains(pos) && ctx.layer_id_at(pos) == Some(*layer))
                .map(|(layer, _)| layer);
            self.taken = clicked.is_some_and(|layer| {
                code == Some(layer)
                    || (self.selecting
                        && self.selecting_layer == Some(layer)
                        && has_label_selection(ctx))
            });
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
        let ctx = ui.ctx().clone();
        let slop = ctx.options(|o| o.input_options.max_click_dist);
        let mut pressed_on = None;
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
                            pressed_on = Some(pos);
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
        // Outside the input lock, which the layer lookup would wait on.
        if let Some(pos) = pressed_on {
            self.selecting_layer = ctx.layer_id_at(pos);
        }
    }

    /// Pressing on chat text takes focus from a text box, as in any app: egui only does that on
    /// a click, so after a drag the message box would keep it.
    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        // However short the drag was: a letter or two is less than a click may move.
        self.selecting |= ui
            .data_mut(|d| d.remove_temp::<bool>(Id::unique(SELECTED)))
            .unwrap_or(false);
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

/// Called while a code block, a read-only text box, holds selected text: it is `ui`'s layer's.
pub fn mark_code_selection(ui: &egui::Ui) {
    let layer = ui.layer_id();
    ui.data_mut(|d| d.insert_temp(Id::unique(CODE_SELECTION), Some(layer)));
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

/// The chat Quote writes into: the one the text is in, else the focused one, the one focused
/// last, or the newest open one.
fn quote_target(app: &App, from: Option<WindowKind>) -> Option<WindowKind> {
    let chat = |kind: &WindowKind| {
        app.open_windows.contains(kind)
            && match kind {
                WindowKind::Session(id) => app.sessions.contains_key(id),
                WindowKind::MultiSession(id) => app.multi_sessions.contains_key(id),
                _ => false,
            }
    };
    from.filter(chat)
        .or_else(|| app.focused.filter(chat))
        .or_else(|| app.last_chat.filter(chat))
        .or_else(|| app.open_windows.iter().rev().copied().find(chat))
}

/// Windows Find selected text can search.
fn searchable(kind: Option<WindowKind>) -> bool {
    matches!(
        kind,
        Some(WindowKind::Editor(_) | WindowKind::Session(_) | WindowKind::MultiSession(_))
    )
}

/// Opens the find bar on `text` in `source`.
fn find_selected(app: &mut App, source: WindowKind, text: &str) {
    app.focus(source);
    match app.find.as_mut() {
        Some(f) => f.set_query(text),
        None => app.find = Some(crate::workspace::find::FindState::with_query(text)),
    }
}

/// Plain text on the system clipboard, if any (non-empty).
fn clipboard_text() -> Option<String> {
    let text = arboard::Clipboard::new().ok()?.get_text().ok()?;
    (!text.is_empty()).then_some(text)
}

/// A row of the selection menu: flat until hovered, like the rows of the app's other menus.
fn menu_item<'a>(content: impl egui::IntoAtoms<'a>) -> egui::Button<'a> {
    egui::Button::new(content).frame_when_inactive(false)
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    let asked = ctx.data_mut(|d| d.remove_temp::<Asked>(Id::unique(ASKED)));
    if app.view != View::Workspace {
        app.selection_menu = None;
        return;
    }
    if let Some(asked) = asked {
        let source = window_at(app, ctx, asked.pos);
        let editable = matches!(
            source,
            Some(WindowKind::Editor(id))
                if app.editors.map.get(&id).is_some_and(|vm| vm.is_editable())
        );
        app.selection_menu = Some(Pending {
            chat: quote_target(app, source),
            source,
            text: asked.text,
            pos: asked.pos,
            rect: None,
            paste: editable.then(clipboard_text).flatten(),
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
    let (mut cut, mut copy, mut paste, mut find, mut quote, mut search) =
        (false, false, false, false, false, false);
    const MENU_WIDTH: f32 = 240.0;
    let at = (pending.pos + egui::vec2(2.0, 2.0))
        .min(ctx.content_rect().max - egui::vec2(MENU_WIDTH + 20.0, 160.0));
    let (chat, source, selected, has_paste) = (
        pending.chat,
        pending.source,
        pending.text.is_some(),
        pending.paste.is_some(),
    );
    let editable_editor = match source {
        Some(WindowKind::Editor(id))
            if app.editors.map.get(&id).is_some_and(|vm| vm.is_editable()) =>
        {
            Some(id)
        }
        _ => None,
    };
    let area = egui::Area::new(Id::unique("selection_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(at)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let layout = egui::Layout::top_down_justified(egui::Align::Min);
                ui.allocate_ui_with_layout(egui::vec2(MENU_WIDTH, 0.0), layout, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
                    let t = &crate::i18n::t().ui;
                    if editable_editor.is_some() {
                        let button = menu_item(t.selection_cut)
                            .shortcut_text(crate::settings::keymap::command_text(egui::Key::X));
                        cut = ui.add_enabled(selected, button).clicked();
                    }
                    let button = menu_item(icons::with(icons::COPY, t.selection_copy))
                        .shortcut_text(crate::settings::keymap::command_text(egui::Key::C));
                    copy = ui.add_enabled(selected, button).clicked();
                    if editable_editor.is_some() && has_paste {
                        let button = menu_item(t.selection_paste)
                            .shortcut_text(crate::settings::keymap::command_text(egui::Key::V));
                        paste = ui.add(button).clicked();
                    }
                    let button = menu_item(icons::with(icons::SEARCH, t.selection_find))
                        .shortcut_text(crate::settings::keymap::shortcut_text(Action::Find));
                    find = ui
                        .add_enabled(selected && searchable(source), button)
                        .clicked();
                    let button = menu_item(icons::with(icons::QUOTE, t.selection_quote));
                    quote = ui.add_enabled(selected && chat.is_some(), button).clicked();
                    let button = menu_item(icons::with(icons::SEARCH, t.selection_search));
                    search = ui.add_enabled(selected, button).clicked();
                });
            });
        });
    pending.rect = Some(area.response.rect);
    if cut || copy || paste || find || quote || search {
        let text = pending.text.take().unwrap_or_default();
        let to_paste = pending.paste.take();
        app.selection_menu = None;
        if cut {
            if let Some(id) = editable_editor {
                if let Some(removed) = app
                    .editors
                    .map
                    .get_mut(&id)
                    .and_then(|vm| vm.cut_selection(ctx))
                {
                    ctx.copy_text(removed);
                }
            }
        } else if paste {
            if let (Some(id), Some(clip)) = (editable_editor, to_paste) {
                if let Some(vm) = app.editors.map.get_mut(&id) {
                    vm.paste_text(ctx, &clip);
                }
            }
        } else if find {
            if let Some(kind) = source {
                find_selected(app, kind, &text);
            }
        } else if search {
            ctx.open_url(egui::OpenUrl::new_tab(search_url(&text)));
        } else if copy {
            ctx.copy_text(text);
        } else if let Some(kind) = chat {
            app.focus(kind);
            match kind {
                WindowKind::Session(id) => {
                    if let Some(vm) = app.sessions.get_mut(&id) {
                        vm.collapsed = false;
                        append_quote(&mut vm.input, &text);
                        vm.focus_input = true;
                    }
                }
                WindowKind::MultiSession(id) => {
                    if let Some(vm) = app.multi_sessions.get_mut(&id) {
                        vm.collapsed = false;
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
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use egui::Plugin as _;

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

    fn app(ctx: &egui::Context, rt: &tokio::runtime::Runtime) -> App {
        let dir = std::env::temp_dir().join(format!("xade-selmenu-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        App::for_test(ctx, rt.handle().clone(), &dir.join("workspace.db"))
    }

    #[test]
    fn find_is_offered_for_files_and_chats_only() {
        let id = crate::workspace::editor::EditorId(1);
        assert!(searchable(Some(WindowKind::Editor(id))));
        assert!(!searchable(Some(WindowKind::Guide)));
        assert!(!searchable(None));
    }

    #[test]
    fn find_selected_text_focuses_its_window_and_searches_it() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let mut app = app(&ctx, &rt);
        let id = app.editors.create(None, "foo bar".into());
        let other = app.editors.create(None, "x".into());
        app.focus(WindowKind::Editor(other));

        find_selected(&mut app, WindowKind::Editor(id), "bar");
        assert_eq!(app.focused, Some(WindowKind::Editor(id)));
        assert_eq!(app.find.as_ref().map(|f| f.query.as_str()), Some("bar"));

        // With the bar already open, the query is replaced.
        find_selected(&mut app, WindowKind::Editor(other), "\n  second \nthird");
        assert_eq!(app.find.as_ref().map(|f| f.query.as_str()), Some("second"));
    }

    #[test]
    fn quote_goes_to_a_chat_even_when_a_file_is_focused() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let ctx = egui::Context::default();
        let mut app = app(&ctx, &rt);
        let file = app.editors.create(None, "text".into());
        assert_eq!(quote_target(&app, Some(WindowKind::Editor(file))), None);

        let vm = crate::chat::composer::test_support::vm(String::new());
        let sid = vm.session.id;
        app.sessions.insert(sid, vm);
        app.focus(WindowKind::Session(sid));
        app.focus(WindowKind::Editor(file));
        // The file is focused: the chat focused last still takes the quote.
        app.last_chat = Some(WindowKind::Session(sid));
        assert_eq!(
            quote_target(&app, Some(WindowKind::Editor(file))),
            Some(WindowKind::Session(sid))
        );
        // And with no memory of one, the newest open chat does.
        app.last_chat = None;
        assert_eq!(quote_target(&app, None), Some(WindowKind::Session(sid)));
    }

    #[test]
    fn a_selection_in_one_layer_is_not_taken_for_a_click_in_another() {
        let ctx = egui::Context::default();
        let rect_a = Rect::from_min_size(Pos2::new(10.0, 10.0), egui::vec2(100.0, 60.0));
        let rect_b = Rect::from_min_size(Pos2::new(210.0, 10.0), egui::vec2(100.0, 60.0));
        let frame = |ctx: &egui::Context, selected: bool| {
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 200.0))),
                ..Default::default()
            };
            ctx.run_ui(raw, |ui| {
                for (name, rect) in [("a", rect_a), ("b", rect_b)] {
                    egui::Area::new(Id::unique(name))
                        .fixed_pos(rect.min)
                        .show(ui.ctx(), |ui| {
                            ui.allocate_exact_size(rect.size(), egui::Sense::hover());
                            transcript(ui, rect);
                            if name == "a" && selected {
                                mark_code_selection(ui);
                            }
                        });
                }
            })
            .drop_without_applying_deltas();
        };
        let click = |ctx: &egui::Context, at: Pos2| {
            let mut watcher = SelectionWatcher::default();
            let mut raw = egui::RawInput::default();
            raw.events.push(Event::PointerButton {
                pos: at,
                button: PointerButton::Secondary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            });
            watcher.input_hook(ctx, &mut raw);
            raw.events.iter().any(|e| matches!(e, Event::Copy))
        };
        frame(&ctx, false);
        frame(&ctx, true);
        assert!(click(&ctx, rect_a.center()), "the layer holding it is read");
        frame(&ctx, true);
        assert!(
            !click(&ctx, rect_b.center()),
            "another layer is left to egui"
        );
        frame(&ctx, false);
        assert!(
            !click(&ctx, rect_a.center()),
            "no selection, nothing to read"
        );
    }
}
