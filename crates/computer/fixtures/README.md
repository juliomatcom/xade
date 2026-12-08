# cua-driver 0.52.0 fixtures

Replayed by `tests/fake_cua_driver.py`. A version bump re-records them.

- Recorded from the signed macOS release through `serve` + `mcp --socket`: `initialize.json`
  (instructions dropped), `tools.json` (input schemas of the tools Xade calls, descriptions
  dropped), `stale_element_token.json`, `unknown_tool.json`.
- Written by hand from the tag's source (`platform-macos/src/tools/`), not recorded: recording
  them needs the driver's macOS permissions and captures the screen. `list_windows.json`,
  `window_state*.json`, `screenshot_only.json`, `action_ok.json`, `background_unavailable.json`.

To record the hand-authored ones, grant Accessibility and Screen Recording to `CuaDriver.app`
first, and strip private window contents before committing. Still unverified against a live
driver: that a password field reports `subrole: AXSecureTextField`. Stored typed text does not
depend on it (always `[typed N chars]`).
