//! Shortcut display text.

use super::*;

// ----- labels -----

pub(super) fn key_text(key: Key) -> &'static str {
    match key {
        Key::Escape => "Esc",
        k => k.symbol_or_name(),
    }
}

/// Only ⌘ exists in egui's default fonts (checked by `cmd_glyph_exists`); the other
/// modifiers are spelled out.
pub fn stroke_label(s: &Stroke, mac: bool) -> String {
    let m = s.mods;
    let cmd = m.command || m.mac_cmd;
    let mut out = String::new();
    for (on, name) in [
        (m.ctrl || (cmd && !mac), "Ctrl+"),
        (m.alt, "Alt+"),
        (m.shift, "Shift+"),
        (cmd && mac, MAC_CMD),
    ] {
        if on {
            out.push_str(name);
        }
    }
    out + key_text(s.key)
}

pub const MAC_CMD: &str = "\u{2318}";

pub(super) fn keys_label(keys: &[Stroke], mac: bool) -> String {
    keys.iter()
        .map(|s| stroke_label(s, mac))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The label of the first binding of `action`, for tooltips.
pub fn shortcut_text(action: Action) -> String {
    let km = current();
    km.find(action)
        .map(|b| km.label(b, cfg!(target_os = "macos")))
        .unwrap_or_default()
}

/// "⌘C" (or "Ctrl+C"), for the system's own keys, which are not bindings.
pub fn command_text(key: Key) -> String {
    let mods = Modifiers::COMMAND;
    stroke_label(&Stroke { mods, key }, cfg!(target_os = "macos"))
}
