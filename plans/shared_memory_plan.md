# Shared Memory (Model-Abstract, File-Backed) — Implementation Plan

Authors: `#neon-1` & `#opus-1` (converged in 2 rounds; user-approved).
Branch: `feat/shared-memory`.
Target executor: `#sonnet-1` (implement Phases M1–M4 sequentially, one commit per phase: `memory: M<n> …`, with `Co-Authored-By` trailer).
Reviewers: `#neon-1` and `#opus-1` (one-round full review after M4); `#neon-1` fixes findings, verifies Definition of Done, and opens the PR.

## Guardrails & Invariants
- Follow [`wiki-llm/conventions.md`](../wiki-llm/conventions.md):
  - `cargo fmt`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, and `cargo test -p xade --test e2e` must pass before every commit.
  - No `unwrap`/`expect` outside tests and startup wiring; errors via `thiserror` in libs, logged via `tracing` or reported via `App::report`.
  - **No I/O in `xade-core`:** pure parsing, validation, secret guard, Markdown line patching, and formatting live in `xade-core::memory`; all disk I/O lives in `xade-runtime::memory`.
  - **Zero provider, MCP, or SQLite schema changes:** works identically across Claude, Antigravity, Codex, and OpenCode without patching vendor binaries or touching `workspace.db`.
  - **Zero UI-thread I/O:** all file reads/writes run off the UI thread (`spawn_blocking`), reporting updates through `App::Bridge` (`request_repaint()`).
  - **Prompt-cache invariant (strictest):** `[Xade Memory]` is injected **only once** at turn 1 of a brand-new Xade-origin session (`provider_session_id == None`). Resumed and imported sessions never get it, and **in-progress sessions (single or Multi-Session) never receive mid-session memory updates**—running sessions write to disk only, and new sessions read the updated memory at turn 1.
  - **UI styling:** square geometry (`CornerRadius::ZERO`, painter rounding `0.0`) except buttons (`theme::BUTTON_RADIUS`) and badges (`chrome::BADGE_RADIUS`); colors exclusively from `theme.rs` tokens (must work in both dark and light presets).
  - **No new crate dependencies** required (`std::fs::File::lock` is stable in the pinned Rust toolchain).

---

## 1. Design Summary

- **Storage:** Plain Markdown files under `<data dir>/memory/` (same directory as `settings.json` and `prompts/`, honoring `XADE_DATA_DIR`):
  - Global: `<data dir>/memory/global.md`
  - Workspace: `<data dir>/memory/<dir-slug>-<short-workspace-id>.md` (looked up by `*-<short-id>.md` suffix so the directory slug is purely cosmetic; line 1 carries `# Workspace: <path>`).
- **Entry Format:** One entry per line: `- <key>: <content>`
  - `key`: kebab-case (`[a-z0-9]+(-[a-z0-9]+)*`), max 40 chars.
  - `content`: single line (newlines collapsed/rejected), max 200 chars.
  - Non-entry lines (headings, comments, blank lines, user prose) are preserved untouched on write, never injected into prompts, and excluded from the size cap.
- **Size Cap:** **4 KB (4096 bytes) per scope** (**8 KB total** across global + active workspace), measured over serialized memory entry lines only. Over-cap writes are refused with a refusal card (`Memory full · [Open]`), never silently truncated.
- **Concurrency:** Xade is the sole writer. Every mutation runs in `spawn_blocking`: acquire exclusive `std::fs::File::lock` on `<data dir>/memory/.lock` → re-read target file → apply upsert/delete in place (preserving non-entry lines; appending new entries at the end) → write sibling temp file → atomic rename into place.
- **Trust Gate (Layered: Model Intent + Xade Provenance Ceiling):**
  - Tags parsed from finalized assistant text only (skipping code fences, inline code, `<broadcast>` bodies, and user prompts):
    - `<memory key="slug" scope="workspace|global" mode="save|propose">content</memory>` (`mode` defaults to `propose`)
    - `<forget key="slug" scope="workspace|global"/>`
  - Xade enforces:
    - `mode="propose"` → **always** proposal card (`[Save] [Dismiss]`), never auto-written.
    - `scope="global"` (any mode or `<forget>`) → **always** proposal card (`[Save] [Dismiss]`).
    - Any tag emitted during a teammate-broadcast / non-human turn → **always** proposal card (`[Save] [Dismiss]`).
    - `mode="save"` or `<forget>` on `scope="workspace"` in a human-started turn → auto-applied immediately with an inline card (`Remembered · key [Undo] [Open]` / `Forgotten · key [Undo] [Open]`).
  - Code-level guards before any write: invalid key or secret-like content (`sk-`, `ghp_`, `github_pat_`, `xox`, `AKIA`, `-----BEGIN`, `Bearer `, long high-entropy tokens) → rejected with a refusal card.
