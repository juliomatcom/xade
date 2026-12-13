# Computer Use

Computer Use lets a session see and control other apps on your computer: read a window, click, type, scroll and press keys. It runs on your own desktop, with no VM or Docker. It is off until you turn it on, for one session at a time.

> **When to use it:** If a task has a CLI, API, or Playwright test, Computer Use is the wrong tool — those are faster and more reliable. Use it for native desktop apps, visual QA, and already-logged-in UI workflows where no API exists.

It is new. macOS is the main target; Windows and Linux X11 are a **preview** that has not yet been tested on real machines.

## What you need

- **Providers:** Claude Code, Codex 0.171 or newer, OpenCode, GitHub Copilot, or [Local AI](local.md). Antigravity and Grok do not offer it yet.
- **Platforms:** macOS; Windows and Linux with X11 (preview). Wayland sessions are not supported.
- **Sessions:** single sessions. Multi-Session members do not have it yet.

## Turning it on

1. In a session, click **Computer: OFF**, next to **Auto**.
2. The first time, click **Download driver**. Xade Code downloads [`cua-driver`](https://github.com/trycua/cua) 0.52.0 (MIT, about 66 MB on macOS and 31 MB elsewhere), checks its SHA-256 and, on macOS, its code signature. Its telemetry and update checks are turned off.
3. On macOS, grant **Accessibility** and **Screen Recording** to **Cua Driver**, not to Xade Code. **Open Settings** takes you there; click **Re-check** after.
4. Pick a control mode and whether screenshots are allowed, then click **Enable**.

The button turns to **Computer: ON**. If a turn is running, the session gets the tool when it ends. Closing the session turns it off; click the button and **Disable** to turn it off sooner.

## Control modes

- **Background** (recommended): input goes to the target app while you keep using your computer. Not every app accepts input this way; on macOS, Xade Code then tries once with the real cursor and says so in the reply.
- **OS cursor**: the agent uses your mouse and keyboard, with the target window in front. On macOS, touching them stops it before its next action.

## What the model sees

The model reads a window as a numbered list of its elements (`[12] button "Save"`) and acts on those numbers. With **Allow screenshots** on, it can also ask for a picture of the window, and click by position where an element has no number.

Screenshots are off by default for Local AI, whose models read text only.

## Approvals

With **Auto off** you approve each action. With **Auto on** actions run without asking.

## Staying in control

- A small **Stop** strip stays on top of the screen while a session is controlling your computer.
- `Ctrl+Alt+Shift+K` (`⌃⌥⇧K` on macOS) stops it from any app.
- Only one session controls the computer at a time; others are told it is busy until that turn ends.
- Xade Code's own windows cannot be controlled, so an agent cannot approve its own actions.

This is not a sandbox. The agent acts with your account, in your apps, and a shell command it runs can reach the same controller. Watch what it does, and keep Auto off for anything that matters.

## Privacy

- What the model reads, including screenshots, goes to that model's provider, as your prompts and code do. With Local AI it stays on your computer.
- In its own database and logs, Xade Code keeps `[screenshot WxH]` instead of the picture, and `[typed N chars]` instead of what the tool typed.
- Text read from windows, such as titles, labels and field values, is saved with the chat. The contents of password fields are meant to be left out of it; this has not been checked on a live system yet.
- The provider CLI keeps its own history, which still records what was typed and may keep screenshots.
