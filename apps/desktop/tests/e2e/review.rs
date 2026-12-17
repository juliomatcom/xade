//! Asking another provider to review the uncommitted changes: the review lands in the chat, its
//! suggested prompt waits under it for a click, and the session's own model is given the review
//! with the next message, which stays the user's own words.

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};

use crate::fake_provider::{EDIT_PROMPT, REVIEW_PROMPT, REVIEW_SEEN};
use crate::support::Xade;

#[test]
fn a_review_lands_in_the_chat_and_reaches_the_sessions_model_with_the_next_message() {
    let mut x = Xade::start(&[("a.txt", "one\n")], [1280.0, 800.0]);
    assert!(
        x.git(&["init", "-q"]) && x.git(&["add", "-A"]) && x.git(&["commit", "-q", "-m", "init"]),
        "git is needed for this flow"
    );
    // The reviewer's instructions are the user's file, read when the review starts.
    x.write_data(
        "prompts/diff-review.md",
        "You are reviewing uncommitted code changes. Only check naming.",
    );

    // Nothing changed by the session yet: nothing to review.
    let review_disabled = |x: &Xade| {
        x.ui.get_by_label(xade::i18n::EN.windows.menu_review_changes)
            .accesskit_node()
            .is_disabled()
    };
    assert!(review_disabled(&x), "no file was changed by this session");

    let prompt = format!("add a greeting {EDIT_PROMPT}");
    x.write(&prompt);
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the model's reply", |ui| {
        ui.query_by_label(format!("Echo with rich output note: {prompt}").as_str())
            .is_some()
    });
    x.wait_for("the review button", |ui| {
        !ui.get_by_label(xade::i18n::EN.windows.menu_review_changes)
            .accesskit_node()
            .is_disabled()
    });

    // The header's Review button asks a provider, from the menu it opens.
    x.ui.get_by_label(xade::i18n::EN.windows.menu_review_changes)
        .click();
    x.settle();
    x.ui.get_by_label("Review with Fake").click();
    x.settle();

    // Picking a provider asks for the model first; Cancel starts nothing.
    let title = (xade::i18n::EN.app.review_modal_title)("Fake");
    x.wait_for("the review dialog", |ui| {
        ui.query_by_label(title.as_str()).is_some()
    });
    assert!(
        x.ui.query_all_by_label("Fake model").next().is_some(),
        "the default model"
    );
    assert!(
        x.ui.query_by_label(xade::i18n::EN.app.review_modal_effort)
            .is_none(),
        "this model has no effort to pick"
    );
    x.ui.get_by_label(xade::i18n::EN.app.dialog_cancel).click();
    x.settle();
    assert!(
        x.ui.query_by_label(title.as_str()).is_none(),
        "Cancel closes it"
    );
    assert!(
        x.ui.query_by_label(xade::i18n::EN.chat.review_badge)
            .is_none(),
        "and starts no review"
    );
    assert!(
        x.read_data("review_prefs.json").is_none(),
        "nothing is remembered"
    );

    x.ui.get_by_label(xade::i18n::EN.windows.menu_review_changes)
        .click();
    x.settle();
    x.ui.get_by_label("Review with Fake").click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.app.review_modal_start)
        .click();
    x.settle();
    x.wait_for("Start closes the modal", |ui| {
        ui.query_by_label(title.as_str()).is_none()
    });

    // The review is in the chat, tagged, without its suggested prompt tags; that prompt is in a
    // block under it, and the message box stays empty until the user takes it.
    x.wait_for("the review", |ui| {
        ui.query_by_label(xade::i18n::EN.chat.review_badge)
            .is_some()
            && ui
                .query_by_label_contains("Found a bug in the greeting.")
                .is_some()
    });
    assert!(
        x.ui.query_by_label_contains("suggested_prompt").is_none(),
        "the tags are not shown"
    );
    x.wait_for("the suggested prompt block", |ui| {
        ui.query_by_label(xade::i18n::EN.chat.suggested_prompt_title)
            .is_some()
            && ui.query_by_label("Fix the greeting.").is_some()
    });
    let input_value = |x: &Xade| {
        x.ui.get_by_role(egui::accesskit::Role::MultilineTextInput)
            .accesskit_node()
            .value()
            .unwrap_or_default()
            .to_string()
    };
    assert_eq!(input_value(&x), "", "the box was not filled");

    // One click puts it in the box, focused and ready to send: the user's own words are in the
    // chat; the model got the review before them.
    x.ui.get_by_label(xade::i18n::EN.chat.suggested_prompt_use)
        .click();
    x.settle();
    assert_eq!(input_value(&x), "Fix the greeting.");
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the model's reply to the follow-up", |ui| {
        ui.query_by_label(REVIEW_SEEN).is_some()
    });
    // Twice now: the suggestion under the review, and the user's message as typed.
    assert_eq!(
        x.ui.query_all_by_label("Fix the greeting.").count(),
        2,
        "the message is shown as typed"
    );
    assert!(
        x.ui.query_by_label_contains("guest_diff_review").is_none(),
        "the review block is for the model only"
    );
    let prompts = x.prompts();
    let review = prompts
        .iter()
        .find(|p| p.contains(REVIEW_PROMPT))
        .expect("the reviewer was asked");
    assert!(review.contains("Only check naming."), "{review}");
    assert!(
        !review.contains("Verdict"),
        "the bundled text is replaced: {review}"
    );
    assert!(review.contains("add a greeting"), "{review}");
    assert!(review.contains("diff --git a/a.txt b/a.txt"), "{review}");
    assert!(review.contains("+changed"), "{review}");
    let follow_up = prompts.last().unwrap();
    assert!(
        follow_up.contains(
            "<guest_diff_review reviewer=\"Fake\">\nFound a bug in the greeting.\n</guest_diff_review>"
        ),
        "{follow_up}"
    );
    assert!(follow_up.ends_with("Fix the greeting."), "{follow_up}");

    // The choice is remembered, in a file and in the dialog the next time; Esc closes it.
    let saved = x
        .read_data("review_prefs.json")
        .expect("the choice is saved");
    assert!(
        saved.contains("claude") && saved.contains("fake-model"),
        "{saved}"
    );
    x.ui.get_by_label(xade::i18n::EN.windows.menu_review_changes)
        .click();
    x.settle();
    x.ui.get_by_label("Review with Fake").click();
    x.settle();
    assert!(x.ui.query_by_label(title.as_str()).is_some());
    assert!(x.ui.query_all_by_label("Fake model").next().is_some());
    x.press(Modifiers::NONE, Key::Escape);
    x.settle();
    assert!(
        x.ui.query_by_label(title.as_str()).is_none(),
        "Esc closes it"
    );
}

