//! Unit tests of `keymap`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use serde_json::json;

const CMD: Modifiers = Modifiers::COMMAND;
const CMD_SHIFT: Modifiers = Modifiers::COMMAND.plus(Modifiers::SHIFT);

fn press(c: &mut Chord, now: Instant, mods: Modifiers, key: Key) -> Feed {
    c.feed(&Keymap::default(), now, mods, key)
}

fn with(overrides: serde_json::Value) -> Result<Keymap, String> {
    Keymap::parse(overrides.as_object().unwrap())
}

#[test]
fn defaults_parse_and_do_not_clash() {
    let km = Keymap::default();
    assert_eq!(km.bindings().len(), DEFS.len());
    let defaults: serde_json::Map<_, _> = default_shortcuts()
        .into_iter()
        .map(|(name, keys)| (name.to_string(), keys.into()))
        .collect();
    assert_eq!(with(defaults.into()).unwrap(), km);
    assert_eq!(
        km.find(Action::NewSession).unwrap().keys,
        [Stroke {
            mods: CMD,
            key: Key::T
        }]
    );
    assert_eq!(km.find(Action::Maximize).unwrap().keys.len(), 2);
}

#[test]
fn file_and_session_shortcuts_are_distinct() {
    let now = Instant::now();
    let mut c = Chord::default();
    assert_eq!(
        press(&mut c, now, CMD, Key::N),
        Feed::Fired(Action::NewFile)
    );
    assert_eq!(
        press(&mut c, now, CMD, Key::T),
        Feed::Fired(Action::NewSession)
    );
    assert_eq!(press(&mut c, now, CMD, Key::S), Feed::Fired(Action::Save));
    assert_eq!(
        press(&mut c, now, CMD_SHIFT, Key::S),
        Feed::Fired(Action::SaveAs)
    );
}

#[test]
fn every_binding_fires_its_action() {
    let now = Instant::now();
    let km = Keymap::default();
    for b in km.bindings().iter().filter(|b| !b.action.is_local()) {
        let mut c = Chord::default();
        let mut last = Feed::Ignored;
        for s in &b.keys {
            last = c.feed(&km, now, s.mods, s.key);
        }
        assert_eq!(last, Feed::Fired(b.action));
    }
}

#[test]
fn chord_fires_within_timeout_and_cancels_otherwise() {
    let t0 = Instant::now();
    let mut c = Chord::default();
    assert_eq!(press(&mut c, t0, CMD, Key::K), Feed::Armed);
    assert!(c.armed(t0));
    let soon = t0 + Duration::from_millis(1000);
    assert_eq!(
        press(&mut c, soon, CMD, Key::S),
        Feed::Fired(Action::Shortcuts)
    );
    assert!(!c.armed(soon));

    // Second key without Cmd still counts.
    press(&mut c, t0, CMD, Key::K);
    assert_eq!(
        press(&mut c, soon, Modifiers::NONE, Key::S),
        Feed::Fired(Action::Shortcuts)
    );

    // Timeout: the late key is a fresh press (plain Cmd+S saves), not the chord's second key.
    press(&mut c, t0, CMD, Key::K);
    let late = t0 + CHORD_TIMEOUT + Duration::from_millis(1);
    assert!(!c.armed(late));
    assert_eq!(press(&mut c, late, CMD, Key::S), Feed::Fired(Action::Save));

    // Another key cancels.
    press(&mut c, t0, CMD, Key::K);
    assert_eq!(press(&mut c, soon, CMD, Key::Q), Feed::Cancelled);
    assert_eq!(press(&mut c, soon, CMD, Key::S), Feed::Fired(Action::Save));

    // expire() drops a stale chord.
    press(&mut c, t0, CMD, Key::K);
    c.expire(late);
    assert!(c.remaining(late).is_none());
}

