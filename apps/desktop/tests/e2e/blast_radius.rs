//! Blast Radius: the schematic of what a change touches, in its own window (opened from
//! the app menu) and in the quick modal over a session.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

use crate::fake_provider::EDIT_PROMPT;
use crate::support::Xade;

/// Runs `git` in `dir`; panics when it fails or is not installed.
fn git(dir: &Path, args: &[&str]) {
    let ok = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    assert!(ok, "git {args:?} in {dir:?} (git is needed for this flow)");
}

/// A repository with a function and its caller committed, then the function's signature changed.
fn seed(workspace: &Path) {
    std::fs::create_dir_all(workspace.join("src")).unwrap();
    git(workspace, &["init", "-q"]);
    std::fs::write(
        workspace.join("src/lib.rs"),
        "pub fn compute(a: i32) -> i32 {\n    a + 1\n}\n",
    )
    .unwrap();
    std::fs::write(
        workspace.join("src/caller.rs"),
        "use crate::compute;\n\npub fn run() -> i32 {\n    compute(2)\n}\n",
    )
    .unwrap();
    std::fs::write(workspace.join("a.txt"), "one\n").unwrap();
    git(workspace, &["add", "-A"]);
    git(workspace, &["commit", "-q", "-m", "init"]);
    std::fs::write(
        workspace.join("src/lib.rs"),
        "pub fn compute(a: i32, b: i32) -> i32 {\n    a + b\n}\n",
    )
    .unwrap();
}

/// The app menu's Blast Radius item opens the Blast Radius window, which analyzes the working
/// tree once it shows: the verdict names the signature break, a changed symbol selected on the
/// canvas shows its diff in the inspector, and the diff opens full size and closes on Esc.
#[test]
fn the_menu_opens_the_blast_window_on_the_blast_radius_tab_and_inspects_a_changed_symbol() {
    let mut x = Xade::start_prepared(&[], [1440.0, 900.0], seed);
    let w = &xade::i18n::EN.windows;
    assert!(
        x.ui.state().blast_window.is_none(),
        "no Blast Radius window until asked for"
    );

    x.ui.get_by_label(xade::icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&xade::icons::with(
        xade::icons::BLAST_RADIUS,
        w.menu_blast_radius,
    ))
    .click();
    x.settle();
    assert!(x.ui.state().blast_window.is_some());
    assert!(
        x.ui.state().git_window.is_none(),
        "the Git window stays closed"
    );

    // The repo is found by the background scan; then the working tree is analyzed.
    x.wait_until("the analysis", |x| {
        x.ui.state()
            .blast_window
            .as_ref()
            .is_some_and(|g| g.blast.graph.is_some())
    });
    x.settle();
    let verdict =
        x.ui.state()
            .blast_window
            .as_ref()
            .unwrap()
            .blast
            .graph
            .as_ref()
            .unwrap()
            .verdict
            .clone();
    assert_eq!(verdict.modified_count, 1);
    assert_eq!(verdict.signature_breaks, 1);
    assert!(verdict.reference_count >= 1, "{verdict:?}");
    assert!(x.ui.query_all_by_label("1 modified").count() >= 1);
    assert!(
        x.ui.query_all_by_label_contains((w.blast_v_signature)(1).as_str())
            .count()
            >= 1
    );

    // Tab walks the modified symbols; the first one's diff shows in the inspector.
    x.press(Modifiers::NONE, Key::Tab);
    x.wait_for("a selected symbol", |ui| {
        ui.state()
            .blast_window
            .as_ref()
            .is_some_and(|g| g.blast.selection.is_some())
    });
    x.ui.get_by_label(w.blast_expand_diff).click();
    x.wait_for("the full-size diff", |ui| {
        ui.state()
            .blast_window
            .as_ref()
            .is_some_and(|g| g.expanded.is_some())
    });
    x.press(Modifiers::NONE, Key::Escape);
    x.wait_for("the diff to close", |ui| {
        ui.state()
            .blast_window
            .as_ref()
            .is_some_and(|g| g.expanded.is_none())
    });
}

/// The session's header button opens the quick modal over the working tree, and Esc closes it;
/// the card of a finished turn opens it over that turn's files.
#[test]
fn the_quick_modal_opens_from_the_header_and_from_a_turn_card_and_esc_closes_it() {
    let mut x = Xade::start_prepared(&[], [1440.0, 900.0], seed);
    let w = &xade::i18n::EN.windows;
    let open = |x: &Xade| x.ui.state().blast_modal.is_some();

    // Header: the working tree of the session's folder.
    x.ui.get_by_label(w.blast_button_tip).click();
    x.wait_for("the quick modal", |ui| ui.state().blast_modal.is_some());
    x.wait_until("the analysis", |x| {
        x.ui.state()
            .blast_modal
            .as_ref()
            .is_some_and(|m| m.state.graph.is_some())
    });
    assert!(x.ui.query_all_by_label("1 modified").count() >= 1);
    x.press(Modifiers::NONE, Key::Escape);
    x.wait_for("Esc to close it", |ui| ui.state().blast_modal.is_none());

    // A turn that edited a file: its card has the button too.
    x.write(&format!("add a greeting {EDIT_PROMPT}"));
    x.press(Modifiers::COMMAND, Key::Enter);
    x.wait_for("the card's button", |ui| {
        ui.query_all_by_label(w.blast_button_tip).count() == 2
    });
    let card_button = x.ui.query_all_by_label(w.blast_button_tip).last().unwrap();
    card_button.click();
    x.wait_for("the quick modal over the turn", |ui| {
        ui.state().blast_modal.is_some()
    });
    let mode = format!(
        "{:?}",
        x.ui.state().blast_modal.as_ref().unwrap().state.mode
    );
    assert!(mode == "Turn" || mode == "WorkingTree", "{mode}");
    assert!(open(&x));
    x.wait_until("the analysis", |x| {
        x.ui.state()
            .blast_modal
            .as_ref()
            .is_some_and(|m| !m.state.loading)
    });
    x.press(Modifiers::NONE, Key::Escape);
    x.wait_for("Esc to close it", |ui| ui.state().blast_modal.is_none());
}

