//! Scheduled tasks: composed in the Schedules dialog, kept when it is left unsaved or saved, and
//! run by hand into a session that starts with no window.

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};
use xade::icons;

use crate::support::Xade;

const TITLE: &str = "Morning digest";
/// The model echoes its prompt, so a tag ending the prompt is the status the run reports.
const PROMPT: &str = "Say hello. <schedule_status>success</schedule_status>";

fn t() -> &'static xade::i18n::schedules::Strings {
    &xade::i18n::EN.schedules
}

fn open_dialog(x: &mut Xade) {
    x.ui.get_by_label(icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&icons::with(icons::SCHEDULE, t().menu_item))
        .click();
    x.settle();
}

/// Replaces what the field known by `label` holds.
fn replace(x: &mut Xade, label: &str, text: &str) {
    x.ui.get_by_label(label).click();
    x.settle();
    x.press(Modifiers::COMMAND, Key::A);
    x.type_text(text);
}

/// Composes a daily task in the open dialog and saves it.
fn save_task(x: &mut Xade) {
    x.fill(t().field_title, TITLE);
    x.ui.get_by_label(t().kind_daily).click();
    x.settle();
    replace(x, t().field_time, "03:30");
    x.fill(t().prompt_hint, PROMPT);
    x.ui.get_by_label(t().save).click();
    x.wait_until("the task on disk", |x| {
        x.read_data("schedules.json")
            .is_some_and(|json| json.contains(TITLE))
    });
    x.wait_for("the task in the list", |ui| {
        ui.query_by_label(TITLE).is_some()
    });
}

fn title_field(x: &Xade) -> String {
    x.ui.get_by_label(t().field_title)
        .accesskit_node()
        .value()
        .unwrap_or_default()
}

/// The dialog opens from the app menu with its reminder, and a new task starts with Auto on.
#[test]
fn the_schedules_dialog_opens_with_a_new_task_that_runs_on_auto() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    open_dialog(&mut x);
    assert!(x.ui.query_by_label(t().pc_on_note).is_some());
    assert!(x.ui.query_by_label(t().none_yet).is_none());
    let auto_on = icons::with(icons::AUTO, xade::i18n::EN.windows.auto_on);
    assert!(x.ui.query_by_label(&auto_on).is_some());
}

/// A task filled in and saved is listed and written to `schedules.json`.
#[test]
fn a_saved_task_is_listed_and_kept_on_disk() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    open_dialog(&mut x);
    save_task(&mut x);
    let json = x.read_data("schedules.json").unwrap();
    assert!(json.contains(PROMPT.split('<').next().unwrap().trim()));
    assert!(json.contains("\"auto_approve\": true") || json.contains("\"auto_approve\":true"));
    assert!(x.ui.query_by_label("Daily \u{b7} 03:30").is_some());
}

/// Leaving with edits asks first: Esc and a click outside keep the dialog, Keep editing keeps the
/// edits, and Discard drops them.
#[test]
fn leaving_with_unsaved_edits_asks_first() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    open_dialog(&mut x);
    save_task(&mut x);
    assert!(x.ui.query_by_label(t().unsaved).is_none());

    x.ui.get_by_label(t().field_title).click();
    x.settle();
    x.type_text(" v2");
    assert_eq!(title_field(&x), format!("{TITLE} v2"));

    x.press(Modifiers::NONE, Key::Escape);
    assert!(x.ui.query_by_label(t().unsaved).is_some());
    assert!(x.ui.query_by_label(t().pc_on_note).is_some());

    x.ui.get_by_label(t().keep_editing).click();
    x.settle();
    assert!(x.ui.query_by_label(t().unsaved).is_none());
    assert_eq!(title_field(&x), format!("{TITLE} v2"));

    // A click on the dimmed window outside the dialog.
    let outside = egui::pos2(4.0, 4.0);
    x.drag(outside, outside);
    assert!(x.ui.query_by_label(t().unsaved).is_some());
    assert_eq!(title_field(&x), format!("{TITLE} v2"));
    x.ui.get_by_label(t().keep_editing).click();
    x.settle();

    x.ui.get_by_label(xade::i18n::EN.app.dialog_close).click();
    x.settle();
    assert!(x.ui.query_by_label(t().unsaved).is_some());
    x.ui.get_by_label(t().discard).click();
    x.settle();
    assert!(x.ui.query_by_label(t().pc_on_note).is_none());
    assert!(
        !x.read_data("schedules.json").unwrap().contains(" v2"),
        "a discarded edit reached the disk"
    );

    open_dialog(&mut x);
    assert_eq!(title_field(&x), TITLE);
}

/// Run now starts the task with no window; Home shows its card with the clock and the outcome,
/// and opening the card gives a chat that takes a normal message.
#[test]
fn a_task_run_by_hand_ends_on_a_home_card_that_opens_as_a_chat() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    open_dialog(&mut x);
    save_task(&mut x);
    x.ui.get_by_label(t().run_now).click();
    x.wait_until("the run's prompt", |x| {
        x.prompts().iter().any(|p| p.contains("[Scheduled Run]"))
    });
    x.ui.get_by_label(xade::i18n::EN.app.dialog_close).click();
    x.settle();

    x.ui.get_by_label(&icons::with(icons::HOME, xade::i18n::EN.windows.top_home))
        .click();
    x.wait_for("the card with its outcome", |ui| {
        ui.query_by_label(t().status_success).is_some()
    });
    assert!(x.ui.query_by_label(icons::SCHEDULE).is_some());
    // The run opened no window of its own.
    assert!(x
        .ui
        .query_by_label(xade::i18n::EN.windows.multi_tab_team)
        .is_none());

    // The card's title is painted, not a widget: its badge is on the card too.
    x.ui.get_by_label(t().status_success).click();
    x.wait_for("the chat of the run", |ui| {
        ui.query_all_by_label_contains("Say hello.")
            .next()
            .is_some()
    });
    x.wait_for("the chat box", |ui| {
        ui.query_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .nth(1)
            .is_some()
    });
    x.write_where("Say hello.", "thanks");
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_until("the follow-up", |x| {
        x.prompts().last().is_some_and(|p| p.contains("thanks"))
    });
    assert!(!x.prompts().last().unwrap().contains("[Scheduled Run]"));
}
