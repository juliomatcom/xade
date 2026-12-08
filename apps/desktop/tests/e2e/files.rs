//! Opening a file and working with it.

use std::time::Duration;

use egui::{Key, Modifiers};
use egui_kittest::kittest::{NodeT, Queryable};

use crate::support::{wide_table, Xade};

/// Open a markdown file from the keyboard, preview it in a narrow window, then Cmd+F for a word
/// that is only inside the table: the table wraps inside the window, and the bar finds it.
#[test]
fn a_markdown_file_opens_previews_wrapped_and_is_searchable() {
    let mut x = Xade::start(&[("notes.md", &wide_table())], [1280.0, 800.0]);

    x.press(Modifiers::COMMAND, Key::P);
    x.type_text("notes");
    x.wait_for("the picker to list notes.md", |ui| {
        ui.query_by_label_contains("notes.md").is_some()
    });
    x.press(Modifiers::NONE, Key::Enter);
    // The first markdown file highlights off-thread and compiles two-face's markdown grammar
    // (slow in unoptimized debug builds under parallel CI load).
    x.wait_up_to(Duration::from_secs(30), "the file window", |ui| {
        ui.query_by_label(xade::i18n::EN.workspace.editor_preview)
            .is_some()
    });

    x.ui.get_by_label(xade::i18n::EN.workspace.editor_preview)
        .click();
    x.settle();
    let cells: Vec<_> =
        x.ui.get_all_by_label_contains("a sentence that is long")
            .map(|n| n.rect())
            .collect();
    assert!(!cells.is_empty(), "the table is not on screen");
    for r in &cells {
        assert!(r.right() <= 1280.0, "a cell runs off the window: {r:?}");
        assert!(r.height() > 60.0, "a cell did not wrap: {r:?}");
    }

    x.press(Modifiers::COMMAND, Key::F);
    x.type_text("completed");
    assert!(
        x.ui.query_by_label("1 / 1").is_some(),
        "the bar did not find the match in the table"
    );
    x.press(Modifiers::NONE, Key::Escape);
    assert!(x.ui.query_by_label("1 / 1").is_none(), "Esc closes the bar");
}

/// Clicking an image file in the workspace opens it in a file window with its dimensions and
/// 1:1 toggle instead of failing as non-UTF-8 text.
#[test]
fn an_image_file_opens_in_a_file_window() {
    let x_img = image::RgbaImage::from_pixel(120, 80, image::Rgba([20, 140, 220, 255]));
    let mut png = Vec::new();
    x_img
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();

    let mut x = Xade::start(&[], [1280.0, 800.0]);
    x.write_file("shot.png", &png);

    x.ui.get_by_label_contains("workspace  (1)").click();
    x.wait_for("shot.png in the sidebar", |ui| {
        ui.query_by_label("shot.png").is_some()
    });
    x.ui.get_by_label("shot.png").click();
    x.wait_for("the image file window", |ui| {
        ui.query_by_label("120 \u{00D7} 80").is_some() && ui.query_by_label("1:1").is_some()
    });

    x.ui.get_by_label("1:1").click();
    x.settle();
    assert!(x
        .ui
        .query_by_label(xade::i18n::EN.app.err_open_file)
        .is_none());
}

/// Right-click a file in the sidebar tree: Attach mentions it in the session; Rename renames it on disk and in its open window;
/// Delete asks first, and Cancel keeps the file.
#[test]
fn the_tree_menu_renames_a_file_and_asks_before_deleting() {
    let mut x = Xade::start(&[("old.txt", "text")], [1280.0, 800.0]);
    let t = &xade::i18n::EN.workspace;

    x.ui.get_by_label_contains("workspace  (").click();
    x.wait_for("the file's row", |ui| {
        ui.query_by_label("old.txt").is_some()
    });
    x.ui.get_by_label("old.txt").click();
    x.wait_for("the file window", |ui| {
        ui.query_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .count()
            == 2
    });

    // With the file window focused, attaching still goes to the session.
    let row =
        x.ui.get_by_role_and_label(egui::accesskit::Role::TreeItem, "old.txt");
    let at = row.rect().center();
    x.right_click(at);
    x.ui.get_by_label(t.tree_attach).click();
    x.wait_for("the mention", |ui| {
        ui.query_all_by_role(egui::accesskit::Role::MultilineTextInput)
            .any(|n| {
                n.accesskit_node()
                    .value()
                    .is_some_and(|v| v.contains("@old.txt"))
            })
    });

    let row =
        x.ui.get_by_role_and_label(egui::accesskit::Role::TreeItem, "old.txt");
    let at = row.rect().center();
    x.right_click(at);
    x.ui.get_by_label(t.tree_rename).click();
    x.settle();
    x.press(Modifiers::COMMAND, Key::A);
    x.type_text("new.txt");
    x.press(Modifiers::NONE, Key::Enter);
    x.wait_for("the renamed row and window", |ui| {
        ui.query_by_role_and_label(egui::accesskit::Role::TreeItem, "new.txt")
            .is_some()
            && ui.query_by_label_contains("old.txt").is_none()
    });
    assert_eq!(x.read_file("new.txt").as_deref(), Some("text"));
    assert_eq!(x.read_file("old.txt"), None);

    let row =
        x.ui.get_by_role_and_label(egui::accesskit::Role::TreeItem, "new.txt");
    let at = row.rect().center();
    x.right_click(at);
    x.ui.get_by_label(t.tree_delete).click();
    x.settle();
    x.ui.get_by_label(xade::i18n::EN.app.dialog_cancel).click();
    x.settle();
    assert_eq!(x.read_file("new.txt").as_deref(), Some("text"));
}

/// New file and New folder from the tree: a file row creates beside itself and the new file opens;
/// a workspace row creates in the root.
#[test]
fn the_tree_menu_creates_a_file_and_a_folder() {
    let mut x = Xade::start(&[("old.txt", "text")], [1280.0, 800.0]);
    let t = &xade::i18n::EN.workspace;

    x.ui.get_by_label_contains("workspace  (").click();
    x.wait_for("the file's row", |ui| {
        ui.query_by_label("old.txt").is_some()
    });
    let at = x.ui.get_by_label("old.txt").rect().center();
    x.right_click(at);
    x.ui.get_by_label(t.tree_new_file).click();
    x.settle();
    x.type_text("made.txt");
    x.press(Modifiers::NONE, Key::Enter);
    x.wait_for("the new file's row and window", |ui| {
        ui.query_by_role_and_label(egui::accesskit::Role::TreeItem, "made.txt")
            .is_some()
            && ui
                .query_all_by_role(egui::accesskit::Role::MultilineTextInput)
                .count()
                == 2
    });
    assert_eq!(x.read_file("made.txt").as_deref(), Some(""));

    let at = x.ui.get_by_label_contains("workspace  (").rect().center();
    x.right_click(at);
    x.ui.get_by_label(t.tree_new_folder).click();
    x.settle();
    x.type_text("made-dir");
    x.press(Modifiers::NONE, Key::Enter);
    x.wait_for("the new folder's row", |ui| {
        ui.query_by_role_and_label(egui::accesskit::Role::TreeItem, "made-dir")
            .is_some()
    });
}
