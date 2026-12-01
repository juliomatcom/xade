# Settings

Xade reads `settings.json` from its data folder (`<data dir>/xade/`, or `XADE_DATA_DIR`). Open it with Cmd+, (Ctrl+, off macOS) or the gear at the top right; changes apply live. A key you leave out keeps its default, an unknown key is ignored, and a bad value shows a warning in the status bar and keeps every default. Right-click the gear to restore the defaults (the old file is kept as `settings.json.bak`).

## General keys

| Key | Default | Meaning |
|---|---|---|
| `font_family` | `"Inter"` | The interface and chat font: `"Inter"` or `"JetBrains Mono"` (both bundled) or an installed family name. |
| `code_font_family` | `"JetBrains Mono"` | The font of code and file windows, with the same choices. |
| `font_size` | `13.5` | Text size, clamped to 9-28. |
| `show_whitespace` | `true` | Mark every space (dot) and tab (dash) in file windows. Colored by `theme.whitespace`. |
| `word_wrap` | `true` | Wrap long lines in file windows at word boundaries; `false` scrolls them sideways. |
| `show_fps` | `false` | Show the frame rate at the right of the status bar. |
| `restore_windows` | `true` | Reopen the session and file windows left open when Xade starts without a path. |
| `input_break_all` | `true` | The session text box breaks long words anywhere (like CSS `word-break: break-all`), saving space; `false` wraps only at word boundaries. |
| `send_on_enter` | `true` | When `true`, pressing Enter sends the prompt, Shift+Enter inserts a newline, and the `send` shortcut (Cmd+Enter) sends the other way while a turn runs; set to `false` to require `send` (Cmd+Enter) and `send_other` (Cmd+Shift+Enter). |
| `send_while_running` | `"queue"` | Default action when sending while a turn runs: `"queue"` sends it when the turn ends, `"steer"` sends it at once. Press Cmd+Enter (or `send_other` when `send_on_enter` is `false`) to do the other one. |
| `rich_output_prompt` | `"prompts/rich-output.md"` | File with the short note sent in front of the first prompt of a new provider conversation, telling the model that chat renders visuals. Resumed and imported sessions never get it, and a first prompt that is a slash command goes alone (the note follows with the next one). Same path rules and first-run file as `fork_handoff_prompt`; it is read at startup and when `settings.json` changes. A missing or unreadable file shows a status-bar warning and the bundled note is used. `null`, `""` or an empty file sends nothing. |
| `fork_handoff_prompt` | `"prompts/fork-handoff.md"` | File with the prompt a fork asks the source provider to write its state hand-off with. A relative path is relative to the data folder; absolute paths work too. Xade creates the default file on first run and never overwrites it, so edit it freely. A missing, empty or unreadable file shows a status-bar warning and the bundled prompt is used. |
| `fork_resume_prompt` | `"prompts/fork-resume.md"` | File with the short instruction placed after the hand-off file in a fork's first prompt, so the new provider continues the conversation instead of talking about the file. Same path rules, first-run file and fallback as `fork_handoff_prompt`. |
| `shortcuts` | see below | Keyboard shortcuts by action name. |
| `theme_mode` | `"dark"` | `"dark"` or `"light"`. The menu's Theme item writes it. |
| `theme` | see below | Dark theme colors by key. |
| `theme_light` | see below | Light theme colors by key. |

## Updates

An update that changes the default look resets `font_family`, `code_font_family`, `theme` and `theme_light` once, for everyone, after copying the file to `settings.json.pre-<version>.bak` (numbered if that name is taken). All other keys stay as written. The release notes show the backup's path, then and later under **What's new** in the top-left menu. To get your look back, copy the backup over `settings.json`; it is not reset again. Which notes you have seen is kept in `ui_state.json` beside it.

## Shortcuts

The `shortcuts` object maps an action name to its keys: `"cmd+t"`, or two keys for a chord, `"cmd+k cmd+m"`. `cmd` is Ctrl off macOS; modifiers are `cmd`, `ctrl`, `alt` and `shift`. Two actions cannot share keys, and a single key cannot also start a chord. Esc closing a modal is fixed.

**Sessions**

| Key | Default | Action |
|---|---|---|
| `new_session` | `cmd+t` | New session in the selected workspace |
| `new_multi_session` | `cmd+shift+t` | New multi-session in the selected workspace |
| `open_picker` | `cmd+shift+p` | Open session picker |
| `search_sessions` | `cmd+shift+f` | Fuzzy search sessions |
| `close_window` | `cmd+w` | Close the focused window |

**Files**

| Key | Default | Action |
|---|---|---|
| `new_file` | `cmd+n` | New file |
| `open_file` | `cmd+o` | Open file |
| `save` | `cmd+s` | Save the focused file |
| `save_as` | `cmd+shift+s` | Save the focused file as |
| `quick_open` | `cmd+p` | Open file by name or path |
| `reveal_in_sidebar` | `cmd+shift+r` | Reveal file in sidebar |
| `collapse_tree` | `cmd+shift+c` | Collapse file tree |

**Chat**

| Key | Default | Action |
|---|---|---|
| `send` | `cmd+enter` | Send prompt |
| `send_other` | `cmd+shift+enter` | Send the other way while running (queue / steer) |
| `stop` | `cmd+period` | Stop the current turn |
| `toggle_auto` | `cmd+shift+a` | Toggle Auto mode (focused session) |

**Layout**

