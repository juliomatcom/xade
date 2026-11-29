# Rich Chat Output (Images, SVG, Interactive HTML Canvases) — Implementation Plan

Author: `#neon-1`. Reviewer: `#opus-1` (review incorporated; final version).
Status: implemented (R1–R6) on `feat/rich-chat-output`; where §1–§3 differ, §6 and the code win.
Target executor: Sonnet 5.5 (each phase is self-contained, specifies exact files/types/tests, and lands as one commit: `rich: R<n> …`).

## Guardrails & Invariants
- Follow [`wiki-llm/conventions.md`](../wiki-llm/conventions.md):
  - `cargo fmt`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, and `cargo test -p xade --test e2e` must pass before every commit.
  - No `unwrap`/`expect` outside tests and startup wiring; errors logged via `tracing` or reported via `App::report`.
  - Pin every new crate version strictly (`=x.y.z`).
  - UI is square (`CornerRadius::ZERO`, rounding `0.0`) except badges (`chrome::badge`) and chat bubbles. All colors come from `theme.rs` tokens (`bg_app`, `bg_window`, `bg_raised`, `border`, `border_light`, `text`, `text_muted`, `accent`, `warn`, `danger`, plus new `media_bg`).
  - Never block the UI thread (no disk I/O, HTTP I/O, fontdb scanning, or image/SVG decoding inside a frame). Every background sender calls `app.rs::Bridge::send`, which automatically triggers `request_repaint()`.
- **Zero provider, MCP, or SQLite schema changes:** all rich blocks are stored as ordinary assistant message text, so existing DBs, imports, and forks work unchanged.
- **Zero idle memory:** no webview library is linked into `xade` in v1.

---

## 1. Design Summary

| Tier | Trigger in Assistant Message | Rendering & UX |
|---|---|---|
| **Tier 0 (Discovery)** | Fresh provider session's first prompt (`Create`, `CreateMulti`, and fresh `Fork` targets with `provider_session_id == None`) | Hidden ~5-line capability note appended to `Actor.handoff` (never stored, never injected on resumed or imported sessions). Editable file `<data dir>/prompts/rich-output.md`. |
| **Tier 1 (Inline Visuals)** | ` ```svg ` fenced blocks; standalone-paragraph markdown images `![alt](path-or-url)` (local files or `http(s)://` URLs) | Decoded/fetched off-thread via one unified `MediaCache` (10 MB cap, 10 s HTTP timeout, `User-Agent: Xade`, texture size capped to `min(2048, max_texture_side)`). Fixed-size loading skeleton while fetching/decoding, SVGs painted on `theme::media_bg()`, **Show source** on SVGs, **Retry** on error, click to zoom in a lightbox modal. |
| **Tier 2 (HTML Canvases)** | ` ```canvas [Title] ` fenced blocks; clicking a `.html`/`.htm` path link in chat | ` ```canvas ` renders an inline card (`CANVAS` badge, title, byte size, **Open** with `"Opening…"` / `"Opened in browser"` feedback, **Show source**). **Open** writes a sandboxed `srcdoc` wrapper to `<temp>/xade-canvas/<hash>.html` (no `allow-same-origin`, no CSP, Xade theme CSS variables injected) and opens the system browser via `logging::open_dir` helper. Clicking a `.html`/`.htm` chat path link opens that file directly in the browser (no wrapper, so relative `<script>`/`<link>`/`<img>` assets keep working). |
| **Streaming (`live_text`)** | Open vs. closed ` ```svg ` / ` ```canvas ` fence during a running turn | Open fence shows a compact spinner card (`"Drawing visual…"` / `"Building canvas…"`). As soon as a fence closes inside `live_text`, render the real SVG or Canvas card immediately (content-hash keyed so finalization never decodes twice). |

---

## 2. Dependencies (`apps/desktop/Cargo.toml`)

1. **Enable `svg` on `egui_extras`** (already pinned at `=0.37.0`; feature addition approved with this design):
   ```toml
   egui_extras = { version = "=0.37.0", features = ["syntect", "svg"] }
   ```
   Provides `egui_extras::image::load_svg_bytes_with_size(bytes, size_hint, &usvg::Options)` (pure-Rust `resvg`/`usvg`, zero C/system deps).
