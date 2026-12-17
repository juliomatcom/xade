//! The Settings window: opened from the top bar's gear, searched, edited, saved or cancelled.

use egui::{Key, Modifiers};
use egui_kittest::kittest::Queryable;
use xade::icons;

use crate::support::Xade;

fn t() -> &'static xade::i18n::settings::Strings {
    &xade::i18n::EN.settings
}

fn open(x: &mut Xade) {
    x.ui.get_by_label(icons::SETTINGS).click();
    x.settle();
    assert!(
        x.ui.query_by_label(t().sm_save).is_some(),
        "the window is open"
    );
}

/// Searches for the one setting `word wrap` and flips its checkbox.
fn flip_word_wrap(x: &mut Xade) {
    // The search box has the focus as the window opens.
    x.type_text("word wrap");
    assert!(
        x.ui.query_by_label("word_wrap").is_some(),
        "its row is listed"
    );
    assert!(
        x.ui.query_by_label("show_whitespace").is_none(),
        "the search drops the others"
    );
    x.ui.get_by_label(t().sm_enabled).click();
    x.settle();
}

#[test]
fn save_applies_and_writes_the_changed_setting() {
    let mut x = Xade::start(&[], [1280.0, 800.0]);
    open(&mut x);
    flip_word_wrap(&mut x);
    x.ui.get_by_label(t().sm_save).click();
    x.settle();
    assert!(x.ui.query_by_label(t().sm_save).is_none(), "Save closes it");
    x.wait_until("settings.json to hold the change", |x| {
        x.read_data("settings.json")
            .is_some_and(|text| text.contains("\"word_wrap\": false"))
    });
}

#[test]
fn cancel_and_escape_leave_the_file_alone() {
    let mut x = Xade::start_with_settings([1280.0, 800.0], r#"{"word_wrap": true}"#);
    open(&mut x);
    flip_word_wrap(&mut x);
    x.ui.get_by_label(t().sm_cancel).click();
    x.settle();
    assert!(
        x.ui.query_by_label(t().sm_save).is_none(),
        "Cancel closes it"
    );
    open(&mut x);
    flip_word_wrap(&mut x);
    // The first Escape clears the search, the second closes the window.
    x.press(Modifiers::NONE, Key::Escape);
    x.press(Modifiers::NONE, Key::Escape);
    assert!(
        x.ui.query_by_label(t().sm_save).is_none(),
        "Escape closes it"
    );
    assert_eq!(
        x.read_data("settings.json").as_deref(),
        Some(r#"{"word_wrap": true}"#)
    );
}