| Key | Default | Action |
|---|---|---|
| `next_window` | `ctrl+tab` | Next window |
| `prev_window` | `ctrl+shift+tab` | Previous window |
| `maximize` | `cmd+k cmd+m` | Maximize / restore the focused window |
| `retile` | `cmd+r` | Re-tile windows (the top bar's Tile button) |
| `toggle_sidebar` | `cmd+b` | Toggle the sidebar (also the arrow at its top) |
| `focus_window_1` … `focus_window_9` | `cmd+1` … `cmd+9` | Focus window 1-9 |

**General**

| Key | Default | Action |
|---|---|---|
| `find` | `cmd+f` | Find in the focused window |
| `toggle_view` | `cmd+shift+h` | Home / Workspace |
| `shortcuts` | `cmd+k cmd+s` | Keyboard shortcuts |
| `open_settings` | `cmd+comma` | Open settings (settings.json) |

## Theme

`theme_mode` picks the dark or the light preset; choose it from the menu's Theme item or here. The `theme` object overrides dark colors and `theme_light` light ones, as `#rrggbb` (or `#rrggbbaa`) hex by key. Every key is optional.

| Key | Dark default | Light default | Used for |
|---|---|---|---|
| `bg_app` | `#0f1216` | `#f6f7f9` | Top bar and the app background. |
| `bg_sidebar` | `#161a20` | `#f0f2f4` | Left sidebar fill. |
| `bg_status` | `#161a20` | `#f0f2f4` | Bottom status bar fill. |
| `bg_panel` | `#161a20` | `#e9ebee` | Main panel behind the Home grid. |
| `bg_window` | `#141313` | `#f8f8f7` | Session window frame and body. |
| `bg_selected` | `#0b4a39` | `#bfe8d8` | Selected toggles and targets, and the background of selected text: a tint of `accent`. |
| `bg_row_selected` | `#10b98124` | `#05966924` | The selected workspace and the focused window's file in the sidebar: a faint, translucent fill. |
| `bg_file` | `#0f0e0e` | `#ffffff` | File (editor) window frame and body: a bit darker than `bg_window`. |
| `bg_raised` | `#1f1e1e` | `#ffffff` | Cards, message bubbles and other raised surfaces. |
| `bg_hover` | `#2a2828` | `#dadde2` | Hover fill, one step away from `bg_raised` and `bg_button`. |
| `bg_button` | `#1f1e1e` | `#e6e9ec` | Buttons and dropdowns at rest. |
| `bg_code_inline` | `#ffffff12` | `#0000000f` | Faint fill behind inline code. |
| `bg_terminal` | `#0d0c0c` | `#eef0f2` | Tool and command cards and code blocks in the chat: darker than the window around them. |
| `border` | `#2e2c2c` | `#d3d7dc` | Thin borders around panels, cards and windows. |
| `border_strong` | `#4a4848` | `#a4aab2` | Border of the message input: clearly visible against `bg_hover`. |
| `border_light` | `#bfb9b9` | `#6e747d` | High-contrast outline of the user's message bubbles. |
| `text` | `#d6dae1` | `#1f2328` | Main text. |
| `text_muted` | `#8a93a1` | `#59636e` | Secondary text: hints, labels and timestamps. |
| `accent` | `#059669` | `#047857` | Brand jade; links, the focused window's line, tab underlines and accent text. |
| `accent_fill` | `#047857` | `#047857` | Fill of primary buttons. |
| `accent_hover` | `#10b981` | `#34d399` | Hover and active fills of accent widgets. |
| `on_accent` | `#ffffff` | `#ffffff` | Text on primary and destructive buttons. |
| `ok` | `#34d399` | `#057a55` | Success: check marks, the Idle status. |
| `ok_bg` | `#123b2f` | `#d5f2e5` | Muted fill behind OK-colored text (e.g. Auto: ON), avoiding a glowing solid mint. |
| `warn` | `#d29922` | `#8f5b00` | Needs approval, steering and files with uncommitted changes. |
| `danger` | `#f85149` | `#c4232d` | Errors, failed tool calls, destructive buttons and the outlined Stop. |
| `cache_fresh` | `#4fae8e` | `#1f7a5a` | Prompt-cache "N min left" text: a muted jade readable on card fills. |
| `find_match` | `#cdf3e035` | `#05966938` | Words matched by Cmd+F other than the current one (in a file, or inside the current chat message). Translucent, drawn over the text. |
| `find_current` | `#34d399` | `#34d399` | The current Cmd+F word, in files and chats: a jade fill with its text redrawn in black. |
| `find_block` | `#cdf3e02a` | `#05966924` | Cmd+F in a chat: the tint behind the current message (other matching messages are not tinted). |
| `whitespace` | `#3a3838` | `#d0d4d9` | Markers for spaces and tabs in file windows (when `show_whitespace` is on): barely there. |
| `diff_add_bg` | `#1a3d2a` | `#d4f4dc` | Added lines in the diff view. |
| `diff_del_bg` | `#4b1d22` | `#ffdedb` | Removed lines in the diff view. |
| `broadcast_bg` | `#141d29` | `#e7f0fc` | Model-to-model broadcast container fill in Multi-Session views. |
| `broadcast_border` | `#2e4d70` | `#8db1e0` | Model-to-model broadcast container border in Multi-Session views. |
| `media_bg` | `#ffffff` | `#ffffff` | Background behind SVGs in chat and behind canvases in the browser. |
| `claude` | `#d97757` | `#b0512f` | The Claude origin badge and avatar tint. |
