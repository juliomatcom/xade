//! The words of settings, theme, shortcuts, backup and updates (`settings/`), with their English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// The menu item that holds the language list.
    pub language: &'static str,
    /// The language list's first entry: follow the system.
    pub language_auto: &'static str,
    /// Warning when the choice could not be written to settings.json (the reason follows).
    pub language_not_saved: fn(&str) -> String,
    /// Shortcut description: New session in the selected workspace.
    pub keymap_new_session: &'static str,
    /// Shortcut description: New multi-session in the selected workspace.
    pub keymap_new_multi_session: &'static str,
    pub keymap_new_terminal: &'static str,
    /// Shortcut description: New file.
    pub keymap_new_file: &'static str,
    /// Shortcut description: Open file.
    pub keymap_open_file: &'static str,
    /// Shortcut description: Save the focused file.
    pub keymap_save: &'static str,
    /// Shortcut description: Save the focused file as.
    pub keymap_save_as: &'static str,
    /// Shortcut description: Open session picker.
    pub keymap_open_picker: &'static str,
    /// Shortcut description: Search sessions.
    pub keymap_search_sessions: &'static str,
    /// Shortcut description: Open file by name or path.
    pub keymap_quick_open: &'static str,
    /// Shortcut description: Reveal file in sidebar.
    pub keymap_reveal_in_sidebar: &'static str,
    /// Shortcut description: Collapse file tree.
    pub keymap_collapse_tree: &'static str,
    /// Shortcut description: Close the focused window.
    pub keymap_close_window: &'static str,
    /// Shortcut description: Send prompt.
    pub keymap_send: &'static str,
    /// Shortcut description: Send the other way while running (queue / steer).
    pub keymap_send_other: &'static str,
    /// Shortcut description: Stop the current turn.
    pub keymap_stop: &'static str,
    /// Shortcut description: Toggle Auto mode (focused session).
    pub keymap_toggle_auto: &'static str,
    /// Shortcut description: Dictate (voice input, focused session).
    pub keymap_toggle_voice: &'static str,
    /// Shortcut description: Next tab of the focused window.
    pub keymap_next_window: &'static str,
    /// Shortcut description: Previous tab of the focused window.
    pub keymap_prev_window: &'static str,
    /// Shortcut description: Maximize / restore the focused window.
    pub keymap_maximize: &'static str,
    /// Shortcut description: Re-tile windows.
    pub keymap_retile: &'static str,
    /// Shortcut description: Toggle the sidebar.
    pub keymap_toggle_sidebar: &'static str,
    /// Shortcut description: Find in the focused window.
    pub keymap_find: &'static str,
    /// Shortcut description: Home / Workspace.
    pub keymap_toggle_view: &'static str,
    /// Shortcut description: Keyboard shortcuts.
    pub keymap_shortcuts: &'static str,
    /// Shortcut description: Open settings (settings.json).
    pub keymap_open_settings: &'static str,
    /// Shortcut description: Close a modal.
    pub keymap_close_modal: &'static str,
    /// Shortcut description: Show tab 1-9 of the focused window.
    pub keymap_focus_window: &'static str,
    /// Shortcut group: sessions.
    pub keymap_group_sessions: &'static str,
    /// Shortcut group: files.
    pub keymap_group_files: &'static str,
    /// Shortcut group: chat.
    pub keymap_group_chat: &'static str,
    /// Shortcut group: layout.
    pub keymap_group_layout: &'static str,
    /// Shortcut group: general.
    pub keymap_group_general: &'static str,
    /// Keyboard shortcuts dialog title.
    pub keymaps_title: &'static str,
    /// Footer of the shortcuts dialog.
    pub keymaps_hint: &'static str,
    /// Theme menu entry: dark.
    pub theme_dark: &'static str,
    /// Theme menu entry: light.
    pub theme_light: &'static str,
    /// Composer hint verb: queue the message.
    pub send_queue: &'static str,
    /// Composer hint verb: steer the running turn.
    pub send_steer: &'static str,
    /// Composer hint while a turn runs (key, verb, other key, other verb).
    pub send_running_hint: fn(&str, &str, &str, &str) -> String,
    /// Title of the dialog for a file that cannot be imported.
    pub backup_refused_title: &'static str,
    /// Button that closes the refusal.
    pub backup_ok: &'static str,
    /// Import summary: when and by which version (time, version).
    pub backup_exported: fn(&str, &str) -> String,
    /// Import summary: workspaces, sessions and multi-sessions to add.
    pub backup_adds: fn(usize, usize, usize) -> String,
    /// Import summary: teams and memory files added only where missing.
    pub backup_adds_if_none: fn(usize, usize, usize) -> String,
    /// Import summary: the backup replaces settings.
    pub backup_settings_replace: &'static str,
    /// Import summary: the backup has no settings.
    pub backup_settings_none: &'static str,
    /// Title of the import confirmation.
    pub backup_confirm_title: &'static str,
    /// Note of the import confirmation.
    pub backup_kept_note: &'static str,
    /// Button that imports the backup.
    pub backup_import: &'static str,
    /// Button that cancels the import.
    pub backup_cancel: &'static str,
    /// Export error: the database could not be read (reason).
    pub backup_err_read_conversations: fn(&str) -> String,
    /// Export error: the backup could not be encoded (reason).
    pub backup_err_encode: fn(&str) -> String,
    /// Backup error: a file could not be written (path, reason).
    pub backup_err_write: fn(&str, &str) -> String,
    /// Export error: the worker died (reason).
    pub backup_err_export_stopped: fn(&str) -> String,
    /// Backup error: a file could not be read (path, reason).
    pub backup_err_read: fn(&str, &str) -> String,
    /// Refusal: the file is not valid JSON.
    pub backup_corrupt: &'static str,
    /// Refusal: the file is not a backup.
    pub backup_not_a_backup: &'static str,
    /// Refusal: no format version.
    pub backup_no_format_version: &'static str,
    /// Refusal: made by a newer format (found, supported).
    pub backup_newer_format: fn(u64, u64) -> String,
    /// Refusal: no database version.
    pub backup_no_schema_version: &'static str,
    /// Refusal: made by a newer database (found, supported).
    pub backup_newer_schema: fn(u64, u64) -> String,
    /// Refusal: the content does not fit (reason).
    pub backup_incompatible: fn(&str) -> String,
    /// Refusal: the settings inside are invalid (reason).
    pub backup_settings_invalid: fn(&str) -> String,
    /// Refusal: the backup is inconsistent (what is wrong).
    pub backup_damaged: fn(&str) -> String,
    /// Damage detail: a workspace appears twice.
    pub backup_damaged_workspace_twice: &'static str,
    /// Damage detail: a multi-session appears twice.
    pub backup_damaged_multi_twice: &'static str,
    /// Damage detail: a multi-session points at a missing workspace.
    pub backup_damaged_multi_no_workspace: &'static str,
    /// Damage detail: a session appears twice.
    pub backup_damaged_session_twice: &'static str,
    /// Damage detail: a session points at a missing workspace.
    pub backup_damaged_session_no_workspace: &'static str,
    /// Damage detail: a member session points at a missing multi-session.
    pub backup_damaged_member_no_multi: &'static str,
    /// Damage detail: a multi-session has a member without a unique name.
    pub backup_damaged_member_name: &'static str,
    /// Damage detail: a message points at a missing session.
    pub backup_damaged_message_no_session: &'static str,
    /// Damage detail: a session repeats a message position.
    pub backup_damaged_message_position: &'static str,
    /// Damage detail: a team message points at a missing multi-session.
    pub backup_damaged_team_message_no_multi: &'static str,
    /// Damage detail: a team feed repeats a position.
    pub backup_damaged_feed_position: &'static str,
    /// Refusal: a file has an unsafe name (the name).
    pub backup_unsafe_name: fn(&str) -> String,
    /// Refusal: a team inside is invalid (reason).
    pub backup_team_invalid: fn(&str) -> String,
    pub backup_review_prefs_invalid: fn(&str) -> String,
    /// Import error: the database is gone (reason).
    pub backup_db_unavailable: fn(&str) -> String,
    /// Import error: the database stopped midway.
    pub backup_db_stopped: &'static str,
    /// Import error: nothing was changed (reason).
    pub backup_import_failed: fn(&str) -> String,
    /// Import warning: the old settings could not be kept (file, reason).
    pub backup_settings_not_kept: fn(&str, &str) -> String,
    /// Import warning: the settings could not be written (reason).
    pub backup_settings_not_imported: fn(&str) -> String,
}

