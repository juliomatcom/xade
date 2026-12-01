//! Opening a workspace and the files inside it.

use std::time::Duration;

use egui_kittest::kittest::Queryable;

use crate::support::Xade;

/// `xade <folder>` opens the folder as a workspace with a session; its files are in the
/// sidebar, and a click on one opens it in an editor window with its text.
#[test]
fn a_workspace_opens_and_a_file_inside_it_opens_in_an_editor() {
    let mut x = Xade::start(
        &[
            ("README.md", "# Project notes\n\nFirst line."),
            ("todo.txt", "ship it"),
        ],
        [1280.0, 800.0],
    );
    // Expanding the workspace lists its files.
    x.ui.get_by_label_contains("workspace  (1)").click();
    x.wait_for("the files of the workspace", |ui| {
        ui.query_by_label("README.md").is_some() && ui.query_by_label("todo.txt").is_some()
    });

    x.ui.get_by_label("README.md").click();
    // The editor's text box holds exactly the file; the first markdown file compiles two-face's
    // grammar off-thread (slow in unoptimized debug builds on CI).
    x.wait_up_to(
        Duration::from_secs(30),
        "the editor window with the file's text",
        |ui| {
            ui.query_by_value("# Project notes\n\nFirst line.")
                .is_some()
        },
    );
}

/// Opening a nested file via Cmd+P, revealing it in the sidebar with Cmd+Shift+R expands every
/// parent folder down to the file, and clicking the collapse button closes the tree again.
#[test]
fn revealing_a_nested_file_expands_the_tree_and_collapse_button_closes_it() {
    let mut x = Xade::start(
        &[("src/nested/deep.txt", "deep line 1\ndeep line 2")],
        [1280.0, 800.0],
    );
    // Open the nested file via Cmd+P while the sidebar tree is collapsed.
    x.press(egui::Modifiers::COMMAND, egui::Key::P);
    x.wait_for("deep.txt in quick open", |ui| {
        ui.query_by_label_contains("deep.txt").is_some()
    });
    x.type_text("deep.txt");
    x.press(egui::Modifiers::NONE, egui::Key::Enter);
    x.wait_for("the nested file editor", |ui| {
        ui.query_by_value("deep line 1\ndeep line 2").is_some()
    });
    let has_tree_item = |ui: &egui_kittest::Harness<'static, xade::App>, name: &str| {
        ui.query_by(|n| {
            n.role() == egui::accesskit::Role::TreeItem && n.label().as_deref() == Some(name)
        })
        .is_some()
    };
    assert!(!has_tree_item(&x.ui, "deep.txt"));

    // Cmd+Shift+R recursively expands workspace -> src -> nested -> deep.txt.
    x.press(
        egui::Modifiers::COMMAND | egui::Modifiers::SHIFT,
        egui::Key::R,
    );
    x.wait_for("deep.txt revealed in the sidebar", |ui| {
        has_tree_item(ui, "src") && has_tree_item(ui, "nested") && has_tree_item(ui, "deep.txt")
    });

    // Clicking the sidebar's collapse button closes all expanded folders.
    x.ui.get_by_label("Collapse file tree").click();
    x.settle();
    assert!(!has_tree_item(&x.ui, "deep.txt"));
    assert!(!has_tree_item(&x.ui, "src"));
}
