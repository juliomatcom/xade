# GitHub Copilot

Xade Code can run sessions on the GitHub Copilot CLI (`copilot`) next to Claude Code, Antigravity, Codex, OpenCode and Grok.

- Install with `curl -fsSL https://gh.io/copilot-install | bash` and sign in with `copilot login`. Xade Code talks to `copilot --acp` and never reads Copilot's credentials.
- The picker on Home offers Copilot when installed; if it is not installed, it is hidden. Xade Code finds `copilot` on your `PATH`, then in `~/.local/bin`, `/opt/homebrew/bin` and `/usr/local/bin`.
- The model picker lists the models your Copilot plan offers, with the thinking levels each model supports. Xade Code reads them when it starts, without sending a prompt, so no premium request is used. A plan that offers no model choice (such as Copilot Free) shows only Auto, which lets Copilot choose.
- Every prompt counts against your Copilot premium-request allowance. Check it on github.com.
- Auto off: Xade Code makes Copilot ask before edits and shell commands. Edits open in the diff viewer for review. Denying a request ends the turn normally.
- Auto off holds even if your environment sets `COPILOT_ALLOW_ALL` or `COPILOT_ASSISTED_APPROVAL`: Xade Code removes both variables from the Copilot process it starts. A terminal `copilot` keeps using them.
- Auto on: every request is approved. Changing Auto takes effect at once, with no restart.
- A message sent while Copilot is working steers the running turn.
- Copilot has no way to delete a session. Deleting one in Xade Code removes it from Xade Code only; Copilot keeps its own copy in `~/.copilot`.
- You can fork between Copilot and the other providers, and add Copilot members to a Multi-Session team.
- Not in this version: importing Copilot sessions made outside Xade Code and a usage readout.
