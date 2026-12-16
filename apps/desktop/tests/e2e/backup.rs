//! Backups: what Export writes from a running app, and what Import brings into another one.
//! The file dialogs are the system's, so the tests call the entry points beneath them; the
//! confirm modal, the notices, the Schedules dialog and Home are the real ones.

use std::path::PathBuf;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use xade::icons;
use xade_core::{Effort, ProviderId};

use crate::support::Xade;

const TITLE: &str = "Morning digest";
const SECOND_TITLE: &str = "Evening digest";
const MESSAGE: &str = "remember me";
const REPLY: &str = "Echo with rich output note: remember me";
const FORK_PROMPT: &str = "Custom fork handoff: summarize the work so far.\n";
const REVIEW_PREFS: &str = r#"{"claude": {"model": "backup-model", "effort": "high"}}"#;

fn t() -> &'static xade::i18n::schedules::Strings {
    &xade::i18n::EN.schedules
}

/// A backup file that is removed when the test ends.
struct BackupFile(PathBuf);

impl BackupFile {
    fn new() -> Self {
        Self(
            PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
                .join(format!("xade-e2e-backup-{}.json", uuid::Uuid::new_v4())),
        )
    }
}

impl Drop for BackupFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn open_dialog(x: &mut Xade) {
    x.ui.get_by_label(icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&icons::with(icons::SCHEDULE, t().menu_item))
        .click();
    x.settle();
}

fn close_dialog(x: &mut Xade) {
    x.ui.get_by_label(xade::i18n::EN.app.dialog_close).click();
    x.settle();
}

/// Composes a daily task in the open dialog, with the form as it is, and saves it.
fn save_task(x: &mut Xade, title: &str, prompt: &str) {
    x.fill(t().field_title, title);
    x.ui.get_by_label(t().kind_daily).click();
    x.settle();
    x.ui.get_by_label(t().field_time).click();
    x.settle();
    x.press(Modifiers::COMMAND, Key::A);
    x.type_text("03:30");
    x.fill(t().prompt_hint, prompt);
    x.ui.get_by_label(t().save).click();
    x.wait_until("the task on disk", |x| {
        x.read_data("schedules.json")
            .is_some_and(|json| json.contains(title))
    });
    x.wait_for("the task in the list", |ui| {
        ui.query_by_label(title).is_some()
    });
}

/// Gives the app what a backup covers: a chat with its reply, a saved scheduled task, an edited
/// fork prompt and a diff review choice.
fn seed(x: &mut Xade) {
    x.write(MESSAGE);
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the model's reply", |ui| ui.query_by_label(REPLY).is_some());

    open_dialog(x);
    save_task(x, TITLE, "Say hello.");
    close_dialog(x);

    x.write_data("prompts/fork-handoff.md", FORK_PROMPT);
    x.write_data("review_prefs.json", REVIEW_PREFS);
}

/// Writes the backup to a new file and waits for the notice that says it is saved.
fn export(x: &mut Xade) -> BackupFile {
    let file = BackupFile::new();
    x.ui.state_mut().export_backup_to(file.0.clone());
    x.wait_for("the saved notice", |ui| {
        ui.query_by_label_contains("Backup saved").is_some()
    });
    assert!(file.0.exists(), "the backup is on disk");
    file
}

/// Export writes the chat, the scheduled task, the edited prompt and the review choice.
#[test]
fn exporting_a_backup_saves_conversations_schedules_prompts_and_review_prefs() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    seed(&mut x);
    let file = export(&mut x);

    let backup: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file.0).unwrap()).unwrap();
    let store = backup["store"].to_string();
    assert!(store.contains(MESSAGE), "the prompt is in the backup");
    assert!(store.contains(REPLY), "the reply is in the backup");
    let tasks = backup["schedules"].as_array().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["title"], TITLE);
    assert_eq!(backup["prompts"]["fork-handoff.md"], FORK_PROMPT);
    let prefs = backup["review_prefs"].as_str().unwrap();
    assert!(prefs.contains("backup-model"));
}

/// Import into a new app brings the chat, the prompt and the review choice, and the scheduled
/// task is live at once: a task saved afterwards does not overwrite it.
#[test]
fn importing_a_backup_restores_conversations_prompts_review_prefs_and_activates_schedules_live() {
    let backup = {
        let mut source = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
        seed(&mut source);
        export(&mut source)
    };

    let mut dest = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);
    // A new install seeds the bundled prompts; the backup's edit goes over the seeded one.
    dest.wait_until("the seeded prompt", |x| {
        x.read_data("prompts/fork-handoff.md")
            .is_some_and(|text| text != FORK_PROMPT)
    });
    assert!(dest.ui.state().review_prefs.is_empty());

    dest.ui.state_mut().import_backup_from(backup.0.clone());
    dest.wait_for("the confirm modal", |ui| {
        ui.query_by_label(xade::i18n::EN.settings.backup_confirm_title)
            .is_some()
    });
    assert!(
        dest.ui
            .query_by_label_contains("1 scheduled task")
            .is_some(),
        "the modal counts the scheduled task"
    );
    dest.ui
        .get_by_label(xade::i18n::EN.settings.backup_import)
        .click();
    dest.wait_for("the import notice", |ui| {
        ui.query_by_label_contains("Backup imported").is_some()
    });

    assert_eq!(
        dest.read_data("prompts/fork-handoff.md").as_deref(),
        Some(FORK_PROMPT)
    );
    let choice = dest.ui.state().review_prefs.get(&ProviderId::Claude);
    assert_eq!(choice, Some(&("backup-model".to_string(), Effort::High)));

    // Home lists the open workspace's chats; the picker lists every chat, the imported one too.
    dest.press(Modifiers::COMMAND | Modifiers::SHIFT, Key::P);
    dest.wait_for("the imported chat in the picker", |ui| {
        ui.query_by_label_contains(MESSAGE).is_some()
    });
    dest.press(Modifiers::NONE, Key::Escape);

    // The task is listed with no restart, and saving another keeps it.
    open_dialog(&mut dest);
    dest.wait_for("the imported task in the list", |ui| {
        ui.query_by_label(TITLE).is_some()
    });
    dest.ui
        .get_by_label(&icons::with(icons::PLUS, t().new_schedule))
        .click();
    dest.settle();
    save_task(&mut dest, SECOND_TITLE, "Say goodbye.");
    let json = dest.read_data("schedules.json").unwrap();
    assert!(json.contains(TITLE), "the imported task survived the save");
    assert!(json.contains(SECOND_TITLE));
}
