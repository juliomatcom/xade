//! The interface's words in each language: one typed table per locale, chosen by `language` in
//! settings.json. A missing field is a compile error; a locale's untranslated fields fall back to
//! English through `..EN`. Only Xade Code's own text goes here, never provider output, model names,
//! logs, CLI flags or settings keys.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

pub mod agents;
pub mod app;
pub mod chat;
pub mod schedules;
pub mod settings;
pub mod ui;
pub mod usage;
pub mod voice;
pub mod windows;
pub mod workspace;

mod en;
mod es;
mod pl;
mod zh_tw;

pub use en::EN;
pub use es::ES;
pub use pl::PL;
pub use zh_tw::ZH_TW;

/// The words of one language, a table per domain so each is extracted on its own. A locale
/// translates a domain as `chat: chat::Strings { stop: "…", ..chat::EN }`.
pub struct Strings {
    pub agents: agents::Strings,
    pub app: app::Strings,
    pub chat: chat::Strings,
    pub schedules: schedules::Strings,
    pub settings: settings::Strings,
    pub ui: ui::Strings,
    pub usage: usage::Strings,
    pub voice: voice::Strings,
    pub windows: windows::Strings,
    pub workspace: workspace::Strings,
}

/// A language the interface is translated to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Locale {
    #[default]
    En,
    Es,
    Pl,
    ZhTw,
}

impl Locale {
    pub const ALL: [Locale; 4] = [Locale::En, Locale::Es, Locale::Pl, Locale::ZhTw];

    /// The `language` value in settings.json.
    pub fn code(self) -> &'static str {
        match self {
            Locale::En => "en",
            Locale::Es => "es",
            Locale::Pl => "pl",
            Locale::ZhTw => "zh-TW",
        }
    }

    /// The language's own name, the same in every locale so it can be found from any.
    pub fn label(self) -> &'static str {
        match self {
            Locale::En => "English",
            Locale::Es => "Español",
            Locale::Pl => "Polski",
            Locale::ZhTw => "繁體中文",
        }
    }

    /// The locale a BCP 47 or POSIX tag names (`es`, `es-MX`, `pl_PL.UTF-8`, `zh-Hant-TW`), by
    /// language; Chinese only in Traditional script or a region that writes it.
    pub fn from_code(tag: &str) -> Option<Locale> {
        let tag = tag
            .split(['.', '@'])
            .next()?
            .replace('_', "-")
            .to_ascii_lowercase();
        let mut parts = tag.split('-');
        match parts.next()? {
            "en" => Some(Locale::En),
            "es" => Some(Locale::Es),
            "pl" => Some(Locale::Pl),
            "zh" => parts
                .any(|p| matches!(p, "hant" | "tw" | "hk" | "mo"))
                .then_some(Locale::ZhTw),
            _ => None,
        }
    }

    pub fn strings(self) -> &'static Strings {
        match self {
            Locale::En => &EN,
            Locale::Es => &ES,
            Locale::Pl => &PL,
            Locale::ZhTw => &ZH_TW,
        }
    }

    /// Whether its text needs glyphs the bundled fonts lack.
    pub fn needs_cjk_font(self) -> bool {
        self == Locale::ZhTw
    }
}

/// The active locale, as its index in `Locale::ALL`.
static ACTIVE: AtomicU8 = AtomicU8::new(0);
/// What `auto` means: the system's language, read once.
static SYSTEM: OnceLock<Locale> = OnceLock::new();

/// The active locale's words. Lock-free, so any frame may call it as often as it likes.
pub fn t() -> &'static Strings {
    locale().strings()
}

/// The active locale.
pub fn locale() -> Locale {
    Locale::ALL
        .get(usize::from(ACTIVE.load(Ordering::Relaxed)))
        .copied()
        .unwrap_or_default()
}

/// Makes `locale` the active one; the next frame draws in it.
pub fn set_locale(locale: Locale) {
    let index = Locale::ALL.iter().position(|l| *l == locale).unwrap_or(0);
    ACTIVE.store(index as u8, Ordering::Relaxed);
}

/// The locale `language: "auto"` resolves to: the system's when translated, else English.
/// Unit tests always get English, so a developer's system language cannot change them.
pub fn system_locale() -> Locale {
    if cfg!(test) {
        return Locale::En;
    }
    *SYSTEM.get_or_init(|| {
        sys_locale::get_locales()
            .find_map(|tag| Locale::from_code(&tag))
            .unwrap_or_default()
    })
}

/// Fixes what `auto` resolves to, before the app starts: the e2e tests pin English this way.
/// Has no effect once `system_locale` was read.
pub fn assume_system_locale(locale: Locale) {
    let _ = SYSTEM.set(locale);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_round_trip() {
        for locale in Locale::ALL {
            assert_eq!(Locale::from_code(locale.code()), Some(locale));
        }
    }

    #[test]
    fn tags_resolve_by_language() {
        let cases = [
            ("en-US", Some(Locale::En)),
            ("es_MX.UTF-8", Some(Locale::Es)),
            ("PL-pl", Some(Locale::Pl)),
            ("zh_TW", Some(Locale::ZhTw)),
            ("zh-Hant", Some(Locale::ZhTw)),
            ("zh-Hant-TW", Some(Locale::ZhTw)),
            ("zh-HK", Some(Locale::ZhTw)),
            ("zh-CN", None),
            ("zh-Hans", None),
            ("zh", None),
            ("fr-FR", None),
            ("", None),
            ("C", None),
        ];
        for (tag, want) in cases {
            assert_eq!(Locale::from_code(tag), want, "{tag}");
        }
    }

    #[test]
    fn untranslated_fields_fall_back_to_english() {
        // Every table is built with `..EN`, so a field no translator set reads as English.
        for locale in Locale::ALL {
            assert!(!locale.strings().settings.language.is_empty(), "{locale:?}");
        }
        assert_eq!(
            (EN.settings.language_not_saved)("disk full"),
            "Language not saved: disk full"
        );
    }

    #[test]
    fn only_traditional_chinese_needs_a_cjk_font() {
        let needs: Vec<_> = Locale::ALL
            .into_iter()
            .filter(|l| l.needs_cjk_font())
            .collect();
        assert_eq!(needs, [Locale::ZhTw]);
    }

    #[test]
    fn unit_tests_resolve_auto_to_english() {
        assert_eq!(system_locale(), Locale::En);
    }
}