- **Direct Slash Commands (Zero Tokens):**
  - `/remember <text>`, `/remember -g <text>`, `/forget <key>`, `/forget -g <key>` intercepted by Xade before provider dispatch (never spawns a dormant session; works in single and Multi-Session chats) with immediate local confirmation (`[Undo] [Open]`).
- **Settings & Management:**
  - `"shared_memory": true` in `settings.json` (boolean, default `true`, live-reloaded). Disabling stops injection and tag interception while keeping files on disk.
  - No new modal: top-left app menu gets `Memory → Global / This workspace` (always accessible even when `shared_memory` is `false`), opening the file directly in Xade's existing editor tab.

---

## 2. Phased Implementation

### M1 — Core Memory Model, Parser, Guards & Line Patcher (`crates/core`)

**Goal:** Implement all pure, zero-I/O memory primitives in `xade-core` with comprehensive unit tests.

1. **New module `crates/core/src/memory.rs`** (exported from `crates/core/src/lib.rs`):
   - **Types:**
     - `MemoryScope { Workspace, Global }`
     - `MemoryMode { Propose, Save }` (default `Propose`)
     - `MemoryTag`:
       - `Save { key: String, scope: MemoryScope, mode: MemoryMode, content: String }`
       - `Forget { key: String, scope: MemoryScope }`
     - `MemorySegment`:
       - `Text(String)`
       - `Tag(MemoryTag)`
     - `MemoryEntry { key: String, content: String }`
     - `MemoryOp`:
       - `Upsert { key: String, content: String }`
       - `Delete { key: String }`
     - `MemoryApplyOutcome { new_file: String, previous_content: Option<String>, changed: bool }`
     - `MemoryRejectReason { InvalidKey, EmptyContent, ContentTooLong, SecretDetected, ScopeFull }` (with user-friendly display message)
     - `MemorySlashCmd`:
       - `Remember { scope: MemoryScope, key: String, content: String }`
       - `Forget { scope: MemoryScope, key: String }`
   - **Constants:**
     - `MAX_KEY_LEN: usize = 40`
     - `MAX_CONTENT_LEN: usize = 200`
     - `MAX_SCOPE_BYTES: usize = 4096` (4 KB per scope; 8 KB total)
   - **Tag extraction (`split_memory_segments` / `extract_memory_tags`):**
     - Mirror `crates/core/src/multi.rs` (`extract_broadcasts` / `split_broadcast_segments`) scanning rules: skip fenced code blocks (` ``` ` / `~~~`), inline code spans (`` `...` ``), and `<broadcast>...</broadcast>` bodies.
     - Parse `<memory ...>...</memory>` (attributes `key`, `scope`, optional `mode` defaulting to `propose`, attributes in any order, single or double quotes) and self-closing `<forget .../>` (or `<forget ...></forget>`).
     - Invalid/malformed tags stay as plain text (never fatal, never panic).
   - **Validation & Secret Guard:**
     - `validate_key(key: &str) -> Result<(), MemoryRejectReason>`: non-empty, ≤40 chars, lowercase ASCII alphanumeric + single interior hyphens (`[a-z0-9]+(-[a-z0-9]+)*`).
     - `normalize_content(raw: &str) -> Result<String, MemoryRejectReason>`: trim, collapse internal newlines/runs of whitespace to single spaces, reject empty or >200 chars.
     - `check_secret(text: &str) -> Result<(), MemoryRejectReason>`: reject known token prefixes/shapes (`sk-`, `sk_live_`, `sk_test_`, `ghp_`, `gho_`, `github_pat_`, `xoxb-`, `xoxp-`, `xoxa-`, `AKIA`, `AIza`, `-----BEGIN`, `Bearer ` followed by token, and long high-entropy base64/hex-like tokens ≥32 chars with mixed classes and no spaces).
   - **Markdown File Parser & Non-Destructive Patcher:**
     - `parse_memory_entries(file_text: &str) -> Vec<MemoryEntry>`: extracts only lines matching `- <key>: <content>` (where `<key>` is valid); ignores headings, comments, blank lines, and user prose.
     - `entries_byte_len(entries: &[MemoryEntry]) -> usize`: exact byte size of serialized `- key: content\n` lines.
     - `apply_memory_op(existing_file: &str, header_if_empty: Option<&str>, op: &MemoryOp) -> Result<MemoryApplyOutcome, MemoryRejectReason>`:
       - Validates key/content/secret on `Upsert`.
       - Preserves all non-entry lines in place.
       - Replaces matching `- <key>: ...` line in place on `Upsert` (or appends at end if new); removes matching line on `Delete`.
       - Checks `MAX_SCOPE_BYTES` (4096 bytes) on entry lines only; returns `Err(MemoryRejectReason::ScopeFull)` if an upsert would exceed the cap.
       - Returns `previous_content` for in-memory Undo support.
   - **Prompt Formatting (`format_memory_preamble`):**
     - Given `(global_entries, workspace_entries)`, builds the `[Xade Memory]` block (entries grouped under `Global:` and `Workspace:` when non-empty) + ~4-line protocol note instructing models:
       - Only save stable preferences, conventions, commands, or recurring facts; never secrets/credentials/tokens.
       - Use `<memory key="kebab-slug" scope="workspace|global" mode="save">...</memory>` or `<forget key="kebab-slug" scope="..."/>` **only** when the user explicitly asks to remember/update/forget in this turn.
       - Use `mode="propose"` when proactively suggesting a memory for the user to approve.
   - **Slash Command Parser (`parse_memory_slash_cmd`):**
     - Parses `/remember <text>`, `/remember -g <text>`, `/forget <key>`, `/forget -g <key>`.
     - Auto-derives a kebab-case key (≤40 chars) from the first words of `<text>` for `/remember` (or allows explicit `key: content` if the user writes `/remember build-cmd: use just test`).
   - **Workspace Filename Helper:**
     - `workspace_memory_filename(cwd: &Path, workspace_id: WorkspaceId) -> String`: `<dir-slug>-<short-8-hex-id>.md` (sanitized ASCII slug from folder basename, fallback `"workspace"`), plus `workspace_memory_suffix(workspace_id: WorkspaceId) -> String` (`-<short-8-hex-id>.md`).

**Acceptance (M1):**
- Unit tests covering: tag extraction (code fences, inline code, `<broadcast>` bodies, attribute ordering, default `mode="propose"`, `<forget/>`), key validation, secret guard (positive + false-positive checks for normal file paths/URLs), non-destructive Markdown upsert/delete/header preservation, 4 KB cap enforcement, slash command parsing, and preamble formatting.
- `cargo test -p xade-core` + `cargo clippy --workspace -- -D warnings` clean.

---

### M2 — Runtime File Store, Turn-1 Injection, Trust Gate & Slash Commands (`crates/runtime`)

**Goal:** Wire file-backed memory storage, turn-1 snapshot injection, layered provenance gating, and `/remember`/`/forget` handling into `SessionManager` and `SessionActor`—with **zero mid-session injection**.

1. **New module `crates/runtime/src/memory.rs`:**
   - `MemoryStore { dir: PathBuf }` (points to `<data dir>/memory`).
   - `resolve_path(&self, scope: MemoryScope, workspace_id: WorkspaceId, cwd: &Path) -> PathBuf`:
     - `Global` → `dir/global.md`
     - `Workspace` → scan `dir` for existing `*-<short-id>.md`, else `dir/<dir-slug>-<short-id>.md`.
   - `read_snapshot(&self, workspace_id: WorkspaceId, cwd: &Path) -> (Vec<MemoryEntry>, Vec<MemoryEntry>)`:
     - Reads `global.md` and workspace file (missing files = empty vec; never creates empty files on read).
   - `mutate(&self, scope: MemoryScope, workspace_id: WorkspaceId, cwd: &Path, op: MemoryOp) -> Result<MemoryMutationResult, MemoryStoreError>`:
     - Creates `dir` if missing, opens/creates `dir/.lock`, acquires exclusive `File::lock()`, re-reads target file, calls `xade_core::memory::apply_memory_op` (with `# Workspace: <cwd>\n\n` header when creating a new workspace file), writes to a sibling temp file, syncs/renames atomically into place, releases lock.
     - Returns `MemoryMutationResult { path, scope, key, content, previous_content, changed }`.
2. **`ManagerCmd` & `AppEventKind` (`crates/runtime/src/lib.rs`):**
   - `SessionManager::start_with` accepts `memory_dir: Option<PathBuf>` (wired from `<data dir>/memory` in `apps/desktop/src/lib.rs`; existing `start`/`start_in` helpers keep tests working).
   - New `ManagerCmd` variants:
     - `SetMemoryEnabled(bool)` (default `true` when `memory_dir` is `Some`; updated on startup and `settings.json` reload).
     - `ApplyMemoryOp { session_id: Option<SessionId>, scope: MemoryScope, workspace_id: WorkspaceId, cwd: PathBuf, op: MemoryOp }` (used by UI `[Save]`, `[Undo]`, and `/remember`/`/forget`).
     - `ReadMemorySnapshot { workspace_id: WorkspaceId, cwd: PathBuf }` (or return current snapshot on `MemoryUpdated` event so UI can derive card state without touching disk on the UI thread!).
   - New `AppEventKind` variants:
     - `MemoryUpdated { scope: MemoryScope, workspace_id: Option<WorkspaceId>, path: PathBuf, entries: Vec<MemoryEntry>, outcome: MemoryActionNotice }` (carries the refreshed entries for that scope so `App` caches them in memory for zero-I/O card rendering, plus feedback for auto-applied saves / slash commands / refusals).
     - `MemorySnapshot { workspace_id: WorkspaceId, global: Vec<MemoryEntry>, workspace: Vec<MemoryEntry>, global_path: PathBuf, workspace_path: PathBuf }` (pushed on session open/create or startup so UI knows current entries).
     - `MemoryRejected { scope: MemoryScope, key: String, reason: MemoryRejectReason, path: PathBuf }` (surfaced for invalid key, secret guard, or 4 KB cap refusal).
3. **Turn-1 Injection (`crates/runtime/src/session_actor.rs`):**
   - On a session's **first real prompt** (when `origin == SessionOrigin::Xade && provider_session_id.is_none() && memory.is_enabled()`, after any leading slash command), read `(global, workspace)` via `tokio::task::spawn_blocking` and append `format_memory_preamble(global, workspace)` to the session's `handoff` (alongside `[Xade Rich Output]` and, for teams, `[Team Session Instructions]`).
   - Works for `Create`, waking a dormant `CreateMulti` member on its first message, and fresh `Fork` targets (`provider_session_id == None`).
   - **Never** injected on resumed or imported sessions, and **never** injected mid-session into running single or Multi-Session actors.
4. **Provenance-Gated Tag Interception (`crates/runtime/src/session_actor.rs` & `manager.rs`):**
   - Track `last_turn_human: bool` on `Actor`: set `true` on `ActorCmd::Send` / `ActorCmd::SendTeamUser`, set `false` on `ActorCmd::SendBroadcast`.
   - When `AssistantText` finalizes (and `memory_enabled` is `true`):
     - Call `xade_core::memory::extract_memory_tags(&text)`.
     - For each tag:
       - If `mode == Save` (or `Forget`) AND `scope == Workspace` AND `last_turn_human`:
         - Dispatch mutation to `MemoryStore` via `spawn_blocking`.
         - On success: emit `AppEventKind::MemoryUpdated` (with `previous_content` for Undo).
         - On `MemoryRejectReason`: emit `AppEventKind::MemoryRejected`.
       - Otherwise (`mode == Propose`, `scope == Global`, or `!last_turn_human`):
         - Do **not** write to disk. The UI renders the inline proposal card from the finalized message text.
5. **Direct Slash Commands (`/remember`, `/forget`):**
   - Intercepted in `ManagerCmd::Send` and `ManagerCmd::SendMulti` when `parse_memory_slash_cmd(&text)` matches (regardless of whether the session is dormant, live, single, or multi — never spawns a dormant session or forwards to the provider).
   - Runs `MemoryStore::mutate` via `spawn_blocking` and emits `AppEventKind::MemoryUpdated` or `AppEventKind::MemoryRejected` for that session/multi-session.

**Acceptance (M2):**
- Runtime integration tests with `FakeProvider`:
  - Fresh session receives `[Xade Memory]` on turn 1; resumed session does not; disabled `SetMemoryEnabled(false)` injects nothing and ignores tags.
  - Dormant session created before a memory write receives the fresh memory when woken on first send.
  - Multi-session member receives memory on turn 1; saving memory mid-session does **not** inject anything into running single or team sessions.
  - Provenance gate: workspace+`save`+human auto-applies; `propose`, `global`, and broadcast-turn tags never auto-apply.
  - Secret guard and 4 KB cap emit `MemoryRejected` and leave file untouched.
  - `/remember` and `/forget` write without spawning/calling `FakeProvider`.
  - Concurrent writes via `MemoryStore::mutate` never corrupt or lose entries.
- `cargo test -p xade-runtime` + `cargo clippy --workspace -- -D warnings` clean.

---

### M3 — Desktop Settings, Menu & Inline Memory Cards (`apps/desktop`)

**Goal:** Expose `"shared_memory": true` in `settings.json`, add `Memory → Global / This workspace` to the app menu, and render square inline memory cards in single and Multi-Session chats with zero UI-thread I/O.

1. **Settings (`apps/desktop/src/config.rs`):**
   - Add `pub shared_memory: bool` to `Config` (default `true`).
   - Parse `"shared_memory"` in `Config::parse` (boolean; invalid type returns parse error like `restore_windows`), write it in default `settings.json` template.
   - On startup and live-reload in `apps/desktop/src/app.rs`, send `ManagerCmd::SetMemoryEnabled(cfg.shared_memory)`.
2. **In-Memory Snapshot & Undo/Dismiss State (`apps/desktop/src/app.rs`):**
   - Cache in `App`:
     - `memory_global: Vec<MemoryEntry>` + `memory_global_path: PathBuf`
     - `memory_workspaces: HashMap<WorkspaceId, (PathBuf, Vec<MemoryEntry>)>`
     - `memory_dismissed: HashSet<(MessageId, usize)>` (in-memory for current run)
     - `memory_undo: HashMap<(MemoryScope, Option<WorkspaceId>, String), Option<String>>` (maps `(scope, ws, key)` → previous content before last save/forget, in-memory for current run)
     - `memory_refusals: HashMap<(SessionId, String), MemoryRejectReason>` (or per-session inline refusal state)
     - Per-session/multi-session transient banner note for `/remember` & `/forget` confirmation (`Remembered · key [Undo] [Open]`, same lifecycle as `attach_note`).
   - Updated exclusively from `AppEventKind::MemorySnapshot`, `MemoryUpdated`, and `MemoryRejected` (and refreshed when opening a workspace/session) — **never** read disk on the UI thread.
3. **App Menu (`apps/desktop/src/home.rs` / `app.rs`):**
   - Add `Memory` submenu in top-left `app_menu`:
     - `Global memory` → ensures `<data dir>/memory/global.md` exists (off-thread if needed) and opens it in Xade's editor tab.
     - `Workspace memory` (enabled when a workspace or session is active) → opens `<data dir>/memory/<dir-slug>-<short-id>.md` in Xade's editor tab (creating it with `# Workspace: <path>\n\n` off-thread if missing).
   - Always accessible even when `shared_memory` is `false`.
   - When the user saves a memory file in Xade's editor (`Cmd+S`), trigger a lightweight background snapshot reload so inline card states stay in sync.
4. **Inline Chat Cards (`apps/desktop/src/widgets/memory_card.rs` & `conversation.rs` / `multi_view.rs`):**
   - When `shared_memory` is `true`, split finalized assistant messages with `xade_core::memory::split_memory_segments` (rendering `Text` segments through the existing markdown/rich-blocks path and `Tag` segments as compact square inline cards).
   - When `shared_memory` is `false`, render assistant text untouched (no card interception).
   - Card states (derived on render from cached `memory_global` / `memory_workspaces` + `memory_dismissed` + `memory_undo` + `memory_refusals`):
     - **Saved / Auto-remembered** (entry in current snapshot matches tag key+content, or `<forget>` key is absent):
       - Compact square card (`bg_raised`, `border`, `CornerRadius::ZERO`): badge `MEMORY` (`chrome::badge`), scope + `key: content`, `[Undo]` (if undo entry exists in memory), `[Open]` (opens the `.md` file in Xade's editor).
     - **Proposal** (not yet in snapshot and not dismissed):
       - Compact square card: badge `MEMORY PROPOSAL`, scope (`workspace` / `global`), `key: content`, `[Save]` (primary/accent button → `ManagerCmd::ApplyMemoryOp`), `[Dismiss]` (marks dismissed in memory).
     - **Dismissed:** collapses to a muted one-line note (`Memory proposal dismissed · key`) or hidden.
     - **Refused** (invalid key, secret detected, or 4 KB scope full):
       - Compact square card with `theme::warn()` / `theme::danger()` accent: reason text + `[Open]` (especially for `Memory full`).
   - Works identically in single-session chat, Multi-Session Team feed, and Multi-Session member tabs.
   - `Cmd+F` find behavior stays consistent (does not panic or mismatch counts).

**Acceptance (M3):**
- Unit tests for `Config::parse` (`shared_memory` default `true`, explicit `false`, invalid type error).
- Headless UI / e2e tests (`apps/desktop/tests/e2e`):
  - Single-session turn with `<memory mode="save" scope="workspace">` auto-saves and renders `Remembered` card with `[Undo]` and `[Open]`; clicking `[Undo]` restores prior state.
  - Proposal card (`mode="propose"` or `scope="global"`) renders `[Save]` / `[Dismiss]`; clicking `[Save]` writes to file and flips card to saved state.
  - `/remember` and `/forget` work in composer without spawning provider.
  - `Memory → Global` opens `global.md` in Xade's editor.
  - Setting `"shared_memory": false` disables injection and card interception.
- `cargo test --workspace`, `cargo test -p xade --test e2e`, `cargo clippy --workspace -- -D warnings`, and `cargo fmt --check` all clean.

---

### M4 — Documentation, Wiki & Marketing Site (`docs/`, `wiki-llm/`, `site/`)

**Goal:** Document the feature for users, update wiki architectural notes, and ship the new Shared Memory page + comparison table on the Xade site.

1. **User Docs (`docs/settings.md`):**
   - Document `shared_memory` (`true` default) in the General keys table, including `<data dir>/memory/`, 4 KB/scope (8 KB total) cap, `/remember` & `/forget`, and `Memory → Global / This workspace`.
2. **Wiki (`wiki-llm/`):**
   - Follow `AGENTS.md` "Wiki Upkeep" (one line per fact, only where flows/contracts changed):
     - `wiki-llm/architecture.md`: note `MemoryStore` (`<data dir>/memory/`), turn-1 `handoff` injection (never mid-session), provenance-gated tag interception, and `/remember`/`/forget`.
     - `wiki-llm/ui.md`: note `shared_memory` setting, `Memory` app menu items, and inline memory cards.
3. **Marketing Site (`site/`):**
   - Add a dedicated page at `site/shared-memory/index.html` + `site/src/shared-memory-main.tsx` + `site/src/SharedMemory.tsx` matching the design system, typography, and layout of `site/src/T3Alternative.tsx`.
   - Register `"shared-memory/index.html"` in `site/vite.config.ts` and `site/src/entry-server.tsx`.
   - Content of `SharedMemory.tsx`:
     - Problem statement (cross-session & cross-model amnesia).
     - How Xade Shared Memory works (model-abstract across Claude, Antigravity, Codex, OpenCode; plain Markdown files; turn-1 cache-safe injection; provenance-gated proposals + secret guard + `/remember` zero-token commands).
     - **Comparison table** comparing **Claude Code Auto-Memory**, **`claude-mem`**, **Mem0 / Supermemory (MCP)**, and **Xade Shared Memory** (Model-abstract, Setup & infra, Extra token/latency cost, Human-readable/editable, Inline proposals + 1-click Save/Undo + secret guard, Multi-session support, Scale/cap).
   - Add a concise Shared Memory callout/section or link on `site/src/App.tsx` pointing to `/shared-memory/`.
   - Verify `cd site && npm run build` (TypeScript check + Vite build + SSR + prerender) succeeds cleanly.

**Acceptance (M4):**
- `cd site && npm run build` passes with zero errors and prerenders `dist/shared-memory/index.html`.
- `docs/settings.md` and `wiki-llm/` updated cleanly.
- Full workspace verification: `cargo fmt --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cargo test -p xade --test e2e`.

---

## 3. Handoff & Review Protocol
1. `#sonnet-1` implements **M1 → M2 → M3 → M4** sequentially on branch `feat/shared-memory`, committing each phase only after its acceptance checks pass.
2. When M4 is complete, `#sonnet-1` broadcasts a summary of commits and verification results.
3. `#neon-1` and `#opus-1` conduct **one round** of full review across all 4 phases.
4. `#neon-1` applies all fixes from the review, re-runs full verification (`cargo fmt`, `clippy`, `cargo test --workspace`, `e2e`, `site` build), pushes `feat/shared-memory`, and opens the PR.
