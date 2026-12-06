//! English: the source text and every other locale's fallback.

use super::Strings;

pub const EN: Strings = Strings {
    language: "Language",
    language_auto: "Auto (system)",
    language_not_saved: |reason| format!("Language not saved: {reason}"),
};
