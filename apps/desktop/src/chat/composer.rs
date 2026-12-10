//! Prompt input, send/stop, model and effort pickers, Auto toggle and the context and usage meters.

mod controls;
mod mention_popup;
mod meters;
mod notes;
mod paste;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod typing_tests;

pub(crate) use controls::{attach_button, effort_choices};
pub use mention_popup::{append_mentions, insert_mentions};
pub(crate) use mention_popup::{
    show_for as mention_popup_show_for, start_for as mention_popup_start_for,
};
pub(crate) use meters::session_stats;
pub use notes::set_attach_note;
pub(crate) use notes::show_attach_note;
pub(crate) use paste::{clipboard_files, take_pasted_files, take_pasted_image};

use egui::RichText;
use xade_core::{Delivery, SessionStatus};
use xade_runtime::ManagerCmd;

use crate::agents::memory::card;
use crate::agents::memory::{self, SharedMemory};
use crate::app::{push_user_message, SessionVm};
use crate::chat::send_anim;
use crate::settings::config::SendMode;
use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::ui::icons;
use crate::workspace::{Env, WindowKind};
use controls::controls;
use mention_popup::{mention_popup_show, mention_popup_start};
use notes::{note_frame, running_subagents, send_note, settings_note, subagent_badge};

/// The input grows with its text between these row counts, then scrolls.
const INPUT_MIN_ROWS: usize = 2;
const INPUT_MAX_ROWS: usize = 10;
/// Side of the (square) send button, and height of Stop.
pub(crate) const BUTTON_SIZE: f32 = 48.0;
/// Space left and right of the row under the input box.
const CONTROLS_INSET: i8 = 8;

/// What the composer asks of the app after drawing.
#[derive(Default)]
pub struct ComposerOut {
    /// The attach button was clicked.
    pub attach: bool,
    /// The `@` popup is open and needs the folder's file list.
    pub index: bool,
    /// An image pasted from the clipboard, still to be encoded and saved.
    pub pasted_image: Option<std::sync::Arc<egui::ColorImage>>,
}

