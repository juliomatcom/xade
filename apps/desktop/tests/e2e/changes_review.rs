//! The Changes Review window: the working tree of a repository as a treemap of files, and the panel
//! of the selected one.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::Duration;

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;

use crate::fake_provider::{
    pr_risk, PR_FILE_PROMPT, PR_FINDING_CRITICAL, PR_FINDING_MINOR, PR_SUMMARY, PR_TRIAGE_PROMPT,
    PR_WHY_HIGH,
};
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

fn write(dir: &Path, rel: &str, text: &str) {
    let path = dir.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// `n` lines of code, `tag` telling files apart.
fn lines(tag: &str, n: usize) -> String {
    (0..n)
        .map(|i| format!("fn {tag}_{i}(x: u32) -> u32 {{ x + {i} }}\n"))
        .collect()
}

/// A repository with a commit, then a modified source file, a modified manifest, an added test
/// file, an untracked note and an untracked lockfile (which the map leaves off).
fn seed(dir: &Path) {
    write(dir, "src/auth.ts", &lines("auth", 20));
    write(dir, "package.json", "{\n  \"name\": \"demo\"\n}\n");
    write(dir, "src/util.ts", "export const one = 1;\n");
    git(dir, &["init", "-q"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "init"]);
    write(dir, "src/auth.ts", &lines("auth", 60));
    write(
        dir,
        "package.json",
        "{\n  \"name\": \"demo\",\n  \"private\": true\n}\n",
    );
    write(dir, "tests/auth.test.ts", &lines("test", 12));
    git(dir, &["add", "tests/auth.test.ts"]);
    write(dir, "notes.txt", "remember\n");
    write(dir, "package-lock.json", "{}\n");
}

fn button<'a>(
    ui: &'a egui_kittest::Harness<'static, xade::App>,
    label: &'a str,
) -> Option<egui_kittest::Node<'a>> {
    ui.query_by_role_and_label(Role::Button, label)
}

/// Whether something on screen says exactly `text` (a clickable row says it twice).
fn shows(ui: &egui_kittest::Harness<'static, xade::App>, text: &str) -> bool {
    ui.query_all_by_label(text).next().is_some()
}

/// Opens the Changes Review window from the menu.
fn open_window(x: &mut Xade) {
    let w = &xade::i18n::EN.windows;
    x.ui.get_by_label(xade::icons::MENU).click();
    x.settle();
    x.ui.get_by_label(&xade::icons::with(
        xade::icons::CHANGES_REVIEW,
        w.menu_changes_review,
    ))
    .click();
    x.settle();
}

fn selected(x: &Xade) -> Option<String> {
    x.ui.state()
        .changes_review_windows
        .values()
        .next()
        .and_then(|w| w.review.selected.clone())
}

/// The menu's Changes Review entry shows the working tree's files as tiles (the lockfile is counted
/// as hidden); J picks the riskiest, a click picks another, whose panel shows its path and loads
/// its diff; marking it reviewed (button or M) is kept in the window's state.
#[test]
fn the_changes_review_maps_the_working_tree_and_reviews_a_file() {
    let mut x = Xade::start_prepared(&[], [1400.0, 860.0], seed);
    let w = &xade::i18n::EN.windows;
    open_window(&mut x);
    x.wait_up_to(Duration::from_secs(30), "the changed files", |ui| {
        [
            "src/auth.ts",
            "package.json",
            "tests/auth.test.ts",
            "notes.txt",
        ]
        .iter()
        .all(|p| button(ui, p).is_some())
    });
    x.wait_for("the totals", |ui| {
        ui.query_by_label_contains("4 files").is_some()
    });
    assert!(x.ui.query_by_label((w.pr_hidden)(1).as_str()).is_some());
    assert!(
        button(&x.ui, w.pr_mark_reviewed).is_none(),
        "nothing selected: the file panel is closed and the map has the width"
    );

    // J goes to the riskiest file: the sensitive, large, untested source.
    x.press(Modifiers::NONE, Key::J);
    assert_eq!(selected(&x).as_deref(), Some("src/auth.ts"));

    // A click picks another one; its panel names it and its diff arrives.
    button(&x.ui, "tests/auth.test.ts").unwrap().click();
    x.wait_for("the panel of the test file", |ui| {
        ui.query_by_role_and_label(Role::Label, "tests/auth.test.ts")
            .is_some()
            && ui.query_by_label(w.pr_diff_loading).is_none()
    });
    assert_eq!(selected(&x).as_deref(), Some("tests/auth.test.ts"));
    // Its path is a sensitive one, so the panel says why it is flagged.
    assert!(x.ui.query_by_label(w.pr_reason_sensitive).is_some());
    assert!(x.ui.query_by_label(w.pr_nothing_unusual).is_none());

    button(&x.ui, w.pr_mark_reviewed).unwrap().click();
    x.wait_for("the mark", |ui| {
        ui.state()
            .changes_review_windows
            .values()
            .next()
            .is_some_and(|w| w.review.is_reviewed("tests/auth.test.ts"))
    });
    // M takes the mark off again.
    x.press(Modifiers::NONE, Key::M);
    assert!(x
        .ui
        .state()
        .changes_review_windows
        .values()
        .next()
        .is_some_and(|w| !w.review.is_reviewed("tests/auth.test.ts")));

    // The divider between the treemap and the panel drags; it stops at the panel's minimum.
    let edge = button(&x.ui, w.pr_mark_reviewed).unwrap().rect().left() - 11.0;
    let y = button(&x.ui, w.pr_mark_reviewed).unwrap().rect().center().y;
    x.drag(egui::pos2(edge, y), egui::pos2(edge - 120.0, y));
    let split =
        x.ui.state()
            .changes_review_windows
            .values()
            .next()
            .unwrap()
            .review
            .split_x;
    assert!(split.is_some_and(|w| w >= 320.0), "{split:?}");
}