#[test]
fn shift_variants_do_not_cross_fire() {
    let now = Instant::now();
    let mut c = Chord::default();
    assert_eq!(press(&mut c, now, CMD, Key::F), Feed::Fired(Action::Find));
    assert_eq!(
        press(&mut c, now, CMD_SHIFT, Key::F),
        Feed::Fired(Action::SearchSessions)
    );
    assert_eq!(
        press(&mut c, now, CMD, Key::T),
        Feed::Fired(Action::NewSession)
    );
    assert_eq!(
        press(&mut c, now, CMD_SHIFT, Key::T),
        Feed::Fired(Action::NewTerminal)
    );
    assert_eq!(
        press(&mut c, now, CMD_SHIFT, Key::N),
        Feed::Fired(Action::NewMultiSession)
    );
    assert_eq!(press(&mut c, now, CMD, Key::H), Feed::Ignored);
    assert_eq!(
        press(&mut c, now, CMD_SHIFT, Key::H),
        Feed::Fired(Action::ToggleView)
    );
    assert_eq!(
        press(&mut c, now, Modifiers::CTRL, Key::Tab),
        Feed::Fired(Action::NextWindow)
    );
    assert_eq!(
        press(
            &mut c,
            now,
            Modifiers::CTRL.plus(Modifiers::SHIFT),
            Key::Tab
        ),
        Feed::Fired(Action::PrevWindow)
    );
}

#[test]
fn labels_read_naturally() {
    let km = Keymap::default();
    let label = |a, mac| km.label(km.find(a).expect("binding"), mac);
    assert_eq!(label(Action::NewFile, true), "\u{2318}N");
    assert_eq!(label(Action::NewSession, true), "\u{2318}T");
    assert_eq!(label(Action::Shortcuts, true), "\u{2318}K \u{2318}S");
    assert_eq!(label(Action::NextWindow, true), "Ctrl+Tab");
    assert_eq!(label(Action::ToggleSidebar, true), "\u{2318}B");
    assert_eq!(label(Action::ToggleView, true), "Shift+\u{2318}H");
    assert_eq!(label(Action::Shortcuts, false), "Ctrl+K Ctrl+S");
    assert_eq!(
        label(Action::FocusWindow(1), true),
        "\u{2318}1 \u{2026} \u{2318}9"
    );
}