/// An AI review of the Git tab's graph: one read-only turn of the chosen provider, whose answer
/// lays a summary, a risk step and an intent over the deterministic schematic without removing
/// anything from it.
#[test]
fn an_ai_review_annotates_the_schematic_and_keeps_the_deterministic_tags() {
    let mut x = Xade::start_prepared(&[], [1440.0, 900.0], seed);
    let w = &xade::i18n::EN.windows;
    x.ui.get_by_label(xade::icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&xade::icons::with(
        xade::icons::BLAST_RADIUS,
        w.menu_blast_radius,
    ))
    .click();
    x.settle();
    x.wait_until("the analysis", |x| {
        x.ui.state()
            .blast_window
            .as_ref()
            .is_some_and(|g| g.blast.graph.is_some())
    });
    x.settle();

    let ai_btn = xade::icons::with(xade::icons::WHATS_NEW, w.blast_ai_review);
    x.ui.get_by_label(ai_btn.as_str()).click();
    x.settle();
    let review_fake = (w.session_review_to)("Fake");
    x.ui.get_by_label(review_fake.as_str()).click();
    x.settle();

    // Picking a provider asks for the model first, naming what will be read; Cancel starts
    // nothing and remembers nothing.
    let title = (w.blast_ai_dialog_title)("Fake");
    assert!(x.ui.query_by_label(title.as_str()).is_some());
    assert!(x
        .ui
        .query_all_by_label_contains("modified symbol")
        .next()
        .is_some());
    assert!(x
        .ui
        .query_by_label(xade::i18n::EN.app.review_modal_model)
        .is_some());
    x.ui.get_by_label(xade::i18n::EN.app.dialog_cancel).click();
    x.settle();
    assert!(x.ui.query_by_label(title.as_str()).is_none());
    assert!(!x.ui.state().blast_window.as_ref().unwrap().blast.ai.running);
    assert!(x.read_data("review_prefs.json").is_none());

    let ai_btn = xade::icons::with(xade::icons::WHATS_NEW, w.blast_ai_review);
    x.ui.get_by_label(ai_btn.as_str()).click();
    x.settle();
    x.ui.get_by_label(review_fake.as_str()).click();
    x.settle();
    x.ui.get_by_label(w.blast_ai_dialog_run).click();
    x.settle();
    assert!(x.ui.query_by_label(title.as_str()).is_none());
    x.wait_until("the AI answer", |x| {
        x.ui.state()
            .blast_window
            .as_ref()
            .is_some_and(|g| g.blast.ai.overlay.is_some() || g.blast.ai.warning.is_some())
    });
    x.settle();
    let warning =
        x.ui.state()
            .blast_window
            .as_ref()
            .unwrap()
            .blast
            .ai
            .warning
            .clone();
    assert!(warning.is_none(), "{warning:?}");
    let saved = x
        .read_data("review_prefs.json")
        .expect("the choice is saved");
    assert!(saved.contains("fake-model"), "{saved}");
    assert!(x
        .ui
        .query_all_by_label_contains("compute now needs a second argument.")
        .next()
        .is_some());
    // Nothing the analysis found went away.
    assert!(x
        .ui
        .query_all_by_label_contains((w.blast_v_signature)(1).as_str())
        .next()
        .is_some());

    // The first modified symbol's intent shows in the inspector with its finding.
    // The menu took the keyboard from the canvas, so select as Tab would.
    let picked =
        x.ui.state_mut()
            .blast_window
            .as_mut()
            .unwrap()
            .blast
            .cycle(true);
    assert!(picked.is_some());
    x.settle();
    x.wait_for("the intent", |ui| {
        ui.query_all_by_label_contains("Adds the parameter b to compute.")
            .next()
            .is_some()
    });
    assert!(x
        .ui
        .query_all_by_label_contains("run() still passes one argument.")
        .next()
        .is_some());
    assert!(x
        .ui
        .query_all_by_label(w.blast_ai_tag_risk)
        .next()
        .is_some());

    // Ask in chat quotes the review and leaves the box for the user to send.
    x.ui.get_by_label(w.blast_ask_chat).click();
    x.settle();
    let draft = x.draft();
    assert!(
        draft.contains("> compute now needs a second argument."),
        "{draft}"
    );
    assert!(
        draft.contains("> Adds the parameter b to compute."),
        "{draft}"
    );
    assert!(
        x.prompts().iter().all(|p| !p.contains("compute now needs")),
        "nothing was sent to the session"
    );
}
