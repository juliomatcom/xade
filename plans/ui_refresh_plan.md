# UI refresh: shapes, accents, icons, font, migration, changelog

Status: implemented in 0.12.0; not released. All phases ship in one release. Out of scope: new gray ramp, noise cleanup.

## P1 — Softer buttons
- Round buttons (about 7 px), dropdown triggers included, and the chat message box (10 px); windows, panels, menus and other text inputs stay square, with unchanged spacing.
- Remove idle button borders.
- Amend the square-UI rule in `wiki-llm/conventions.md`: add buttons to the exceptions (badges, chat bubble).
- egui widget visuals also shape text inputs: keep them square.
- Files: `theme.rs`, plus buttons with their own fill or rounding.

## P2 — Calmer accents
- Focused window: thin accent line instead of a filled header.
- Stop: outlined. Tabs: underlined. Tree selection and inline code: faint fill. Status bar: neutral.
- Add a button fill color token (darker green); `accent` stays for links. `on_accent` becomes white.
- Give every new or changed color a dark and a light value; keep the light contrast test green.
- Keep both composers identical (`composer.rs`, `multi_view.rs`).

## P3 — Line icons
- Embed Phosphor (MIT) in `assets/fonts` with its license; no new package.
- Replace the glyphs in `icons.rs`; Send keeps its hammer.
- Load the icon font in every font path: default, installed family, `font_family: null`, and load failure. `apply_config` does not currently set fonts in all of these.
- Point the `glyphs_exist` test at the app's font definitions.

## P4 — UI font
- Embed Inter Regular and SemiBold (SIL OFL); Inter becomes the `font_family` default.
- Use bundled JetBrains Mono for the monospace family (code, editor), configurable as `code_font_family`.
- SemiBold headings, more line spacing in chat.
- Recheck headless layouts at `MIN_WINDOW_SIZE`.

## P5 — Appearance migration (every user, once)
- Run before the first settings load.
- Keep the marker in `<data dir>/ui_state.json`, not `settings.json`, so a restored backup is not migrated again.
- No `settings.json`: new install; record the marker, nothing else.
- Back up to `settings.json.pre-<version>.bak`; never overwrite an existing one (second process or retry); leave `settings.json.bak` to Restore defaults.
- Reset only `font_family`, `code_font_family` (written beside it), `theme`, `theme_light`; keep all other text. Write atomically, following a symlink.
- Backup or write failure, or invalid JSON: report it, leave the marker unset, retry next launch.
- Record the backup path in `ui_state.json`.

## P6 — Changelog modal
- Opens once, on the first launch of a newer version. Existing `settings.json` without `ui_state.json` counts as an upgrade. Never on a new install or downgrade.
- Source: new `CHANGELOG.md` embedded with `include_str!` (GitHub release notes are only build hashes). A test requires an entry for the current version.
- Show entries newer than the last seen version; with none recorded, the current one.
- Show the backup path with Copy and Open buttons when a migration made one.
- Mark seen when shown, so parallel processes do not repeat it.
- Add "What's new" to the top-left menu; it reopens the modal, backup path included.

## Follow-up fixes
- `code_font_family` setting; the sidebar marks only the focused file; file windows wrap long lines (`word_wrap`, default on).

## P7 — Legal name
- Use `Julio César Martín Cabrera` in every legal page and notice: `LICENSE` (`Copyright (c) 2026 Julio César Martín Cabrera`), `README.md`, site footer, Terms and author metadata.

## Done
- fmt, clippy, `cargo test --workspace`, e2e green.
- Tests: migration (new install, upgrade, repeat run, restored backup, bad JSON, failed backup); modal show-once rules.
- Update `wiki-llm/ui.md`, `wiki-llm/conventions.md`, `docs/settings.md`.
- Before and after screenshots, dark and light.