/// Nothing asks a model until the user does. `Review with AI` and a provider ask which model;
/// Run triages every file (one read-only call): the summary banner and the verdicts arrive. A
/// file's panel shows the model's reason, `Review this file` adds its findings, and a finding
/// picks its line in the diff.
#[test]
fn the_ai_review_rates_the_files_and_reviews_one_in_depth() {
    let mut x = Xade::start_prepared(&[], [1400.0, 860.0], seed);
    let w = &xade::i18n::EN.windows;
    open_window(&mut x);
    x.wait_up_to(Duration::from_secs(30), "the changed files", |ui| {
        button(ui, "src/auth.ts").is_some() && button(ui, "package.json").is_some()
    });
    assert!(x.prompts().is_empty(), "opening and analyzing ask no model");
    let ai = |x: &Xade| {
        x.ui.state()
            .changes_review_windows
            .values()
            .next()
            .map(|w| w.review.ai.epoch)
    };
    assert!(ai(&x).is_some());

    // The model is asked for first; Cancel starts nothing.
    let menu = xade::icons::with(xade::icons::WHATS_NEW, w.pr_ai_review);
    x.ui.get_by_label(menu.as_str()).click();
    x.settle();
    x.ui.get_by_label("Review with Fake").click();
    x.settle();
    let title = (w.pr_ai_dialog_title)("Fake");
    x.wait_for("the model dialog", |ui| {
        ui.query_by_label(title.as_str()).is_some()
    });
    x.ui.get_by_label(xade::i18n::EN.app.dialog_cancel).click();
    x.settle();
    assert!(x.prompts().is_empty(), "Cancel asks nothing");

    x.ui.get_by_label(menu.as_str()).click();
    x.settle();
    x.ui.get_by_label("Review with Fake").click();
    x.settle();
    button(&x.ui, w.pr_ai_dialog_run).unwrap().click();
    x.wait_for("the summary banner", |ui| {
        ui.query_by_label_contains(PR_SUMMARY).is_some()
    });
    assert!(button(&x.ui, w.pr_ai_copy_md).is_some());
    assert!(
        button(&x.ui, w.pr_ai_ask_chat).is_some(),
        "the session's chat is the target"
    );
    let verdicts = |x: &Xade| {
        x.ui.state()
            .changes_review_windows
            .values()
            .next()
            .map(|w| w.review.verdicts.len())
    };
    assert_eq!(verdicts(&x), Some(4), "every file got a verdict");
    assert_eq!(pr_risk("src/auth.ts"), "high");
    let prompts = x.prompts();
    assert_eq!(prompts.len(), 1, "one batch, one call");
    assert!(prompts[0].contains(PR_TRIAGE_PROMPT));
    assert!(prompts[0].contains("src/auth.ts | modified"));
    assert!(prompts[0].contains("src/auth.ts | modified | +40/-0 | source"));
    // The saved choice is the model's.
    assert!(x
        .read_data("review_prefs.json")
        .is_some_and(|t| t.contains("fake-model")));

    // The riskiest file: the panel gives the model's reason; its findings wait for a review.
    button(&x.ui, "src/auth.ts").unwrap().click();
    x.wait_for("the model's reason", |ui| {
        ui.query_by_label(PR_WHY_HIGH).is_some()
    });
    assert!(!shows(&x.ui, PR_FINDING_CRITICAL));
    button(&x.ui, w.pr_ai_file).unwrap().click();
    x.wait_for("the findings", |ui| {
        shows(ui, PR_FINDING_CRITICAL) && shows(ui, PR_FINDING_MINOR)
    });
    assert!(x.ui.query_by_label("The check was dropped.").is_some());
    let prompts = x.prompts();
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains(PR_FILE_PROMPT));
    assert!(prompts[1].contains("The file to review:\nsrc/auth.ts | modified"));

    // A finding picks its line in the diff, once; the file is now reviewed in full.
    button(&x.ui, w.pr_ai_rerun).unwrap();
    x.wait_for("the diff", |ui| {
        ui.query_by_label(w.pr_diff_loading).is_none()
    });
    // The banner and the panel both list it; either picks the same line.
    x.ui.query_all_by_role_and_label(Role::Button, PR_FINDING_CRITICAL)
        .next()
        .unwrap()
        .click();
    x.settle();
    let focus =
        x.ui.state()
            .changes_review_windows
            .values()
            .next()
            .and_then(|w| w.review.focus.clone());
    assert_eq!(
        focus.map(|f| (f.path, f.line)),
        Some(("src/auth.ts".into(), 21))
    );

    // Re-run asks again, and keeps the findings meanwhile.
    button(&x.ui, w.pr_ai_rerun).unwrap().click();
    x.wait_until("the second review", |x| x.prompts().len() == 3);

    // Ask in chat puts the summary and the high-risk files in the chat's message box, unsent.
    button(&x.ui, w.pr_ai_ask_chat).unwrap().click();
    x.wait_for("the chat in front", |ui| {
        ui.query_by_role(Role::MultilineTextInput).is_some()
    });
    let draft = x.draft();
    assert!(draft.contains(&format!("> {PR_SUMMARY}")), "{draft}");
    assert!(
        draft.contains("- src/auth.ts: The check was dropped."),
        "{draft}"
    );
    assert_eq!(x.prompts().len(), 3, "nothing was sent");
}