pub const EN: Strings = Strings {
    language: "Language",
    language_auto: "Auto (system)",
    language_not_saved: |reason| format!("Language not saved: {reason}"),
    keymap_new_session: "New session in the selected workspace",
    keymap_new_multi_session: "New multi-session in the selected workspace",
    keymap_new_terminal: "New terminal",
    keymap_new_file: "New file",
    keymap_open_file: "Open file",
    keymap_save: "Save the focused file",
    keymap_save_as: "Save the focused file as",
    keymap_open_picker: "Open session picker",
    keymap_search_sessions: "Search sessions",
    keymap_quick_open: "Open file by name or path",
    keymap_reveal_in_sidebar: "Reveal file in sidebar",
    keymap_collapse_tree: "Collapse file tree",
    keymap_close_window: "Close the focused tab (and its window with the last one)",
    keymap_send: "Send prompt",
    keymap_send_other: "Send the other way while running (queue / steer)",
    keymap_stop: "Stop the current turn",
    keymap_toggle_auto: "Toggle Auto mode (focused session)",
    keymap_toggle_voice: "Dictate: start or stop voice input (focused session)",
    keymap_next_window: "Next tab of the focused window",
    keymap_prev_window: "Previous tab of the focused window",
    keymap_maximize: "Maximize / restore the focused window",
    keymap_retile: "Re-tile windows",
    keymap_toggle_sidebar: "Toggle the sidebar",
    keymap_find: "Find in the focused window",
    keymap_toggle_view: "Home / Workspace",
    keymap_shortcuts: "Keyboard shortcuts",
    keymap_open_settings: "Open settings (settings.json)",
    keymap_close_modal: "Close a modal",
    keymap_focus_window: "Show tab 1-9 of the focused window",
    keymap_group_sessions: "Sessions",
    keymap_group_files: "Files",
    keymap_group_chat: "Chat",
    keymap_group_layout: "Layout",
    keymap_group_general: "General",
    keymaps_title: "Keyboard shortcuts",
    keymaps_hint: "Press ? outside a text field to open this list.",
    theme_dark: "Dark",
    theme_light: "Light",
    send_queue: "queue",
    send_steer: "steer",
    send_running_hint: |key, verb, other_key, other_verb| {
        format!("{key} to {verb}, {other_key} to {other_verb}")
    },
    backup_refused_title: "Cannot import this file",
    backup_ok: "OK",
    backup_exported: |at, version| format!("Exported {at} by Xade Code {version}."),
    backup_adds: |workspaces, sessions, multis| {
        format!(
            "{}, {} and {} to add.",
            plural(workspaces, "workspace", "workspaces"),
            plural(sessions, "session", "sessions"),
            plural(multis, "multi-session", "multi-sessions"),
        )
    },
    backup_adds_if_none: |teams, files, schedules| {
        format!(
            "{}, {}, {}: added only where you have none.",
            plural(teams, "saved team", "saved teams"),
            plural(files, "memory file", "memory files"),
            plural(schedules, "scheduled task", "scheduled tasks"),
        )
    },
    backup_settings_replace:
        "Settings replace your current ones; the current file is kept as settings.json.bak.",
    backup_settings_none: "This backup has no settings; yours stay as they are.",
    backup_confirm_title: "Import backup?",
    backup_kept_note:
        "Anything already in Xade Code is kept. Importing the same file again adds nothing.",
    backup_import: "Import",
    backup_cancel: "Cancel",
    backup_err_read_conversations: |e| format!("Could not read the conversations: {e}"),
    backup_err_encode: |e| format!("Could not encode the backup: {e}"),
    backup_err_write: |path, e| format!("Could not write {path}: {e}"),
    backup_err_export_stopped: |e| format!("The export stopped unexpectedly: {e}"),
    backup_err_read: |path, e| format!("Could not read {path}: {e}"),
    backup_corrupt: "The selected file is corrupt or not a valid JSON backup.",
    backup_not_a_backup: "This file is not a Xade Code backup.",
    backup_no_format_version:
        "This backup has no valid format version, so Xade Code cannot tell how to read it.",
    backup_newer_format: |version, supported| {
        format!(
            "This backup uses format version {version}, newer than this Xade Code understands \
             ({supported}). Update Xade Code to import it."
        )
    },
    backup_no_schema_version:
        "This backup has no valid database version, so Xade Code cannot tell how to read it.",
    backup_newer_schema: |schema, supported| {
        format!(
            "This backup was made with a newer database version ({schema}) than this Xade Code \
             supports ({supported}). Update Xade Code to import it."
        )
    },
    backup_incompatible: |e| {
        format!("This backup is damaged or incompatible, so nothing was imported ({e}).")
    },
    backup_settings_invalid: |e| format!("The settings in this backup are invalid ({e})."),
    backup_damaged: |what| format!("This backup is damaged ({what}), so nothing was imported."),
    backup_damaged_workspace_twice: "a workspace appears twice",
    backup_damaged_multi_twice: "a multi-session appears twice",
    backup_damaged_multi_no_workspace: "a multi-session points at a missing workspace",
    backup_damaged_session_twice: "a session appears twice",
    backup_damaged_session_no_workspace: "a session points at a missing workspace",
    backup_damaged_member_no_multi: "a member session points at a missing multi-session",
    backup_damaged_member_name: "a multi-session has a member without a unique name",
    backup_damaged_message_no_session: "a message points at a missing session",
    backup_damaged_message_position: "a session repeats a message position",
    backup_damaged_team_message_no_multi: "a team message points at a missing multi-session",
    backup_damaged_feed_position: "a team feed repeats a position",
    backup_unsafe_name: |key| {
        format!(
            "This backup holds a file with an unsafe name (\"{key}\"), so nothing was imported."
        )
    },
    backup_team_invalid: |e| format!("A team in this backup is invalid ({e})."),
    backup_review_prefs_invalid: |e| {
        format!("The diff review choices in this backup are invalid ({e}).")
    },
    backup_db_unavailable: |e| format!("The database is not available: {e}"),
    backup_db_stopped: "The database stopped before the import finished.",
    backup_import_failed: |e| format!("The import failed and nothing was changed ({e})."),
    backup_settings_not_kept: |bak, e| {
        format!("Settings were not imported: cannot keep {bak} ({e})")
    },
    backup_settings_not_imported: |e| format!("Settings were not imported ({e})"),
};

/// `1 session`, `2 sessions`: the English plural rule.
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