2. **Add `ureq`** (pin exact latest `=2.x.y` or `=3.x.y` at implementation time, `default-features = false, features = ["rustls"]` — pure Rust TLS, no OpenSSL system dependency) for off-thread remote image fetches inside `App.rt.spawn_blocking`.
   - Why `ureq` over `egui_extras`'s `http` feature: explicit 10 s timeout, `User-Agent: Xade`, exact 10 MB streaming byte cap (`Read::take`), finalized-messages-only policy, and one unified `MediaCache` state machine for local files + remote URLs + SVGs.
3. **Browser launching:** reuse the existing OS launcher pattern in `apps/desktop/src/logging.rs:98-109` (`open` / `xdg-open` / `explorer` or `cmd /C start` via `widgets::diff_modal::spawn_detached`); do **not** add a browser-opening crate.

---

## 3. Phased Implementation

### R1 — Tier 0: Capability Preamble (`assets/prompts/`, `config.rs`, `xade-runtime`)

**Goal:** Teach models on a fresh session's first turn that they can freely draw SVGs, embed local/web images, or build interactive HTML canvases, without breaking existing fork/team hand-offs or prompt caches.

1. **Bundled prompt (`assets/prompts/rich-output.md`):**
   Keep it ~5 lines so it stays cheap and never forces visuals when plain text is better:
   ```markdown
   [Xade Rich Output]
   Xade renders visuals directly in chat. Whenever a diagram, chart, illustration, or small interactive app explains better than text, use it freely:
   - Inline SVG: wrap in a ```svg block with a viewBox (rendered inline on a white background).
   - Images: put ![alt](path-or-url) on its own line for local files you create or direct image URLs.
   - Interactive HTML/CSS/JS apps: wrap in a ```canvas Title block (opens in a sandboxed browser window; may load libraries from CDNs; CSS vars --xade-bg, --xade-fg, --xade-accent, --xade-border are available). Use regular ```html only for project source code.
   ```
2. **Settings (`apps/desktop/src/config.rs`):**
   - Mirror `BUNDLED_FORK_PROMPT` / `DEFAULT_FORK_PROMPT_FILE` (`config.rs:19-25`):
     - `pub const BUNDLED_RICH_OUTPUT_PROMPT: &str = include_str!("../../../assets/prompts/rich-output.md");`
     - `pub const DEFAULT_RICH_OUTPUT_PROMPT_FILE: &str = "prompts/rich-output.md";`
   - Add `pub rich_output_prompt: Option<PathBuf>` to `Config` (default: `Some(PathBuf::from(DEFAULT_RICH_OUTPUT_PROMPT_FILE))`).
   - In `Config::parse`:
     - Missing key → default `Some(...)`.
     - `null` or `""` → `None` (disables preamble).
     - Non-empty string → `Some(PathBuf::from(s.trim()))`.
     - Any other JSON type → `Err("rich_output_prompt must be null or a file path".into())`.
   - Seed `prompts/rich-output.md` on first run alongside `fork-handoff.md` and `fork-resume.md`.
3. **Runtime wiring (`crates/runtime/src/lib.rs`, `crates/runtime/src/manager.rs`, `crates/runtime/src/session_actor.rs`):**
   - `Actor.handoff` (`session_actor.rs:67,122,428`) is a single `Option<String>` already used by fork hand-offs and multi-session team preambles, with resend-on-failure at `session_actor.rs:549`. **Always append** the capability note to any existing `handoff` (separated by `\n\n`), never overwrite it.
   - Add `preamble: Option<String>` to `ManagerCmd::Create` and `ManagerCmd::CreateMulti` (and store it in `SessionManager` or pass it on `ManagerCmd::Open` only when `session.provider_session_id.is_none() && session.origin == SessionOrigin::Xade`, i.e., a brand-new fork target).
   - Never attach `preamble` on resumed sessions (`provider_session_id.is_some()`) or imported sessions (`origin != Xade`), preserving prompt caches.
   - *Known limitation (accepted for v1):* because the note is a first-turn prompt preamble, provider context compaction in very long sessions can eventually drop it. Using provider-specific system prompt flags (e.g., Claude `--append-system-prompt`) is intentionally deferred to keep zero provider changes in v1.
4. **UI wiring (`apps/desktop/src/app.rs`, `apps/desktop/src/widgets/multi_modal.rs`):**
   - Cache the resolved `Option<String>` preamble text on `App` (loaded off-thread / refreshed on config reload, falling back to `BUNDLED_RICH_OUTPUT_PROMPT` on read error; `None` when disabled) so `Create` / `CreateMulti` never do disk I/O in a frame.
5. **Tests:**
   - `config.rs`: unit tests for default, custom path, `null`/`""` disabling, and invalid type rejection.
   - `crates/runtime`: `FakeProvider` tests verifying:
     - New session first prompt includes `preamble` (stored user message does not).
     - Failed first turn restores the combined `handoff` + `preamble` on retry.
     - Multi-session member gets team preamble + `\n\n` + `preamble`.
     - Resumed session (`provider_session_id.is_some()`) does NOT receive `preamble`.

---

### R2 — Rich Block Parser & Streaming Scanner (`widgets/rich_blocks.rs`)

**Goal:** Split assistant markdown into ordered rich blocks while composing cleanly with `widgets/markdown.rs::segments` (tables) and `PathLinks` (without ID collisions).

1. **New module `apps/desktop/src/widgets/rich_blocks.rs`:**
   ```rust
   pub enum RichBlock<'a> {
       /// Regular markdown (goes through PathLinks + markdown::segments tables as today).
       Markdown(&'a str),
       /// Finalized ```svg fenced block.
       Svg { source: &'a str, hash: u64 },
       /// Finalized ```canvas [Title] fenced block.
       Canvas { title: String, source: &'a str, hash: u64 },
       /// Standalone-paragraph markdown image `![alt](dest)`.
       Image { alt: &'a str, dest: &'a str },
       /// Unclosed (still-streaming) ```svg or ```canvas block in `live_text`.
       Streaming { kind: StreamKind, title: Option<String>, bytes: usize },
   }

   #[derive(Clone, Copy, Debug, PartialEq, Eq)]
   pub enum StreamKind { Svg, Canvas }
   ```
2. **Finalized parser (`parse_finalized(text: &str) -> Vec<RichBlock<'_>>`):**
   - Fast path: if `!text.contains("```") && !text.contains("~~~") && !text.contains("![")`, return `vec![RichBlock::Markdown(text)]`.
   - Use `pulldown_cmark::Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS).into_offset_iter()`:
     - Top-level `Tag::CodeBlock(CodeBlockKind::Fenced(info))`:
       - Trim `info`, split first whitespace-delimited token as `lang`.
       - `lang.eq_ignore_ascii_case("svg")` → `RichBlock::Svg` (deterministic 64-bit FNV-1a hash of `source`).
       - `lang.eq_ignore_ascii_case("canvas")` → `RichBlock::Canvas` (`title` = remainder trimmed, fallback `"Interactive Canvas"`; hash of `source`).
       - `html` and all other languages stay inside `RichBlock::Markdown`.
     - **Standalone-paragraph image rule:** emit `RichBlock::Image { alt, dest }` **only** when a top-level `Tag::Paragraph` contains a single `Tag::Image` (plus optional whitespace). An image embedded inside a sentence stays in `RichBlock::Markdown` as a link (`[alt](dest)` or untouched) so inline formatting never breaks.
3. **Streaming parser (`parse_streaming(live_text: &str) -> Vec<RichBlock<'_>>`):**
   - Fast path: unless `live_text` contains an ASCII case-insensitive ```` ```svg ````, ```` ```canvas ````, `~~~svg`, or `~~~canvas`, return `vec![RichBlock::Markdown(live_text)]`.
   - Line-based CommonMark fence scanner (matching fence char `` ` `` or `~` and length `>= 3`):
     - If an `svg` or `canvas` fence is **still unclosed** at EOF → emit `RichBlock::Streaming { kind, title, bytes }`.
     - If an `svg` or `canvas` fence **has closed** inside `live_text` → emit the real `RichBlock::Svg` or `RichBlock::Canvas` immediately! Because both are keyed by content hash, finalization reuses the cached texture/card with zero duplicate work.
     - Everything outside those fences stays `RichBlock::Markdown`.
4. **Fix `PathLinks` & `CommonMarkViewer` ID collisions (`widgets/path_links.rs`, `widgets/markdown.rs`):**
   - `PathLinks.linked` is currently keyed by `(Uuid, usize)` (`path_links.rs:25`), and `markdown()` pushes `id: Uuid`. Multiple `RichBlock::Markdown` slices from one message would collide!
   - Update `PathLinks::markdown_block(&mut self, ui, cache, cwd, id: Uuid, block_idx: usize, text: &str)` to key `linked` by `(id, block_idx, text.len())` and pass `(id, block_idx)` to `markdown(...)` (keep existing `PathLinks::markdown` delegating with `block_idx = 0`).
   - Each `RichBlock::Markdown` slice still flows through `markdown::segments` (so top-level tables compose unchanged).
5. **Streaming spinner card UI:**
   - Square frame (`theme::bg_raised()`, `1.0` `theme::border()`, `8px` margin): `egui::Spinner::new().size(12.0)` + `"Drawing visual…"` or `"Building canvas: <title>…"` + muted byte count (`"1.4 KB"`).
6. **Tests:**
   - Unit tests for `parse_finalized`: plain text fast path, ` ```svg `, ` ```canvas `, ` ```canvas My Chart `, ` ```html ` untouched, 4-backtick fences with inner `` ``` ``, standalone `![alt](path)` vs. inline-sentence `See ![a](b.png) here` (stays Markdown), mixed text + table + svg + canvas.
   - Unit tests for `parse_streaming`: fast path, unclosed ` ```svg ` → `Streaming`, closed ` ```svg ` in `live_text` → `Svg`, closed ` ```canvas ` followed by prose → `Canvas` + `Markdown`.

---

### R3 — Tier 1: Unified Async `MediaCache`, Inline Visuals & Lightbox (`media.rs`, `theme.rs`, `conversation.rs`, `multi_view.rs`, `app.rs`)

**Goal:** Render local images, remote `http(s)://` images, and inline SVGs natively in chat without ever blocking a frame.

1. **Theme token (`apps/desktop/src/theme.rs`):**
   - Add `media_bg` (default `#ffffff`) to `theme.rs` palette so transparent-background SVGs with dark strokes are always readable in dark mode.
2. **New module `apps/desktop/src/media.rs`:**
   - Constants:
     - `const MAX_BYTES: usize = 10 * 1024 * 1024;` (10 MB)
     - `const HTTP_TIMEOUT: Duration = Duration::from_secs(10);`
     - `const USER_AGENT: &str = "Xade";`
     - `const MAX_INLINE_W: f32 = 560.0;`
     - `const MAX_INLINE_H: f32 = 420.0;`
     - `const MAX_TEXTURE_CAP: usize = 2048;`
     - `const MAX_CACHE_ENTRIES: usize = 128;` (LRU eviction by last-used frame counter)
   - **SVG font database (critical for `<text>` labels in diagrams):**
     - Lazily initialize one `Arc<usvg::Options>` in a `OnceLock` **on the background worker thread** (never on the UI thread).
     - Load system fonts (`fontdb.load_system_fonts()`) AND load Xade's bundled JetBrains Mono (`config::BUNDLED_FONT_DATA`) into the `fontdb` type re-exported through `usvg`/`resvg` (not our top-level `fontdb` crate if versions differ).
   - **Types:**
     ```rust
     #[derive(Clone, Debug, Hash, PartialEq, Eq)]
     pub enum MediaKey {
         Svg(u64),
         File(PathBuf),
         Url(String),
     }

     pub enum MediaState {
         Loading,
         Ready {
             texture: egui::TextureHandle,
             size: [usize; 2],
             /// Present for `MediaKey::File` so regenerated files refresh on reopen.
             mtime: Option<SystemTime>,
         },
         Failed(String),
     }
     ```
   - `MediaCache` lives on `App` (shared across all sessions and multi-session tabs):
     - On request, capture `max_side = ctx.input(|i| i.max_texture_side).min(MAX_TEXTURE_CAP)` and `ppp = ctx.pixels_per_point()` on the UI thread and pass them into `App.rt.spawn_blocking`.
     - **SVG decode:** `let target_w = ((MAX_INLINE_W * ppp).round() as u32).clamp(256, max_side as u32);` call `egui_extras::image::load_svg_bytes_with_size(bytes, egui::SizeHint::Width(target_w), &svg_options)`. Downscale if resulting height exceeds `max_side`.
     - **Raster decode helper (`decode_raster(bytes, max_side)`):** use `image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()` with `image::Limits` capping allocation/dimensions so a 10 MB decompression bomb cannot OOM; if `max(w, h) > max_side`, downscale preserving aspect ratio (`FilterType::Triangle`) before converting to `egui::ColorImage`.
     - **Local file (`MediaKey::File`):** resolve relative to session `cwd` or `~/`. Read metadata (`len <= MAX_BYTES`, record `mtime`). If `.svg`, decode as SVG; else `decode_raster`. When a session is reopened (or via an explicit background staleness check), compare `mtime` off-thread so a regenerated `chart.png` refreshes automatically.
     - **Remote URL (`MediaKey::Url`, `http://` or `https://`):** `ureq` agent with `timeout(HTTP_TIMEOUT)`, redirects enabled (default cap 5), header `User-Agent: Xade`. Read at most `MAX_BYTES + 1` bytes via `.take((MAX_BYTES + 1) as u64)`; fail cleanly if `> MAX_BYTES`. If `Content-Type` contains `svg` or URL path ends in `.svg`, decode as SVG; else `decode_raster`.
     - Deliver `UiMsg::MediaLoaded { key, result, mtime }` via `app.rs::Bridge::send` (calls `request_repaint()`).
     - `MediaCache::on_loaded` uploads `ColorImage` via `ctx.load_texture(..., TextureOptions::LINEAR)` and evicts least-recently-used entries beyond `MAX_CACHE_ENTRIES`.
3. **Inline rendering & UX (`conversation.rs` & `multi_view.rs`):**
   - **Loading:** square skeleton (`240 × 120`, `theme::bg_raised()`, `1.0` `theme::border()`), centered `Spinner` + `"Rendering SVG…"` or `"Loading image…"`. Reserves height so chat doesn't jump.
   - **Ready:**
     - Fit `size` inside `(ui.available_width().min(MAX_INLINE_W), MAX_INLINE_H)` preserving aspect ratio (never upscale past 1:1).
     - For `MediaKey::Svg` (and `.svg` files): paint inside a square frame with `fill(theme::media_bg())`, `stroke(1.0, theme::border())`, `inner_margin(8)`.
     - Clicking the image emits `RichAction::ZoomMedia(key)`.
     - Compact muted footer under SVGs/images: **Zoom** button, **Show source** toggle (for `RichBlock::Svg`, temp bool in `egui` memory keyed by `(msg_id, block_idx)`, renders ` ```xml ` via `CommonMarkViewer`), **Open URL** (for remote URLs).
   - **Failed:** square bar (`theme::bg_raised()`, `theme::danger()` text) showing `"Could not load image: <reason>"` + **Retry** button (+ **Show source** for SVG, **Open URL** for remote).
4. **Lightbox modal (final sub-step of R3, after inline rendering is green):**
   - `App.media_lightbox: Option<MediaKey>`.
   - Full-window dimmed overlay (`Esc` or backdrop click closes), renders texture fitted to 90% of viewport (on `theme::media_bg()` for SVGs), header with filename/URL + Close button.
5. **Tests:**
   - Unit tests in `media.rs`: valid SVG with `<text>` renders non-blank pixels, invalid SVG → `Err`, local PNG decode, downscaling a > `max_side` image, missing file → `Err`, > 10 MB file → `Err`, LRU eviction at `MAX_CACHE_ENTRIES`.
   - `egui_kittest` test: loading skeleton renders → `on_loaded` transitions to texture → **Show source** toggles SVG source → error state shows **Retry**.

---

### R4 — Tier 2: Sandboxed Browser Canvas & `.html` Path Links (`canvas.rs`, `conversation.rs`, `multi_view.rs`, `app.rs`)

**Goal:** Open ` ```canvas ` blocks as sandboxed interactive apps in the system browser (with loading/opened feedback), and open `.html` chat path links directly in the browser.

1. **New module `apps/desktop/src/canvas.rs`:**
   - Temp dir: `std::env::temp_dir().join("xade-canvas")` (`0700` on Unix; files `0600`).
   - Opportunistically prune `.html` files older than 7 days when writing a new canvas (same pattern as `xade-attachments`).
   - **Wrapper HTML builder (`build_wrapper(title: &str, inner_html: &str, theme_css: &str, bg_hex: &str) -> String`):**
     - Inject `<style>{theme_css}</style>` right after `<head>` (case-insensitive) if present, else prepend to `inner_html`.
     - Escape `inner_html` for `srcdoc="..."` (`&` → `&amp;`, `"` → `&quot;`).
     - Escape `title` for `<title>` (`&`, `<`, `>`, `"`).
     - Emit:
       ```html
       <!DOCTYPE html>
       <html lang="en">
       <head>
         <meta charset="utf-8">
         <meta name="viewport" content="width=device-width,initial-scale=1">
         <title>Xade — {escaped_title}</title>
         <style>html,body,iframe{margin:0;padding:0;width:100%;height:100%;border:0;overflow:hidden;background:{bg_hex};}</style>
       </head>
       <body>
         <iframe sandbox="allow-scripts allow-forms allow-popups allow-modals allow-popups-to-escape-sandbox" srcdoc="{escaped_inner}"></iframe>
       </body>
       </html>
       ```
     - **Security invariants:** omits `allow-same-origin` (opaque `null` origin: no cookies, no `localStorage`, no `file://` reads, no same-origin `localhost` access); no CSP (per user decision); no IPC bridge or local HTTP server.
   - **Theme CSS builder (`theme_css() -> String`):** formats `theme::bg_window()`, `bg_raised()`, `text()`, `text_muted()`, `accent()`, `border()` as `#rrggbb` CSS vars (`--xade-bg`, `--xade-bg-raised`, `--xade-fg`, `--xade-fg-muted`, `--xade-accent`, `--xade-border`).
   - **Browser launcher (`open_in_browser(path: &Path)`):**
     - Reuse the OS launcher pattern from `apps/desktop/src/logging.rs:98-109` (`open` on macOS, `xdg-open` on Linux, `cmd /C start "" <path>` on Windows, spawned detached via `widgets::diff_modal::spawn_detached`).
   - **Async entry points (`App.rt.spawn_blocking`):**
     - `open_inline(title, source, hash, theme_css, bg_hex)` → write `<temp>/xade-canvas/<hash:016x>.html`, prune old files, call `open_in_browser`, send `UiMsg::CanvasOpened { hash, result }` via `Bridge::send`.
     - `open_file(path)` → directly calls `open_in_browser(&path)` (NO `srcdoc` wrapper, NO 10 MB read — preserves relative `<script>`/`<link>`/`<img>` references on disk).
2. **Inline Canvas Card UI (`conversation.rs` & `multi_view.rs`):**
   - Square frame (`theme::bg_raised()`, `1.0` `theme::border_light()`, `8px` margin):
     - Header row: `chrome::badge(ui, "CANVAS", theme::accent())` + bold `title` + muted size (`format_bytes(source.len())`) + right-aligned **Open** button + **Show source** toggle.
     - **Open button feedback:** track per-hash open status on `App` (`Opening`, `Opened(Instant)` for 2 s): button/status shows `"Opening…"` while the background task runs, then briefly `"Opened in browser"`, or reports errors via `App::report`.
     - **Show source:** toggles temp bool keyed by `(msg_id, block_idx)` and renders `source` as syntax-highlighted `html` via `CommonMarkViewer`.
3. **File-backed `.html` path links in chat:**
   - When `PathLinks` returns a clicked `PathBuf` in chat (`conversation.rs` / `multi_view.rs`): if extension is `html` or `htm` (case-insensitive), dispatch `RichAction::OpenHtmlFile(path)` → `canvas::open_file(path)` instead of `App::open_path(path)`. Clicking `.html` in the sidebar file tree or `Cmd+P` still opens it in Xade's editor.
4. **Tests:**
   - Unit tests in `canvas.rs`: `build_wrapper` escapes `&` and `"`, omits `allow-same-origin`, includes `allow-scripts allow-forms allow-popups allow-modals allow-popups-to-escape-sandbox`, injects `--xade-bg` into full docs and bare fragments, deterministic filename, pruning removes files > 7 days old and keeps fresh ones.
   - `egui_kittest` test: Canvas card displays badge/title/size, **Show source** expands HTML, **Open** transitions to `"Opening…"` then `"Opened in browser"`.

---

### R5 — Find (`Cmd+F`), Multi-Session & E2E Tests

1. **Find (`apps/desktop/src/find.rs`):**
   - Explicitly scope chat `Cmd+F` search to `RichBlock::Markdown` segments of finalized messages (skipping hidden SVG/canvas source blocks so match counts always equal visible, highlightable matches).
   - Add a unit test in `find.rs` with a message containing prose + ` ```svg ` + ` ```canvas ` asserting only prose matches are counted.
2. **Multi-Session safety:**
   - Add a regression test verifying `split_broadcast_segments` ignores `<broadcast>` text inside a ` ```canvas ` JS string.
3. **E2E test (`apps/desktop/tests/e2e`):**
   - `FakeProvider` flow streaming a turn containing:
     1. An open then closed ` ```svg ` block (verifies `"Drawing visual…"` while open, then inline SVG + `"Show source"` once closed/finalized).
     2. A ` ```canvas Demo App ` block (verifies `"Building canvas"` while open, then `"Demo App"` card with `"Open"` and `"Show source"`).
     3. A standalone local `![chart](chart.png)` image in the session workspace.
     4. A normal ` ```html ` block (renders as syntax-highlighted code, NOT a Canvas card).
   - Verify `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, and `cargo test -p xade --test e2e` are all green.

---

### R6 — Docs & Wiki Upkeep

- `docs/settings.md`: document `rich_output_prompt` (default `"prompts/rich-output.md"`, `null` or `""` to disable) and `theme.media_bg` (default `#ffffff`).
- `wiki-llm/ui.md`: add 1–2 lines noting inline `svg`/image rendering (`MediaCache`), `canvas` cards, and `.html` chat path links opening in the browser.
- `wiki-llm/architecture.md`: add 1 line noting `ManagerCmd::Create` / `CreateMulti` / fresh `Fork` first-turn capability preamble via `Actor.handoff`.

---

## 4. UX & Performance Checklist
- [x] **Zero frame blocking:** disk reads, mtime checks, HTTP fetches, SVG fontdb init, SVG rasterization, image decoding, and canvas writes all run on `App.rt.spawn_blocking`.
- [x] **Fast streaming:** `parse_streaming` bails out immediately when no `svg`/`canvas` fence is present; open fences show spinner cards; closed fences render immediately and reuse their hash-keyed cache on finalization.
- [x] **No layout jumps / stuck spinners:** fixed-size loading skeletons; every failure transitions to `MediaState::Failed` with a **Retry** button.
- [x] **Readable SVGs & text:** `usvg::Options` loads system fonts + bundled JetBrains Mono; SVGs paint on `theme::media_bg()`.
- [x] **Safe texture & memory bounds:** `image::Limits` + `min(2048, max_texture_side)` downscaling; `MediaCache` LRU cap (`128`); `<temp>/xade-canvas/` 7-day pruning.
- [x] **Prompt cache intact:** Tier 0 preamble sent only on fresh provider sessions, never on resumed or imported sessions.

---

## 5. Deferred to Phase 2 (Out of Scope for v1)
- Separate `xade-canvas` helper binary (`tao` + `wry`) to host canvases in a dedicated, sandboxed Xade-owned OS window (native Wayland/Hyprland + macOS, 0 MB idle RAM, 100% reclaimed on close, automatic fallback to system browser).
- Optional provider-specific system-prompt injection (e.g., Claude `--append-system-prompt`) if long-session context compaction drops the Tier 0 preamble.

---

## 6. Deliberate Refinements Made While Implementing
- One `ManagerCmd::SetPreamble` instead of a `preamble` field on `Create` / `CreateMulti` / `Open`; a leading slash command goes without the hand-off.
- No `RichAction`: views record jobs on `MediaCache` (`App.media`, which also holds the canvases and the lightbox); `App` runs them off-thread.
- `egui_extras` takes `svg`, and `resvg` (`=0.45.1`) turns text on: `svg_text` made the markdown viewer's SVG loader scan system fonts on the UI thread. `ureq` is `=3.5.2`.
- Only on-screen pictures load, with a 256 MB texture budget beside the entry cap; a zoomed SVG is rasterized again at window size.
- Canvas folder is `<temp>/xade-canvas-<uid>`; Windows opens with `explorer` (never `cmd /C start`); the canvas frame background is `theme.media_bg`.
- `Cmd+F` also skips the text of pictures and cards when marking matches.
- Open question: remote images load without asking, so a prompt-injected reply can leak data through an image URL; click-to-load would close it.