/// Writes the numbered screenshots described in `XADE_SHOT_DIR`; run by hand:
/// `XADE_SHOT_DIR=/tmp/shots cargo test -p xade --test e2e --locked -- --ignored changes_review_screenshot`
#[test]
#[ignore = "writes screenshots for a person to look at"]
fn changes_review_screenshot() {
    let Some(dir) = std::env::var_os("XADE_SHOT_DIR").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&dir).unwrap();
    let w = &xade::i18n::EN.windows;
    let mut x = Xade::start_prepared_rendered(&[], [1400.0, 860.0], seed_many);
    open_window(&mut x);
    x.wait_up_to(Duration::from_secs(60), "the changed files", |ui| {
        ui.query_by_label_contains(" files \u{b7} ").is_some()
    });
    // The riskiest file is reviewed, and the next one is open.
    x.press(Modifiers::NONE, Key::J);
    x.press(Modifiers::NONE, Key::M);
    x.press(Modifiers::NONE, Key::J);
    x.wait_up_to(Duration::from_secs(30), "the diff", |ui| {
        ui.query_by_label(w.pr_diff_loading).is_none()
    });
    shot(&mut x, &dir.join("changes_review.png"));

    button(&x.ui, w.pr_color_risk).unwrap().click();
    x.settle();
    shot(&mut x, &dir.join("changes_review_risk.png"));

    x.ui.set_size(egui::vec2(900.0, 600.0));
    x.settle();
    shot(&mut x, &dir.join("changes_review_small.png"));

    // The AI review of the same change, in Risk mode: triage every file, then a file in depth.
    x.ui.set_size(egui::vec2(1400.0, 860.0));
    x.settle();
    let menu = xade::icons::with(xade::icons::WHATS_NEW, w.pr_ai_review);
    x.ui.get_by_label(menu.as_str()).click();
    x.settle();
    x.ui.get_by_label("Review with Fake").click();
    x.settle();
    button(&x.ui, w.pr_ai_dialog_run).unwrap().click();
    x.wait_up_to(Duration::from_secs(60), "the summary", |ui| {
        ui.query_by_label_contains(PR_SUMMARY).is_some()
    });
    x.wait_until("every batch", |x| {
        x.ui.state()
            .changes_review_windows
            .values()
            .next()
            .is_some_and(|w| w.review.ai.triage.is_none())
    });
    // The first file in review order that has lines on the new side.
    x.ui.state_mut()
        .changes_review_windows
        .values_mut()
        .next()
        .unwrap()
        .review
        .selected = None;
    loop {
        x.press(Modifiers::NONE, Key::J);
        let deleted = {
            let w = x.ui.state().changes_review_windows.values().next().unwrap();
            let sel = w.review.selected.clone().unwrap();
            let file = w.review.review.as_ref().unwrap().file(&sel).unwrap();
            format!("{:?}", file.status) == "Deleted"
        };
        if !deleted {
            break;
        }
    }
    x.wait_up_to(Duration::from_secs(30), "the diff", |ui| {
        ui.query_by_label(w.pr_diff_loading).is_none()
    });
    button(&x.ui, w.pr_ai_file).unwrap().click();
    x.wait_up_to(Duration::from_secs(30), "the findings", |ui| {
        shows(ui, PR_FINDING_CRITICAL)
    });
    x.ui.query_by_role_and_label(Role::Button, "Errors are swallowed here.")
        .unwrap()
        .click();
    x.settle();
    shot(&mut x, &dir.join("changes_review_ai.png"));
    x.ui.set_size(egui::vec2(900.0, 600.0));
    x.settle();
    shot(&mut x, &dir.join("changes_review_ai_small.png"));

    button(&x.ui, w.pr_hidden_show).unwrap().click();
    x.settle();
    shot(&mut x, &dir.join("changes_review_hidden.png"));
}

