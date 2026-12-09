//! The very first launch: a new data folder, no folder given, no session yet.

use egui_kittest::kittest::Queryable;

use crate::support::Xade;

/// With a model ready and nothing imported, the first launch finishes its checks and import,
/// shows no release notes, and opens the "Get started" guide that offers a folder to open.
#[test]
fn the_first_launch_with_a_ready_model_opens_the_guide() {
    let mut x = Xade::start_fresh([1280.0, 800.0], true);
    let w = &xade::i18n::EN.windows;

    x.wait_for("the Get started guide", |ui| {
        ui.query_by_label(w.guide_welcome).is_some()
    });
    x.settle();
    assert!(
        x.ui.query_by_label_contains("Ready: Claude Code").is_some(),
        "the guide says which model is ready"
    );
    assert!(x.ui.query_by_label_contains(w.guide_open_folder).is_some());
    assert!(
        x.ui.query_by_label(xade::i18n::EN.app.whats_new_title)
            .is_none(),
        "a new install has no release notes to show"
    );
}

/// With no model installed, the guide tells how to install and sign in, and can check again.
#[test]
fn the_first_launch_without_a_model_shows_how_to_install_one() {
    let mut x = Xade::start_fresh([1280.0, 800.0], false);
    let w = &xade::i18n::EN.windows;

    x.wait_for("the Get started guide", |ui| {
        ui.query_by_label(w.guide_welcome).is_some()
    });
    x.settle();
    for text in [
        "curl -fsSL https://claude.ai/install.sh | bash",
        "claude auth login",
        w.guide_check_again,
    ] {
        assert!(
            x.ui.query_by_label_contains(text).is_some(),
            "the guide lacks {text:?}"
        );
    }
    assert!(
        x.ui.query_by_label_contains(w.guide_open_folder).is_none(),
        "nothing to open a folder with yet"
    );
    assert!(x
        .ui
        .query_by_label(xade::i18n::EN.app.whats_new_title)
        .is_none());
}