#[test]
fn the_git_changes_dialog_asks_for_a_review_of_the_open_session() {
    let mut x = Xade::start(&[("a.txt", "one\n")], [1280.0, 800.0]);
    assert!(
        x.git(&["init", "-q"]) && x.git(&["add", "-A"]) && x.git(&["commit", "-q", "-m", "init"]),
        "git is needed for this flow"
    );
    x.write_file("a.txt", b"one\nchanged\n");
    x.write("add a greeting");
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the model's reply", |ui| {
        ui.query_by_label("Echo with rich output note: add a greeting")
            .is_some()
    });

    let dir =
        x.ui.state()
            .sessions
            .values()
            .next()
            .expect("a session")
            .cwd
            .clone();
    x.ui.state_mut().open_git_changes_in(dir);
    let git_title = (xade::i18n::EN.workspace.git_title)(
        &x.ui
            .state()
            .sessions
            .values()
            .next()
            .unwrap()
            .cwd
            .file_name()
            .unwrap()
            .to_string_lossy(),
    );
    x.wait_for("the git changes dialog", |ui| {
        ui.query_by_label(git_title.as_str()).is_some()
    });
    // The dialog's labeled button, not the session header's icon behind it.
    x.ui.query_all_by_label_contains(xade::i18n::EN.windows.menu_review_changes)
        .max_by(|a, b| a.rect().width().total_cmp(&b.rect().width()))
        .expect("the dialog's Review diff button")
        .click();
    x.wait_for("the reviewers", |ui| {
        ui.query_by_label("Review with Fake").is_some()
    });
    x.ui.get_by_label("Review with Fake").click();
    x.settle();

    // The git dialog gives way to the review dialog for the session.
    let title = (xade::i18n::EN.app.review_modal_title)("Fake");
    x.wait_for("the review dialog", |ui| {
        ui.query_by_label(title.as_str()).is_some()
    });
    assert!(x.ui.query_by_label(git_title.as_str()).is_none());
    assert!(x
        .ui
        .query_by_label(xade::i18n::EN.workspace.diff_open_in_xade)
        .is_none());
}