#[test]
fn strokes_parse_with_modifiers_and_key_names() {
    let stroke = |t| parse_stroke(t).unwrap();
    assert_eq!(
        stroke("cmd+t"),
        Stroke {
            mods: CMD,
            key: Key::T
        }
    );
    assert_eq!(stroke("Cmd+Shift+A").mods, CMD_SHIFT);
    assert_eq!(stroke("ctrl+tab").key, Key::Tab);
    assert_eq!(stroke("alt+f5").mods, Modifiers::ALT);
    assert_eq!(stroke("cmd+f12").key, Key::F12);
    assert_eq!(stroke("cmd+period").key, Key::Period);
    assert_eq!(stroke("escape").mods, Modifiers::NONE);
    assert_eq!(stroke("cmd+0").key, Key::Num0);
    assert_eq!(parse_keys("cmd+k  cmd+m").unwrap().len(), 2);
    for bad in ["", "cmd+", "cmd+nokey", "hyper+t", "cmd+k cmd+m cmd+t"] {
        assert!(parse_keys(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn overrides_replace_only_the_named_actions() {
    let km = with(json!({"new_session": "cmd+j", "maximize": "cmd+k cmd+x"})).unwrap();
    let now = Instant::now();
    let mut c = Chord::default();
    let mut feed = |mods, key| c.feed(&km, now, mods, key);
    assert_eq!(feed(CMD, Key::J), Feed::Fired(Action::NewSession));
    assert_eq!(feed(CMD, Key::T), Feed::Ignored);
    assert_eq!(feed(CMD, Key::N), Feed::Fired(Action::NewFile));
    assert_eq!(feed(CMD, Key::K), Feed::Armed);
    assert_eq!(feed(CMD, Key::X), Feed::Fired(Action::Maximize));
    assert_eq!(feed(CMD, Key::K), Feed::Armed);
    assert_eq!(feed(CMD, Key::M), Feed::Cancelled);
    assert_eq!(
        km.label(km.find(Action::NewSession).unwrap(), true),
        "\u{2318}J"
    );
}

#[test]
fn invalid_shortcuts_are_errors() {
    for bad in [
        json!({"nope": "cmd+j"}),
        json!({"escape": "cmd+j"}),
        json!({"new_session": 3}),
        json!({"new_session": null}),
        json!({"new_session": "cmd+"}),
        json!({"new_session": "escape"}),
        // Two of the user's own bindings on one key.
        json!({"new_session": "cmd+j", "new_file": "cmd+j"}),
        // A lone key of their own that starts a chord of their own.
        json!({"new_session": "cmd+j", "toggle_sidebar": "cmd+j cmd+l"}),
    ] {
        assert!(with(bad.clone()).is_err(), "{bad}");
    }
    let err = with(json!({"new_session": "cmd+j", "new_file": "cmd+j"})).unwrap_err();
    assert!(
        err.contains("new_session") && err.contains("new_file"),
        "{err}"
    );
}

#[test]
fn a_binding_on_the_keys_of_a_default_takes_them_and_unbinds_that_default() {
    // Cmd+N is New File's default: giving it to New Session leaves New File unbound.
    let km = with(json!({"new_session": "cmd+n"})).unwrap();
    assert!(km.find(Action::NewFile).is_none());
    assert_eq!(
        km.find(Action::NewSession).unwrap().keys,
        [Stroke {
            mods: CMD,
            key: Key::N
        }]
    );
    // Moving that default away yourself leaves nothing to unbind.
    let km = with(json!({"new_file": "cmd+j", "new_session": "cmd+n"})).unwrap();
    assert!(km.find(Action::NewFile).is_some());
    assert_eq!(km.bindings().len(), DEFS.len());
    // A lone key that starts default chords unbinds those chords.
    let km = with(json!({"new_session": "cmd+k"})).unwrap();
    assert!(km.find(Action::Maximize).is_none());
}

#[test]
fn cmd_glyph_exists() {
    let ctx = egui::Context::default();
    ctx.run_pass(egui::RawInput::default(), |_| {})
        .drop_without_applying_deltas();
    let missing: Vec<&str> = ctx.fonts_mut(|f| {
        [MAC_CMD]
            .into_iter()
            .filter(|g| !f.has_glyphs(&egui::FontId::proportional(13.5), g))
            .collect()
    });
    assert!(missing.is_empty(), "missing glyphs: {missing:?}");
}

#[test]
fn take_send_on_enter_sends_plain_enter_and_leaves_shift_enter_for_newline() {
    let key_ev = |modifiers: Modifiers| egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let mut input = egui::InputState::default();
    input.events.push(key_ev(Modifiers::NONE));
    assert_eq!(take_send(&mut input, false), None);
    assert_eq!(input.events.len(), 1, "plain Enter untouched when disabled");

    assert_eq!(take_send(&mut input, true), Some(Action::Send));
    assert!(input.events.is_empty(), "plain Enter consumed when enabled");

    input.events.push(key_ev(Modifiers::SHIFT));
    assert_eq!(take_send(&mut input, true), None);
    assert_eq!(input.events.len(), 1, "Shift+Enter stays for newline");

    input.events.clear();
    input.events.push(key_ev(CMD));
    assert_eq!(
        take_send(&mut input, true),
        Some(Action::SendOther),
        "Cmd+Enter sends the other way when Enter is primary"
    );

    input.events.clear();
    input.events.push(key_ev(CMD));
    assert_eq!(
        take_send(&mut input, false),
        Some(Action::Send),
        "Cmd+Enter stays primary when send_on_enter is false"
    );

    input.events.clear();
    input.events.push(key_ev(CMD_SHIFT));
    assert_eq!(take_send(&mut input, true), Some(Action::SendOther));

    let q = running_send_hint(true, crate::settings::config::SendMode::Queue);
    assert!(
        q.starts_with("Enter to queue, ") && q.ends_with(" to steer"),
        "{q}"
    );
    let s = running_send_hint(true, crate::settings::config::SendMode::Steer);
    assert!(
        s.starts_with("Enter to steer, ") && s.ends_with(" to queue"),
        "{s}"
    );

    // When `send` is explicitly rebound to plain Enter, the alternate label falls back to
    // `send_other` instead of showing "Enter" for both.
    let km_plain = with(json!({"send": "enter"})).unwrap();
    let other_label = send_other_label(&km_plain, true, true);
    assert_ne!(other_label, "Enter");
    assert_eq!(other_label, "Shift+\u{2318}Enter");
}

#[test]
fn a_focused_terminal_keeps_ctrl_keys_and_leaves_the_app_its_own() {
    // macOS: Ctrl and Cmd are different keys.
    let mac_ctrl = Modifiers::CTRL;
    let mac_cmd = Modifiers::MAC_CMD.plus(Modifiers::COMMAND);
    assert!(terminal_owns(mac_ctrl, Key::C));
    assert!(terminal_owns(mac_ctrl, Key::W));
    assert!(!terminal_owns(mac_cmd, Key::W));
    assert!(!terminal_owns(mac_cmd.plus(Modifiers::SHIFT), Key::T));
    assert!(!terminal_owns(mac_ctrl, Key::Tab));
    // Elsewhere Cmd is Ctrl.
    let ctrl = Modifiers::CTRL.plus(Modifiers::COMMAND);
    assert!(terminal_owns(ctrl, Key::C));
    assert!(terminal_owns(ctrl, Key::K));
    assert!(!terminal_owns(ctrl.plus(Modifiers::SHIFT), Key::T));
    assert!(!terminal_owns(ctrl.plus(Modifiers::ALT), Key::T));
    assert!(!terminal_owns(ctrl, Key::Tab));
    assert!(!terminal_owns(ctrl, Key::Num1));
    assert!(!terminal_owns(Modifiers::NONE, Key::A));
}

#[test]
fn a_users_binding_on_the_keys_of_a_default_unbinds_that_default() {
    let default = Keymap::default();
    let keys = default.find(Action::ToggleVoice).unwrap().keys.clone();
    // The user's own binding takes the default's keys: the default goes, the block stays valid.
    let km = with(json!({"new_multi_session": "cmd+shift+m"})).unwrap();
    assert_eq!(km.find(Action::NewMultiSession).unwrap().keys, keys);
    assert!(km.find(Action::ToggleVoice).is_none());
    assert_eq!(km.bindings().len(), DEFS.len() - 1);
    // Only the user's own bindings clash with one another, and a default clashing with a chord
    // the user set is dropped the same way.
    assert!(with(json!({"new_multi_session": "cmd+shift+m", "new_file": "cmd+shift+m"})).is_err());
    let chord = with(json!({"new_file": "cmd+shift+m cmd+k"})).unwrap();
    assert!(chord.find(Action::ToggleVoice).is_none());
    // Giving the default its own keys back as an override still clashes with the user's binding.
    assert!(
        with(json!({"new_multi_session": "cmd+shift+m", "toggle_voice": "cmd+shift+m"})).is_err()
    );
}

#[test]
fn export_spells_every_binding_so_that_it_parses_back_to_the_same_keymap() {
    let km = Keymap::default();
    let exported = km.export();
    assert_eq!(exported.len(), default_shortcuts().len());
    let map: serde_json::Map<String, serde_json::Value> = exported
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::from(v.as_str())))
        .collect();
    assert_eq!(Keymap::parse(&map).unwrap(), km);
    assert_eq!(exported["new_session"], "cmd+t");
}
