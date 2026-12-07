//! Two-stroke chords.

use super::*;

/// What one key press did to the chord state.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Feed {
    Ignored,
    /// The first key of a chord; waiting for the second.
    Armed,
    Fired(Action),
    /// A chord was pending and this key (or the timeout) ended it.
    Cancelled,
}

/// Chord state: the first stroke and when it was pressed.
#[derive(Default)]
pub struct Chord {
    pub(super) armed: Option<(Instant, Stroke)>,
}

impl Chord {
    /// Whether a chord is waiting for its second key.
    pub fn armed(&self, now: Instant) -> bool {
        self.remaining(now).is_some()
    }

    /// The first stroke of the pending chord, for the status bar hint.
    pub fn pending(&self, now: Instant) -> Option<Stroke> {
        self.remaining(now).and(self.armed).map(|(_, s)| s)
    }

    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        let (at, _) = self.armed?;
        CHORD_TIMEOUT
            .checked_sub(now.saturating_duration_since(at))
            .filter(|d| !d.is_zero())
    }

    /// Drops a chord whose time ran out.
    pub fn expire(&mut self, now: Instant) {
        if !self.armed(now) {
            self.armed = None;
        }
    }

    /// Feeds one key press (not a repeat).
    pub fn feed(&mut self, km: &Keymap, now: Instant, mods: Modifiers, key: Key) -> Feed {
        if let Some((at, first)) = self.armed.take() {
            if now.saturating_duration_since(at) < CHORD_TIMEOUT {
                return second(km, &first, mods, key);
            }
        }
        for b in km.bindings.iter().filter(|b| !b.action.is_local()) {
            match b.keys.as_slice() {
                [s] if hits(s, mods, key) => return Feed::Fired(b.action),
                [s, _] if hits(s, mods, key) => {
                    self.armed = Some((now, *s));
                    return Feed::Armed;
                }
                _ => {}
            }
        }
        Feed::Ignored
    }
}

/// The chord starting with `first` that `key` completes; Cmd may already be released.
pub(super) fn second(km: &Keymap, first: &Stroke, mods: Modifiers, key: Key) -> Feed {
    km.bindings
        .iter()
        .find_map(|b| match b.keys.as_slice() {
            [f, s]
                if f == first && s.key == key && (mods.matches_exact(s.mods) || mods.is_none()) =>
            {
                Some(Feed::Fired(b.action))
            }
            _ => None,
        })
        .unwrap_or(Feed::Cancelled)
}

/// Whether a focused terminal keeps this key for its shell instead of the app: Ctrl without
/// Shift, Alt or Cmd, except for the window switching keys.
pub fn terminal_owns(mods: Modifiers, key: Key) -> bool {
    let switches_window = matches!(
        key,
        Key::Tab
            | Key::Num0
            | Key::Num1
            | Key::Num2
            | Key::Num3
            | Key::Num4
            | Key::Num5
            | Key::Num6
            | Key::Num7
            | Key::Num8
            | Key::Num9
    );
    mods.ctrl && !mods.shift && !mods.alt && !mods.mac_cmd && !switches_window
}

/// Reads this frame's key presses, consuming the ones that fire or arm a shortcut so text
/// fields never see them. With `terminal_focused`, the shell's keys are left alone.
pub fn poll(
    input: &mut egui::InputState,
    chord: &mut Chord,
    now: Instant,
    terminal_focused: bool,
) -> Vec<Action> {
    let presses: Vec<(Key, Modifiers)> = input
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } => Some((*key, *modifiers)),
            _ => None,
        })
        .collect();
    let km = current();
    let mut out = Vec::new();
    for (key, mods) in presses {
        if terminal_focused && terminal_owns(mods, key) {
            continue;
        }
        let was_armed = chord.armed(now);
        match chord.feed(&km, now, mods, key) {
            Feed::Fired(action) => {
                input.consume_key(mods, key);
                if was_armed {
                    // With Cmd already released the second key also arrives as text.
                    input.events.retain(
                        |e| !matches!(e, Event::Text(t) if t.eq_ignore_ascii_case(key.name())),
                    );
                }
                out.push(action);
            }
            Feed::Armed => {
                input.consume_key(mods, key);
            }
            Feed::Ignored | Feed::Cancelled => {}
        }
    }
    out
}