pub fn show(ui: &mut egui::Ui, vm: &mut SessionVm, env: &Env) -> ComposerOut {
    let t = &crate::i18n::t().chat;
    let mut out = ComposerOut::default();
    vm.transcript.sync(&vm.messages);
    let id = vm.session.id;
    let idle = vm.status == SessionStatus::Idle;
    let streaming = vm.status == SessionStatus::Streaming;
    let running = streaming || vm.status == SessionStatus::NeedsApproval;

    // `Some(other)`: send requested, `other` = the opposite of the setting while running.
    let mut send: Option<bool> = None;
    let input_id = ui.scope_id().with("composer_input");
    let focused = ui.memory(|m| m.has_focus(input_id));
    // Pasting copied files or an image attaches them, like the attach button.
    if focused {
        if let Some(files) = ui.input_mut(|i| take_pasted_files(&mut i.events, clipboard_files)) {
            insert_mentions(vm, &files);
        }
        out.pasted_image = ui.input_mut(|i| take_pasted_image(&mut i.events));
    }
    let attaching = vm.attaching > 0 || out.pasted_image.is_some();
    // Mention popup runs before `take_send` so plain Enter accepts a match when `send_on_enter` is on.
    let popup = mention_popup_start(ui, vm, input_id, focused, &mut out);
    let pressed = if focused {
        ui.input_mut(|i| keymap::take_send(i, env.send_on_enter))
    } else {
        None
    };
    let hotkey_other = pressed == Some(Action::SendOther);
    let hotkey = pressed == Some(Action::Send);
    show_attach_note(ui, &mut vm.attach_note);
    card::notice(ui, WindowKind::Session(id));
    let agents = running_subagents(vm);
    if agents == 0 {
        vm.view_subagents = false;
    } else if subagent_badge(ui, agents, vm.view_subagents) {
        vm.view_subagents = !vm.view_subagents;
    }
    cost_notes(ui, vm, env);
    let break_all = env.break_all;
    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = egui::text::LayoutJob::simple(
            buf.as_str().to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
            wrap,
        );
        job.wrap.break_anywhere = break_all;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let stop_label = streaming.then(|| icons::with(icons::STOP, t.composer_stop));
    let input_box = crate::ui::controls::message_box().show(ui, |ui| {
        ui.horizontal_top(|ui| {
            let w = input_width(ui, stop_label.as_deref());
            // A pasted wall of text scrolls inside the box instead of growing the panel.
            let max_h = INPUT_MAX_ROWS as f32 * ui.text_style_height(&egui::TextStyle::Body);
            let input_h = ui
                .allocate_ui(egui::vec2(w, max_h), |ui| {
                    let scrolled = egui::ScrollArea::vertical()
                        .id_salt("composer_scroll")
                        .animated(false)
                        .max_height(max_h)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            let resp = ui.add(
                                egui::TextEdit::multiline(&mut vm.input)
                                    .id(input_id)
                                    .frame(egui::Frame::NONE)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(INPUT_MIN_ROWS)
                                    .layouter(&mut layouter)
                                    .hint_text(if streaming {
                                        (t.composer_placeholder_streaming)(
                                            &keymap::running_send_hint(
                                                env.send_on_enter,
                                                env.send_mode,
                                            ),
                                        )
                                    } else if running {
                                        (t.composer_placeholder_queue)(&keymap::send_hint_key(
                                            env.send_on_enter,
                                        ))
                                    } else {
                                        (t.composer_placeholder_send)(&keymap::send_hint_key(
                                            env.send_on_enter,
                                        ))
                                    }),
                            );
                            if vm.focus_input && !env.focused {
                                vm.focus_input = false;
                            } else if vm.focus_input && !ui.input(|i| i.pointer.primary_down()) {
                                vm.focus_input = false;
                                if vm.renaming.is_none()
                                    && !crate::ui::selection_menu::ends_text_selection(ui.ctx())
                                {
                                    let ctx = ui.ctx();
                                    let mut state = egui::TextEdit::load_state(ctx, input_id)
                                        .unwrap_or_default();
                                    let end = egui::text::CCursor::new(vm.input.chars().count());
                                    state
                                        .cursor
                                        .set_char_range(Some(egui::text::CCursorRange::one(end)));
                                    state.store(ctx, input_id);
                                    resp.request_focus();
                                }
                            }
                            resp.changed()
                        });
                    settle_input(ui, input_id, &scrolled, scrolled.inner);
                })
                .response
                .rect
                .height();
            side_buttons(ui, input_h, |ui| {
                if let Some(label) = stop_label.clone() {
                    let stop = crate::ui::controls::stop_button(label)
                        .min_size(egui::vec2(0.0, BUTTON_SIZE));
                    if ui.add(stop).clicked() {
                        vm.queued.clear();
                        let _ = env.cmd_tx.send(ManagerCmd::Interrupt { session_id: id });
                    }
                }
                let can_send = (idle || running) && !vm.input.trim().is_empty() && !attaching;
                let btn =
                    crate::ui::controls::primary_button(RichText::new(icons::SEND).size(26.0))
                        .min_size(egui::vec2(BUTTON_SIZE, BUTTON_SIZE));
                let mut resp = ui.add_enabled(can_send, btn);
                if streaming {
                    let other = keymap::send_other_hint_key(env.send_on_enter);
                    resp = resp.on_hover_text(match env.send_mode {
                        SendMode::Queue => (t.composer_tip_queue_or_steer)(&other),
                        SendMode::Steer => (t.composer_tip_steer_or_queue)(&other),
                    });
                } else if running {
                    resp = resp.on_hover_text(t.composer_tip_queue);
                }
                if resp.clicked() {
                    send = Some(false);
                }
                if can_send {
                    if hotkey {
                        send = Some(false);
                    } else if hotkey_other {
                        send = Some(true);
                    }
                }
            });
        });
    });
    if attaching {
        crate::ui::controls::paint_message_box_skeleton(ui, input_box.response.rect, &vm.input);
    }
    mention_popup_show(ui, vm, input_id, input_box.response.rect, popup);
    // `/remember` and `/forget` are Xade's own: no turn, no message, no queue.
    if send.is_some() && memory::is_command(ui.ctx(), &vm.input) {
        send = None;
        let _ = env.cmd_tx.send(ManagerCmd::Send {
            session_id: id,
            text: std::mem::take(&mut vm.input),
            delivery: None,
            context: None,
        });
    }
    if let Some(other) = send {
        if let Some(memory) = SharedMemory::active(ui.ctx()) {
            memory.lock().clear_notice(WindowKind::Session(id));
        }
        send_anim::trigger(ui.ctx(), id);
        vm.scroll_to_end = true;
        let text = std::mem::take(&mut vm.input);
        let mode = if other {
            env.send_mode.other()
        } else {
            env.send_mode
        };
        // Steering needs a turn that is reading; while waiting for approval, queue.
        if running && !(mode == SendMode::Steer && streaming) {
            vm.queued.push_back(text);
        } else {
            let delivery = running.then_some(Delivery::Steered);
            send_now(vm, env, text, delivery);
        }
    }
    queued_rows(ui, vm);

    let box_width = input_box.response.rect.width();
    out.attach = controls_row(ui, box_width, |ui| controls(ui, vm, env));
    out
}

