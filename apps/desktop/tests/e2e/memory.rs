//! Shared memory: what a model asks to remember and what the user types to it.

use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, Node};
use xade::App;

use crate::fake_provider::{REMEMBER_PROMPT, SUGGEST_PROMPT};
use crate::support::Xade;
use xade::icons;

/// The model saves a workspace memory and it is undone; its global suggestion waits for Save.
/// Then the user's own `/remember` is answered without a turn, the menu opens the file, a
/// saved edit reaches the cards, and switching the setting off turns them back into plain text.
#[test]
fn memory_is_saved_undone_proposed_and_typed() {
    let mut x = Xade::start(&[("README.md", "hi")], [1280.0, 800.0]);

    x.write(REMEMBER_PROMPT);
    x.send(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the saved card", |ui| {
        ui.query_by_label("Remembered · indent").is_some() && ui.query_by_label("Undo").is_some()
    });
    assert!(x.workspace_memory().ends_with("- indent: use tabs\n"));
    x.ui.get_by_label("Undo").click();
    x.wait_for("the undone note", |ui| {
        ui.query_by_label("Memory change undone · indent").is_some()
    });
    wait_for_file(&mut x, |x| !x.workspace_memory().contains("indent"));

    x.write(SUGGEST_PROMPT);
    x.send(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the proposal", |ui| {
        ui.query_by_label("Save to global memory?").is_some()
    });
    assert_eq!(x.global_memory(), "", "a proposal writes nothing");
    x.ui.get_by_label("Save").click();
    x.wait_for("the accepted card", |ui| {
        ui.query_by_label("Remembered · lint").is_some()
    });
    assert_eq!(x.global_memory(), "- lint: run clippy\n");

    x.write("/remember build-cmd: cargo build");
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the command's answer", |ui| {
        ui.query_by_label("Remembered · build-cmd").is_some()
    });
    assert!(x.workspace_memory().ends_with("- build-cmd: cargo build\n"));
    assert!(
        x.ui.query_by_label_contains("/remember").is_none(),
        "the command is neither a message nor a prompt"
    );

    x.ui.get_by_label(icons::MENU).click();
    x.settle();
    x.ui.get_by_label_contains(&icons::with(icons::MEMORY, "Memory"))
        .click();
    x.settle();
    x.ui.get_by_label("Global memory").click();
    x.wait_up_to(Duration::from_secs(30), "global.md in an editor", |ui| {
        editor_text(ui).is_some()
    });

    // An edit saved in that editor reaches the cards: the file no longer says what was accepted.
    editor_text(&x.ui).expect("the editor's text").click();
    x.settle();
    x.press(Modifiers::COMMAND, Key::A);
    x.type_text("- lint: run nothing");
    x.press(Modifiers::COMMAND, Key::S);
    x.wait_for("the proposal to return", |ui| {
        ui.query_by_label("Replaces: run nothing").is_some()
    });

    x.write_data("settings.json", r#"{"shared_memory": false}"#);
    x.wait_for("the cards to go", |ui| {
        ui.query_by_label("Replaces: run nothing").is_none()
            && ui
                .query_all_by_label_contains("<memory key=")
                .next()
                .is_some()
    });
}

/// The text box that holds the memory file.
fn editor_text<'a>(ui: &'a Harness<'static, App>) -> Option<Node<'a>> {
    ui.get_all_by_role(egui::accesskit::Role::MultilineTextInput)
        .find(|n| n.value().is_some_and(|v| v.contains("- lint")))
}

/// Waits for a write that changes nothing else on screen.
fn wait_for_file(x: &mut Xade, done: impl Fn(&Xade) -> bool) {
    let start = std::time::Instant::now();
    while !done(x) {
        assert!(
            start.elapsed().as_secs() < 5,
            "the memory file did not change"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
        x.ui.run_ok();
    }
}
