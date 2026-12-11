//! The words of shared controls and widgets (`ui/`), with their English.

/// One field per text: `&'static str` when fixed, `fn` when built from values.
pub struct Strings {
    /// Badge of an editor window.
    pub badge_file: &'static str,
    /// Picker summary: files and folders, "match" once typed (files, folders, typed).
    pub file_picker_counts: fn(usize, usize, bool) -> String,
    /// Picker summary tail when the list is cut (typed, shown).
    pub file_picker_cut: fn(bool, usize) -> String,
    /// Picker title with no workspace.
    pub file_picker_title: &'static str,
    /// Picker title scoped to one workspace (its name).
    pub file_picker_title_in: fn(&str) -> String,
    /// Picker title over all workspaces (their count).
    pub file_picker_title_all: fn(usize) -> String,
    /// Hint of the picker search box.
    pub file_picker_hint: &'static str,
    /// Picker text when there is no workspace.
    pub file_picker_no_workspace: &'static str,
    /// Picker text while files are listed.
    pub file_picker_listing: &'static str,
    /// Picker text when nothing matches.
    pub file_picker_no_match: &'static str,
    /// Tooltip of the scroll-to-top arrow.
    pub scroll_to_top: &'static str,
    /// Tooltip of the scroll-to-bottom arrow.
    pub scroll_to_bottom: &'static str,
    /// Cut, in an editable file's right-click menu.
    pub selection_cut: &'static str,
    /// Copy, in a chat's right-click menu.
    pub selection_copy: &'static str,
    /// Paste, in an editable file's right-click menu when the clipboard holds text.
    pub selection_paste: &'static str,
    /// Searches the selected text in its window, in the right-click menu.
    pub selection_find: &'static str,
    /// Quote, in a chat's right-click menu.
    pub selection_quote: &'static str,
    /// Searches the web for the selected text, in a chat's right-click menu.
    pub selection_search: &'static str,
    /// Opens the link under the click (or the selected address) in the browser, in the right-click
    /// menu.
    pub menu_open_link_in_browser: &'static str,
}

pub const EN: Strings = Strings {
    badge_file: "File",
    file_picker_counts: |files, folders, typed| {
        format!(
            "{}, {}{}",
            plural(files, "file", "files"),
            plural(folders, "folder", "folders"),
            if typed { " match" } else { "" }
        )
    },
    file_picker_cut: |typed, shown| {
        format!(
            " \u{2014} showing the {} {shown}, type more to narrow",
            if typed { "best" } else { "first" }
        )
    },
    file_picker_title: "Open file",
    file_picker_title_in: |name| format!("Open file in {name}"),
    file_picker_title_all: |n| format!("Open file in all workspaces ({n})"),
    file_picker_hint: "Search files by name or path",
    file_picker_no_workspace: "No workspace to search. Add one in the sidebar.",
    file_picker_listing: "Listing files...",
    file_picker_no_match: "No files or folders match.",
    scroll_to_top: "Scroll to top",
    scroll_to_bottom: "Scroll to bottom",
    selection_cut: "Cut",
    selection_copy: "Copy",
    selection_paste: "Paste",
    selection_find: "Find selected text",
    selection_quote: "Quote",
    selection_search: "Search with Google",
    menu_open_link_in_browser: "Open link in browser",
};

/// `1 file`, `2 files`: the English plural rule.
fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