/// A row added to the input grows its panel and scrolls the box to the cursor, which the panel
/// and the scroll area only apply on the next frame: the box would show one stale frame, the
/// first line jumping. Typing that changed the box's height or scroll position lays the frame
/// out again before it is shown.
pub(crate) fn settle_input(
    ui: &egui::Ui,
    id: egui::Id,
    scrolled: &egui::scroll_area::ScrollAreaOutput<bool>,
    typed: bool,
) {
    let now = (scrolled.content_size.y, scrolled.state.clamped_offset().y);
    let key = id.with("settled");
    let before = ui.data_mut(|d| d.get_temp::<(f32, f32)>(key));
    ui.data_mut(|d| d.insert_temp(key, now));
    let Some(before) = before else {
        return;
    };
    let grew = (now.0 - before.0).abs() > 0.5;
    let scrolled_to_cursor = typed && (now.1 - before.1).abs() > 0.5;
    if grew || scrolled_to_cursor {
        ui.ctx().request_discard("the message box changed size");
    }
}

/// The input's width beside its buttons: Send, and a Stop button reading `stop` when shown.
pub(crate) fn input_width(ui: &egui::Ui, stop: Option<&str>) -> f32 {
    let gap = ui.spacing().item_spacing.x;
    let stop = stop.map_or(0.0, |label| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let color = egui::Color32::PLACEHOLDER;
        let text = ui.painter().layout_no_wrap(label.to_owned(), font, color);
        gap + text.size().x + 2.0 * ui.spacing().button_padding.x
    });
    (ui.available_width() - BUTTON_SIZE - gap - stop).max(40.0)
}

/// The buttons beside the input, added right to left: against the box's right edge, in the
/// vertical middle of the input.
pub(crate) fn side_buttons(ui: &mut egui::Ui, input_h: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.vertical(|ui| {
        ui.add_space(((input_h - BUTTON_SIZE) / 2.0).max(0.0));
        // A row of the buttons' height, so `Center` centers their labels and nothing else.
        let row = egui::vec2(ui.available_width(), BUTTON_SIZE);
        let layout = egui::Layout::right_to_left(egui::Align::Center);
        ui.allocate_ui_with_layout(row, layout, add);
    });
}

/// Warns above the input when the next message resends the whole context at full price: the
/// model or effort changed, or the prompt cache of an idle session expired.
pub(crate) fn cost_notes(ui: &mut egui::Ui, vm: &SessionVm, env: &Env) {
    if let Some(text) = settings_note(vm, env) {
        note_frame(ui, &text);
    }
    if vm.status != SessionStatus::Idle {
        return;
    }
    if let Some(text) = send_note(
        vm.session.usage.context_tokens_used,
        last_activity(vm),
        time::OffsetDateTime::now_utc(),
    ) {
        note_frame(ui, &text);
    }
}

/// The row under the input box, inset from the box's sides rather than reaching the panel edge.
pub(crate) fn controls_row<R>(
    ui: &mut egui::Ui,
    box_width: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(CONTROLS_INSET, 0))
        .show(ui, |ui| {
            ui.set_max_width(box_width - 2.0 * f32::from(CONTROLS_INSET));
            add(ui)
        })
        .inner
}

/// Shows the user's message and hands it to the session.
pub fn send_now(vm: &mut SessionVm, env_cmd: &Env, text: String, delivery: Option<Delivery>) {
    push_user_message(vm, text.clone(), delivery);
    vm.error = None;
    vm.attach_note = None;
    let _ = env_cmd.cmd_tx.send(ManagerCmd::Send {
        session_id: vm.session.id,
        text,
        delivery,
        context: env_cmd.ide_context.map(str::to_owned),
    });
}

