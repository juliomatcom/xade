# Changelog

## 0.14.0

Promote solo chats to Multi-Session, live activity ring on metrics, and smoother non-Claude startup:

- **Continue any session as Multi-Session**: click the team icon in any idle single session's header to add more models and move into a new Multi-Session carrying the prior user and assistant messages (without tool calls), while keeping the original conversation untouched.
- **Working activity ring on metrics**: while a turn runs, an orbiting accent arc animates around the context window ring (keeping your current context usage visible underneath) to show metrics will update when the turn completes.
- **Non-Claude startup fix**: all provider preflights now run concurrently in the background, and Home waits for pending checks before showing any error banner—fixing the spurious Claude error on OpenCode-only (and other non-Claude) setups.

## 0.13.1

Windows x86_64 support:

- **Windows release**: native `xade.exe` (x86_64) with embedded app icon, no background console window, and a PowerShell installer (`scripts/install.ps1`) that installs into `%LOCALAPPDATA%\Programs\Xade`, adds a Start Menu shortcut and updates your user PATH.
- **Cross-platform process and CLI lookup**: unified child-process lifecycle, home directory lookup (`%USERPROFILE%`) and `.exe`/`.cmd` binary resolution across Claude Code, Codex, Antigravity, OpenCode and VS Code.

## 0.13.0

Teams and shared memory across all four CLIs:

- **Shared Memory** (on by default; toggle `shared_memory` in `settings.json`): plain Markdown memory files (`global`, per-workspace and per-team, 4 KB per scope) read once on the first prompt of a new session so provider prompt caches stay intact. Models can save or propose changes with inline Undo/Save cards, and `/remember` and `/forget` work with zero tokens.
- **Teams**: save any Multi-Session roster (models and thinking levels, in order) with a user-only `instructions.md` sent first on turn 1 and its own team memory, then reuse or copy it in any workspace.
- **Teams dialog**: manage teams, edit `instructions.md` with conflict detection, and add or edit team memory entries in one place (**Teams…** in the top-left menu, **Manage…** in the Multi dialog, or **Edit team** in a team header).
- **Team chat attachments**: attach files with `+`, paste files or images from the clipboard, and mention files with `@` in Multi-Session chats just like single windows.

## 0.12.1

Three fixes in chat:

- Find draws the current match in the same font and place as the text around it.
- Clicking a link or text no longer opens the Copy / Quote popup; it takes a selection.
- The message box keeps the same space on both sides, whether or not a reply is running.

## 0.12.0

A fresh look:

- Inter for the interface and JetBrains Mono for code and files, with more space between lines in chat. Change either with `font_family` and `code_font_family` in settings.
- The sidebar marks only the file of the focused window.
- File windows wrap long lines; set `word_wrap` to `false` to scroll sideways instead.
- New line icons.
- Rounded buttons without outlines at rest, and a rounded message box.
- Quieter colors: a thin line marks the focused window, Stop is outlined and tabs are underlined.
- These notes now open after each update. Find them again under **What's new** in the top-left menu.
