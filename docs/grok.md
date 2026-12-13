# Grok

Xade Code can run sessions on the Grok Build CLI (`grok`) next to Claude Code, Antigravity, Codex and OpenCode.

- Needs the unified Grok Build CLI. Install with `curl -fsSL https://x.ai/cli/unified/install.sh | bash` and sign in with `grok login`. An older `grok` 1.x earlier on your `PATH` hides it: remove that one. Xade Code talks to `grok agent --no-leader stdio` and never reads Grok's credentials.
- The picker on Home offers Grok when installed; if it is not installed, it is hidden. Xade Code finds `grok` on your `PATH`, then in `~/.grok/bin`, `~/.local/bin`, `/opt/homebrew/bin` and `/usr/local/bin`.
- Models come from `grok models`, so the picker offers what your account has. Grok has no thinking-level setting Xade Code can use, so the effort picker only offers Default.
- Auto off: Xade Code makes Grok ask before file edits and risky shell commands. Edits open in the diff viewer for review. Denying a request ends the turn normally. Grok decides what counts as risky: harmless commands such as `echo` or `touch` run without asking.
- Auto off holds even if your Grok config sets `permission_mode` to `auto` or `always-approve`: Xade Code pins ask mode for its sessions. Your config is not changed, and a terminal `grok` keeps using it.
- Auto on: every request is approved. Changing Auto takes effect at once, with no restart.
- A message sent while Grok is working is queued and runs right after the current turn.
- Deleting a session started in Xade Code also deletes the Grok session (`grok sessions delete`).
- You can fork between Grok and the other providers, and add Grok members to a Multi-Session team.
- Not in this version: importing Grok sessions made outside Xade Code, a usage readout (`grok usage` reports one monthly figure, which the 5-hour and weekly meters cannot show) and a cost figure.
