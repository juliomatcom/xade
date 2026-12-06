//! Send and newline keys of the composer.

use super::*;

pub(super) fn hits(s: &Stroke, mods: Modifiers, key: Key) -> bool {
    s.key == key && mods.matches_exact(s.mods)
}

pub(super) const PLAIN_ENTER: Stroke = Stroke {
    mods: Modifiers::NONE,
    key: Key::Enter,
};

/// Whether the `send` shortcut acts as `SendOther` (true when `send_on_enter` makes plain Enter
/// the primary send key and `send` itself is not bound to plain Enter).
pub(super) fn send_acts_as_other(km: &Keymap, send_on_enter: bool) -> bool {
    send_on_enter
        && km
            .find(Action::Send)
            .and_then(|b| b.keys.first())
            .is_some_and(|s| *s != PLAIN_ENTER)
}

/// Consumes this frame's press of the local Send or SendOther key (the composer reads these
/// itself); the stroke with more modifiers goes first because `consume_key` ignores extra
/// Shift and Alt. When `send_on_enter` is true, plain unmodified Enter sends (while
/// Shift+Enter stays unconsumed for newlines), and a modified `send` shortcut (default
/// Cmd+Enter) acts as `SendOther` so both queue and steer stay one shortcut away.
pub fn take_send(input: &mut egui::InputState, send_on_enter: bool) -> Option<Action> {
    let km = current();
    let mut strokes: Vec<(Action, Stroke)> = [Action::Send, Action::SendOther]
        .into_iter()
        .filter_map(|a| Some((a, *km.find(a)?.keys.first()?)))
        .collect();
    let weight = |m: Modifiers| [m.shift, m.alt, m.ctrl, m.command, m.mac_cmd].map(u8::from);
    strokes.sort_by_key(|(_, s)| std::cmp::Reverse(weight(s.mods).iter().sum::<u8>()));
    if let Some((action, stroke)) = strokes
        .into_iter()
        .find(|(_, s)| input.consume_key(s.mods, s.key))
    {
        return Some(
            if send_on_enter && action == Action::Send && stroke != PLAIN_ENTER {
                Action::SendOther
            } else {
                action
            },
        );
    }
    if send_on_enter {
        let mut consumed = false;
        input.events.retain(|e| {
            if !consumed
                && matches!(
                    e,
                    egui::Event::Key {
                        key: Key::Enter,
                        pressed: true,
                        modifiers,
                        ..
                    } if modifiers.matches_exact(Modifiers::NONE)
                )
            {
                consumed = true;
                false
            } else {
                true
            }
        });
        if consumed {
            return Some(Action::Send);
        }
    }
    None
}

/// Hint label for the primary send key in composer placeholders.
pub fn send_hint_key(send_on_enter: bool) -> String {
    if send_on_enter {
        "Enter".to_string()
    } else {
        shortcut_text(Action::Send)
    }
}

/// Label for sending the other way (steer vs queue) for `km`, falling back to `SendOther` when
/// `send` is explicitly bound to plain Enter.
pub fn send_other_label(km: &Keymap, send_on_enter: bool, mac: bool) -> String {
    let action = if send_acts_as_other(km, send_on_enter) {
        Action::Send
    } else {
        Action::SendOther
    };
    km.find(action)
        .map(|b| km.label(b, mac))
        .unwrap_or_default()
}

/// Hint label for sending the other way (steer vs queue) while a turn runs.
pub fn send_other_hint_key(send_on_enter: bool) -> String {
    let km = current();
    send_other_label(&km, send_on_enter, cfg!(target_os = "macos"))
}

/// Composer hint while a turn is streaming: names both the default key and the opposite one.
pub fn running_send_hint(send_on_enter: bool, mode: crate::settings::config::SendMode) -> String {
    let primary = send_hint_key(send_on_enter);
    let other = send_other_hint_key(send_on_enter);
    let t = &crate::i18n::t().settings;
    let (first, second) = match mode {
        crate::settings::config::SendMode::Queue => (t.send_queue, t.send_steer),
        crate::settings::config::SendMode::Steer => (t.send_steer, t.send_queue),
    };
    (t.send_running_hint)(&primary, first, &other, second)
}
