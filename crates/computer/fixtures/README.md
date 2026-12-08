# cua-driver 0.52.0 fixtures

Replayed by `tests/fake_cua_driver.py`. A version bump re-records them.

Recorded from the signed macOS release through `serve` + `mcp --socket`, then scrubbed (stable pid
and window id, title renamed, screenshot bytes replaced):

- `initialize.json` (instructions dropped), `tools.json` (input schemas of the tools Xade calls,
  descriptions dropped), `stale_element_token.json`, `unknown_tool.json`.
- Against a blank TextEdit document: `list_windows.json`, `window_state.json`,
  `window_state_screenshot.json`, `screenshot_only.json`, `action_ok.json` (a background
  `type_text`), `window_state_typed.json` (read after it).
- `password_dialog.json`: an `osascript` password box holding a dummy value. It reports
  `role: AXTextField`, `subrole: AXSecureTextField`, with the value already masked.

Hand-authored, not recorded (it cannot be triggered on demand): `background_unavailable.json`.

The other apps' windows the safety tests need are made up in the fake driver, not here. Record
with a separate TextEdit instance and ask only about its pid: an unfiltered `list_windows` lists
every window on the machine.

Still unverified against a live driver: that the takeover check does not read the driver's own
foreground input as the user's.