fn shot(x: &mut Xade, path: &Path) {
    // No hover highlight in a still.
    x.ui.remove_cursor();
    for _ in 0..3 {
        x.ui.step();
    }
    let image = x.ui.render().expect("render the window");
    image.save(path).unwrap();
}

/// About forty files of varied sizes and roles: changed, added, deleted and renamed ones, a
/// lockfile, and some that are risky.
fn seed_many(dir: &Path) {
    let mut seed = 7u64;
    let mut next = |m: u64| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) % m
    };
    let folders = [
        "src/auth",
        "src/api",
        "src/ui/components",
        "src/ui",
        "src/db/migrations",
        "src/utils",
        "services/billing",
    ];
    let mut tracked = Vec::new();
    for i in 0..26 {
        let folder = folders[i % folders.len()];
        let ext = if i % 5 == 0 { "rs" } else { "ts" };
        let name = match (folder, i % 3) {
            ("src/auth", 0) => "login".to_string(),
            ("src/auth", _) => format!("session_{i}"),
            ("src/db/migrations", _) => format!("2024_{i:02}_schema"),
            _ => format!("module_{i}"),
        };
        tracked.push(format!("{folder}/{name}.{ext}"));
    }
    for path in &tracked {
        write(dir, path, &lines("base", 8 + next(30) as usize));
    }
    write(dir, "package.json", "{\n  \"name\": \"demo\"\n}\n");
    write(dir, "README.md", "# demo\n");
    write(dir, ".github/workflows/ci.yml", "name: ci\non: push\n");
    write(dir, "docs/guide.md", "guide\n");
    write(dir, "src/old_name.ts", &lines("old", 14));
    git(dir, &["init", "-q"]);
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", "init"]);

    // Modified at many sizes.
    for (i, path) in tracked.iter().enumerate() {
        match i % 6 {
            0 => {}
            5 => std::fs::remove_file(dir.join(path)).unwrap(),
            _ => write(dir, path, &lines("base", 8 + (next(220) as usize))),
        }
    }
    write(
        dir,
        "package.json",
        "{\n  \"name\": \"demo\",\n  \"private\": true,\n  \"version\": \"2.0.0\"\n}\n",
    );
    write(dir, "README.md", "# demo\n\nMore words.\n");
    write(
        dir,
        ".github/workflows/ci.yml",
        "name: ci\non: [push, pull_request]\njobs: {}\n",
    );
    write(dir, "docs/guide.md", "guide\n\nmore\n");
    git(dir, &["mv", "src/old_name.ts", "src/new_name.ts"]);
    write(dir, "src/new_name.ts", &lines("old", 20));
    // Added files, tests among them.
    for (i, folder) in [
        "tests",
        "tests/api",
        "src/ui",
        "src/api",
        "src/auth",
        "src/utils",
    ]
    .iter()
    .enumerate()
    {
        let (name, ext) = if folder.starts_with("tests") {
            (format!("case_{i}.test"), "ts")
        } else {
            (format!("fresh_{i}"), "ts")
        };
        write(
            dir,
            &format!("{folder}/{name}.{ext}"),
            &lines("fresh", 3 + next(140) as usize),
        );
    }
    write(dir, "src/tiny_a.ts", "export const a = 1;\n");
    write(dir, "src/tiny_b.ts", "export const b = 2;\n");
    write(dir, "yarn.lock", "# lock\n");
    write(dir, "src/bundle.min.js", "var a=1;\n");
}
