//! egui input events to the bytes a terminal sends.

use egui::{Event, ImeEvent, Key, Modifiers};

/// What decides how an event is encoded.
#[derive(Clone, Copy, Default, Debug)]
pub struct Mode {
    pub mac: bool,
    /// Ctrl is held without Alt: any text is a side effect of a control key.
    pub ctrl: bool,
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    pub has_selection: bool,
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Input {
    Bytes(Vec<u8>),
    /// Copy the selection to the clipboard.
    Copy,
    None,
}

const PASTE_START: &str = "\x1b[200~";
const PASTE_END: &str = "\x1b[201~";

fn bytes(b: &[u8]) -> Input {
    Input::Bytes(b.to_vec())
}

pub fn encode(event: &Event, mode: Mode) -> Input {
    match event {
        Event::Text(_) if mode.ctrl => Input::None,
        Event::Text(s) | Event::Ime(ImeEvent::Commit(s)) if !s.is_empty() => bytes(s.as_bytes()),
        Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } => encode_key(*key, *modifiers, mode),
        Event::Paste(s) => paste(s, mode.bracketed_paste),
        // Off macOS these two are how egui delivers Ctrl+C and Ctrl+X.
        Event::Copy if mode.has_selection => Input::Copy,
        Event::Copy if !mode.mac => bytes(&[0x03]),
        Event::Cut if !mode.mac => bytes(&[0x18]),
        _ => Input::None,
    }
}

/// Pasted text, with line breaks sent as Enter.
pub fn paste(text: &str, bracketed: bool) -> Input {
    let mut text = text.replace("\r\n", "\r").replace('\n', "\r");
    if text.is_empty() {
        return Input::None;
    }
    if bracketed {
        // Repeated, as removing one marker can splice together another.
        while text.contains(PASTE_END) {
            text = text.replace(PASTE_END, "");
        }
        text = format!("{PASTE_START}{text}{PASTE_END}");
    }
    Input::Bytes(text.into_bytes())
}

fn encode_key(key: Key, mods: Modifiers, mode: Mode) -> Input {
    // Cmd belongs to the app.
    if mods.mac_cmd {
        return Input::None;
    }
    // Ctrl+Alt is AltGr on some keyboards, which types its character as text.
    if mods.ctrl && !mods.alt {
        if let Some(byte) = control_byte(key) {
            return bytes(&[byte]);
        }
    }
    let param = 1 + u8::from(mods.shift) + 2 * u8::from(mods.alt) + 4 * u8::from(mods.ctrl);
    // Cursor keys: `ESC [ x`, `ESC O x` in application mode, `ESC [ 1 ; m x` with modifiers.
    let cursor = |last: char| {
        let seq = match (param, mode.app_cursor) {
            (1, false) => format!("\x1b[{last}"),
            (1, true) => format!("\x1bO{last}"),
            _ => format!("\x1b[1;{param}{last}"),
        };
        Input::Bytes(seq.into_bytes())
    };
    let tilde = |code: u8| {
        let seq = match param {
            1 => format!("\x1b[{code}~"),
            _ => format!("\x1b[{code};{param}~"),
        };
        Input::Bytes(seq.into_bytes())
    };
    match key {
        Key::Enter => bytes(b"\r"),
        Key::Backspace if mods.ctrl => bytes(&[0x08]),
        Key::Backspace => bytes(&[0x7f]),
        Key::Tab if mods.shift => bytes(b"\x1b[Z"),
        Key::Tab => bytes(b"\t"),
        Key::Escape => bytes(&[0x1b]),
        Key::ArrowUp => cursor('A'),
        Key::ArrowDown => cursor('B'),
        Key::ArrowRight => cursor('C'),
        Key::ArrowLeft => cursor('D'),
        Key::Home => cursor('H'),
        Key::End => cursor('F'),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::F1 => bytes(b"\x1bOP"),
        Key::F2 => bytes(b"\x1bOQ"),
        Key::F3 => bytes(b"\x1bOR"),
        Key::F4 => bytes(b"\x1bOS"),
        Key::F5 => bytes(b"\x1b[15~"),
        Key::F6 => bytes(b"\x1b[17~"),
        Key::F7 => bytes(b"\x1b[18~"),
        Key::F8 => bytes(b"\x1b[19~"),
        Key::F9 => bytes(b"\x1b[20~"),
        Key::F10 => bytes(b"\x1b[21~"),
        Key::F11 => bytes(b"\x1b[23~"),
        Key::F12 => bytes(b"\x1b[24~"),
        _ => Input::None,
    }
}

/// The control character Ctrl+`key` types.
fn control_byte(key: Key) -> Option<u8> {
    match key {
        Key::Space => Some(0x00),
        Key::OpenBracket => Some(0x1b),
        Key::Backslash => Some(0x1c),
        Key::CloseBracket => Some(0x1d),
        _ => match key.name().as_bytes() {
            [letter @ b'A'..=b'Z'] => Some(letter & 0x1f),
            _ => None,
        },
    }
}
