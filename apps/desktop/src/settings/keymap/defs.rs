//! The default shortcut table.

use super::*;

/// A binding as shipped: static metadata plus the default keys as `settings.json` text.
pub(super) struct Def {
    pub(super) name: Option<&'static str>,
    pub(super) action: Action,
    pub(super) group: Group,
    pub(super) title: &'static str,
    pub(super) keys: &'static str,
    pub(super) show: Show,
}

pub(super) const fn row(
    name: &'static str,
    action: Action,
    group: Group,
    title: &'static str,
    keys: &'static str,
) -> Def {
    Def {
        name: Some(name),
        action,
        group,
        title,
        keys,
        show: Show::Row,
    }
}

pub(super) const fn focus(name: &'static str, n: u8, keys: &'static str) -> Def {
    Def {
        name: Some(name),
        action: Action::FocusWindow(n),
        group: Group::Layout,
        title: "Focus window 1-9",
        keys,
        show: if n == 1 {
            Show::Through(Action::FocusWindow(9))
        } else {
            Show::Hidden
        },
    }
}

/// A binding `settings.json` cannot change.
pub(super) const fn fixed(
    action: Action,
    group: Group,
    title: &'static str,
    keys: &'static str,
) -> Def {
    Def {
        name: None,
        action,
        group,
        title,
        keys,
        show: Show::Row,
    }
}

/// A fixed binding the keymaps modal never lists.
#[cfg(debug_assertions)]
pub(super) const fn hidden(action: Action, keys: &'static str) -> Def {
    Def {
        show: Show::Hidden,
        ..fixed(action, Group::General, "Debug", keys)
    }
}

pub(super) static DEFS: &[Def] = &[
    row(
        "new_session",
        Action::NewSession,
        Group::Sessions,
        "New session in the selected workspace",
        "cmd+t",
    ),
    row(
        "new_multi_session",
        Action::NewMultiSession,
        Group::Sessions,
        "New multi-session in the selected workspace",
        "cmd+shift+t",
    ),
    row(
        "new_file",
        Action::NewFile,
        Group::Files,
        "New file",
        "cmd+n",
    ),
    row(
        "open_file",
        Action::OpenFile,
        Group::Files,
        "Open file",
        "cmd+o",
    ),
    row(
        "save",
        Action::Save,
        Group::Files,
        "Save the focused file",
        "cmd+s",
    ),
    row(
        "save_as",
        Action::SaveAs,
        Group::Files,
        "Save the focused file as",
        "cmd+shift+s",
    ),
    row(
        "open_picker",
        Action::OpenPicker,
        Group::Sessions,
        "Open session picker",
        "cmd+shift+p",
    ),
    row(
        "search_sessions",
        Action::SearchSessions,
        Group::Sessions,
        "Fuzzy search sessions",
        "cmd+shift+f",
    ),
    row(
        "quick_open",
        Action::QuickOpen,
        Group::Files,
        "Open file by name or path",
        "cmd+p",
    ),
    row(
        "reveal_in_sidebar",
        Action::RevealInSidebar,
        Group::Files,
        "Reveal file in sidebar",
        "cmd+shift+r",
    ),
    row(
        "collapse_tree",
        Action::CollapseTree,
        Group::Files,
        "Collapse file tree",
        "cmd+shift+c",
    ),
    row(
        "close_window",
        Action::CloseWindow,
        Group::Sessions,
        "Close the focused window",
        "cmd+w",
    ),
    row(
        "send",
        Action::Send,
        Group::Chat,
        "Send prompt",
        "cmd+enter",
    ),
    row(
        "send_other",
        Action::SendOther,
        Group::Chat,
        "Send the other way while running (queue / steer)",
        "cmd+shift+enter",
    ),
    row(
        "stop",
        Action::Stop,
        Group::Chat,
        "Stop the current turn",
        "cmd+period",
    ),
    row(
        "toggle_auto",
        Action::ToggleAuto,
        Group::Chat,
        "Toggle Auto mode (focused session)",
        "cmd+shift+a",
    ),
    focus("focus_window_1", 1, "cmd+1"),
    focus("focus_window_2", 2, "cmd+2"),
    focus("focus_window_3", 3, "cmd+3"),
    focus("focus_window_4", 4, "cmd+4"),
    focus("focus_window_5", 5, "cmd+5"),
    focus("focus_window_6", 6, "cmd+6"),
    focus("focus_window_7", 7, "cmd+7"),
    focus("focus_window_8", 8, "cmd+8"),
    focus("focus_window_9", 9, "cmd+9"),
    row(
        "next_window",
        Action::NextWindow,
        Group::Layout,
        "Next window",
        "ctrl+tab",
    ),
    row(
        "prev_window",
        Action::PrevWindow,
        Group::Layout,
        "Previous window",
        "ctrl+shift+tab",
    ),
    row(
        "maximize",
        Action::Maximize,
        Group::Layout,
        "Maximize / restore the focused window",
        "cmd+k cmd+m",
    ),
    row(
        "retile",
        Action::Retile,
        Group::Layout,
        "Re-tile windows",
        "cmd+r",
    ),
    row(
        "toggle_sidebar",
        Action::ToggleSidebar,
        Group::Layout,
        "Toggle the sidebar",
        "cmd+b",
    ),
    row(
        "find",
        Action::Find,
        Group::General,
        "Find in the focused window",
        "cmd+f",
    ),
    row(
        "toggle_view",
        Action::ToggleView,
        Group::General,
        "Home / Workspace",
        "cmd+shift+h",
    ),
    row(
        "shortcuts",
        Action::Shortcuts,
        Group::General,
        "Keyboard shortcuts",
        "cmd+k cmd+s",
    ),
    row(
        "open_settings",
        Action::OpenSettings,
        Group::General,
        "Open settings (settings.json)",
        "cmd+comma",
    ),
    fixed(
        Action::CloseModal,
        Group::General,
        "Close a modal",
        "escape",
    ),
    #[cfg(debug_assertions)]
    hidden(Action::DebugPanic, "cmd+shift+alt+p"),
    #[cfg(debug_assertions)]
    hidden(Action::DebugKillWriter, "cmd+shift+alt+w"),
];

/// The default keys of every configurable action, group by group: the order of the `shortcuts`
/// block of a new settings.json.
pub fn default_shortcuts() -> Vec<(&'static str, &'static str)> {
    GROUPS
        .iter()
        .flat_map(|(group, _)| DEFS.iter().filter(move |d| d.group == *group))
        .filter_map(|d| Some((d.name?, d.keys)))
        .collect()
}