/// When the prompt cache was last written: the latest of the Claude transcript's mtime (only
/// Claude has one), the session's stored timestamp, and the newest message. Without the message
/// time, providers lacking a transcript read as expired an hour after the session opened. Reads
/// `vm.transcript`, synced by the caller.
fn last_activity(vm: &SessionVm) -> time::OffsetDateTime {
    let mtime = vm.sync.transcript.mtime.map(time::OffsetDateTime::from);
    let newest = vm.transcript.newest();
    [mtime, newest]
        .into_iter()
        .flatten()
        .fold(vm.session.updated_at, std::cmp::max)
}

/// One row per queued message, each cancellable.
fn queued_rows(ui: &mut egui::Ui, vm: &mut SessionVm) {
    let t = &crate::i18n::t().chat;
    let mut cancel = None;
    for (i, text) in vm.queued.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui
                .small_button(icons::CLOSE)
                .on_hover_text(t.composer_cancel_queued)
                .clicked()
            {
                cancel = Some(i);
            }
            let line = text.lines().next().unwrap_or_default();
            ui.add(
                egui::Label::new(
                    RichText::new((t.composer_queued_line)(line))
                        .small()
                        .color(theme::text_muted()),
                )
                .truncate(),
            );
        });
    }
    if let Some(i) = cancel {
        vm.queued.remove(i);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::chat::composer::test_support::{box_sides, render, vm};

    /// One frame of the composer with the input focused and plain Enter pressed (send on
    /// Enter): the shapes it drew and whether a `Send` command went out.
    fn enter_frame(attaching: usize) -> (usize, bool) {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let env = Env {
            cmd_tx: &tx,
            providers: &[],
            fork_targets: &[],
            vscode: None,
            maximized: None,
            send_mode: crate::settings::config::SendMode::Queue,
            send_on_enter: true,
            break_all: true,
            ide_context: None,
            focused: true,
            media: &Default::default(),
        };
        let mut v = vm("hello".into());
        v.attaching = attaching;
        let screen = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(700.0, 900.0),
        ));
        let mut shapes = 0;
        for frame in 0..4 {
            let mut raw = egui::RawInput {
                screen_rect: screen,
                ..Default::default()
            };
            if frame == 3 {
                raw.events.push(egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let full = ctx.run_ui(raw, |ui| {
                ui.scope(|ui| {
                    let id = ui.scope_id().with("composer_input");
                    ui.memory_mut(|m| m.request_focus(id));
                    show(ui, &mut v, &env);
                });
            });
            shapes = full.shapes.len();
            full.drop_without_applying_deltas();
        }
        let sent =
            std::iter::from_fn(|| rx.try_recv().ok()).any(|c| matches!(c, ManagerCmd::Send { .. }));
        (shapes, sent)
    }

    #[test]
    fn an_image_being_attached_shows_a_skeleton_and_holds_send() {
        let (idle_shapes, idle_sent) = enter_frame(0);
        assert!(idle_sent, "Enter sends when nothing is attaching");
        let (busy_shapes, busy_sent) = enter_frame(1);
        assert!(!busy_sent, "Send waits for the image");
        assert!(busy_shapes > idle_shapes, "{busy_shapes} vs {idle_shapes}");
    }

    #[test]
    fn sending_clears_the_note() {
        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        let env = Env {
            cmd_tx: &tx,
            providers: &[],
            fork_targets: &[],
            vscode: None,
            maximized: None,
            send_mode: crate::settings::config::SendMode::Queue,
            send_on_enter: false,
            break_all: true,
            ide_context: None,
            focused: false,
            media: &Default::default(),
        };
        let mut v = vm("hi".into());
        set_attach_note(&mut v, "x".into());
        send_now(&mut v, &env, "hi".into(), None);
        assert!(v.attach_note.is_none());
    }

    #[test]
    fn last_activity_follows_the_newest_message_without_a_transcript() {
        let mut v = vm(String::new());
        v.sync.transcript.mtime = None;
        v.session.updated_at = time::OffsetDateTime::now_utc() - time::Duration::hours(3);
        let m = crate::app::new_message(&v, xade_core::Role::Assistant, "ok".into(), None);
        let at = m.created_at;
        v.messages.push(m);
        v.transcript.sync(&v.messages);
        assert_eq!(last_activity(&v), at);
    }

    #[test]
    fn a_pasted_wall_of_text_stays_inside_a_capped_input() {
        let wall = (0..500)
            .map(|i| format!("{i} line of a pasted log"))
            .collect::<Vec<_>>()
            .join("\n");
        let one = render("hi".into());
        let many = render(wall);
        // Two input rows, the 48px button row inside the frame, controls and meters.
        assert!(
            one.height() < 160.0,
            "composer is too tall at rest: {one:?}"
        );
        assert!(
            many.height() > one.height(),
            "input still grows: {one:?} {many:?}"
        );
        // Cap plus the controls row, the meters row and the frame margins.
        assert!(
            many.height() <= one.height() + 8.0 * 20.0,
            "uncapped: {one:?} {many:?}"
        );
        assert!(many.width() <= 700.0);
    }

    #[test]
    fn the_message_box_fills_the_row_whatever_buttons_it_holds() {
        use xade_core::SessionStatus;
        for status in [
            SessionStatus::Idle,
            SessionStatus::Streaming,
            SessionStatus::NeedsApproval,
        ] {
            let (left, right) = box_sides(status.clone());
            assert!(
                left.abs() < 1.0 && (right - 700.0).abs() < 1.0,
                "{status:?}: {left}..{right}"
            );
        }
    }

    #[test]
    fn the_labels_of_the_side_buttons_are_vertically_centered() {
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |ui| {
                let mut rects = None;
                ui.horizontal_top(|ui| {
                    side_buttons(ui, 60.0, |ui| {
                        let tall = egui::vec2(0.0, BUTTON_SIZE);
                        let from = crate::workspace::find::next_shape(ui);
                        let button =
                            ui.add(crate::ui::controls::stop_button("Stop").min_size(tall));
                        let label = ui.ctx().graphics(|g| {
                            let list = g.get(ui.layer_id()).into_iter();
                            list.flat_map(|l| l.all_entries().skip(from)).find_map(|c| {
                                match &c.shape {
                                    egui::Shape::Text(t) => Some(t.visual_bounding_rect()),
                                    _ => None,
                                }
                            })
                        });
                        rects = label.map(|l| (button.rect, l));
                    });
                });
                let (button, label) = rects.expect("a labelled button");
                assert!(
                    (button.center().y - label.center().y).abs() < 3.0,
                    "{button:?} {label:?}"
                );
            })
            .drop_without_applying_deltas();
        }
    }

    #[test]
    fn enter_and_cmd_enter_do_default_and_opposite_while_streaming() {
        use xade_core::{Delivery, SessionStatus};
        let run_key = |send_mode: SendMode, modifiers: egui::Modifiers| {
            let ctx = egui::Context::default();
            crate::settings::theme::apply(&ctx);
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let env = Env {
                cmd_tx: &tx,
                providers: &[],
                fork_targets: &[],
                vscode: None,
                maximized: None,
                send_mode,
                send_on_enter: true,
                break_all: true,
                ide_context: None,
                focused: true,
                media: &Default::default(),
            };
            let mut v = vm("follow-up".into());
            v.status = SessionStatus::Streaming;
            v.focus_input = true;
            let pass = |v: &mut SessionVm, events: Vec<egui::Event>| {
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 200.0),
                    )),
                    events,
                    ..Default::default()
                };
                ctx.run_ui(input, |ui| {
                    show(ui, v, &env);
                })
                .drop_without_applying_deltas();
            };
            // Frame 1 focuses the input box; frame 2 delivers the key press.
            pass(&mut v, vec![]);
            pass(
                &mut v,
                vec![egui::Event::Key {
                    key: egui::Key::Enter,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                }],
            );
            let sent = rx.try_recv().ok();
            (v.queued.len(), sent)
        };

        // Queue default: Enter queues, Cmd+Enter steers.
        let (queued, sent) = run_key(SendMode::Queue, egui::Modifiers::NONE);
        assert_eq!(queued, 1);
        assert!(sent.is_none());

        let (queued, sent) = run_key(SendMode::Queue, egui::Modifiers::COMMAND);
        assert_eq!(queued, 0);
        assert!(matches!(
            sent,
            Some(ManagerCmd::Send {
                delivery: Some(Delivery::Steered),
                ..
            })
        ));

        // Steer default: Enter steers, Cmd+Enter queues.
        let (queued, sent) = run_key(SendMode::Steer, egui::Modifiers::NONE);
        assert_eq!(queued, 0);
        assert!(matches!(
            sent,
            Some(ManagerCmd::Send {
                delivery: Some(Delivery::Steered),
                ..
            })
        ));

        let (queued, sent) = run_key(SendMode::Steer, egui::Modifiers::COMMAND);
        assert_eq!(queued, 1);
        assert!(sent.is_none());
    }
}
