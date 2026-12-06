//! The words of settings, theme, shortcuts, backup and updates (`settings/`), with their English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// The menu item that holds the language list.
    pub language: &'static str,
    /// The language list's first entry: follow the system.
    pub language_auto: &'static str,
    /// Warning when the choice could not be written to settings.json (the reason follows).
    pub language_not_saved: fn(&str) -> String,
}

pub const EN: Strings = Strings {
    language: "Language",
    language_auto: "Auto (system)",
    language_not_saved: |reason| format!("Language not saved: {reason}"),
};
