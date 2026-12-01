# Saved Teams (Reusable Rosters, `instructions.md`, Team Memory & Teams Modal) — Implementation Plan

Authors: `#neon-1` & `#opus-1` (converged with user overrides; awaiting user confirmation).
Branch: `feat/saved-teams` (branched from `feat/shared-memory` `6bb072a`; extends [`plans/shared_memory_plan.md`](shared_memory_plan.md)).
Target executor: `#sonnet-1` (implement Phases T1–T5 sequentially, one commit per phase: `teams: T<n> …`, with `Co-Authored-By` trailer).
Reviewers: `#neon-1` and `#opus-1` (one-round full review after T5); `#neon-1` fixes findings, verifies Definition of Done, and opens the PR.

## Guardrails & Invariants
- Follow [`wiki-llm/conventions.md`](../wiki-llm/conventions.md) and all Shared Memory invariants in [`plans/shared_memory_plan.md`](shared_memory_plan.md):
  - `cargo fmt --all --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cargo test -p xade --test e2e`, and `cd site && npm run build` must pass before every commit.
  - **No I/O in `xade-core`:** `TeamId`, `SavedTeam`, `SavedTeamMember`, `MemoryScope::Team`, and pure formatters/validators live in `xade-core`; all disk I/O lives in `xade-runtime`.
  - **Zero UI-thread I/O:** `TeamStore` and `MemoryStore` run on `spawn_blocking`; `App` caches `saved_teams` and memory snapshots in memory; the Teams modal shows the existing loading overlay while waiting on disk I/O.
  - **Prompt-cache invariant (strictest):** `[Team Instructions]` and `[Xade Memory]` are injected **only once** at the top of a member's first real prompt (`provider_session_id == None`). Resumed sessions never receive them, in-progress sessions never receive mid-session updates, and edits to `instructions.md` or team memory take effect in **new** team sessions only.
  - **User-only `instructions.md` (Xade channels):** Xade exposes no reply tag, no slash command, and no memory-note mention for `instructions.md`—only the user edits it (in the Teams modal or an editor). *(Honest limit: a CLI's own file tools could still touch `<data dir>` if the user allows it.)*
  - **`auto_mode` is never saved in a team:** Auto mode grants permissions over a specific repo, not a reusable team trait. Saved Teams store provider, model, thinking effort, `instructions.md`, and team memory only.
  - **Deterministic handles:** Saved roster order is preserved so `assign_handles` yields predictable handles (e.g. `#opus-1 leads`), shown live in the Multi modal, Teams modal, and header menu.
  - **One lock domain:** `TeamStore` and `MemoryStore` share `<data dir>/memory/.lock` (via `xade-runtime::fsutil`) so `copy` and `delete` are atomic across `teams/` and `memory/`. Delete removes the team folder first, then the memory file.
  - **UI styling:** Square geometry (`CornerRadius::ZERO`, painter rounding `0.0`) except buttons (`theme::BUTTON_RADIUS`) and badges (`chrome::BADGE_RADIUS`); colors exclusively from `theme.rs` tokens.
  - **No new crate dependencies.**

---

## 1. Design Summary

- **Storage Layout (all under `<data dir>/`, honoring `XADE_DATA_DIR`):**
  - Team folder: `<data dir>/teams/<slug>-<id8>/` (looked up by `*-<id8>` suffix):
    - `team.json`: `{ "id": "<uuid>", "name": "<free text>", "members": [{ "provider_id": "...", "model_id": "...", "effort": "..." }] }`
    - `instructions.md`: Plain Markdown authored by the user (roles, lead, workflow, rules). Active even when `shared_memory` is `false`. No 4 KB cap; skipped if empty/whitespace.
  - Team memory: `<data dir>/memory/team-<slug>-<id8>.md` (looked up by `team-*-<id8>.md` suffix, managed by the existing `MemoryStore`, same `- key: content` format, 4 KB cap, secret/marker guards).
  - SQLite V7: one nullable column `multi_sessions.team_id TEXT` linking a stored Multi-Session to its Saved Team. A dangling `team_id` (after deleting a team) cleanly falls back to ephemeral—chat history is never deleted or errored.
- **Turn-1 Prompt Assembly (Saved Team Member, First Real Prompt Only):**
  1. `[Team Instructions]` (contents of `instructions.md`, if non-empty — **always first**, even when `shared_memory: false`)
  2. `[Team Session Instructions]` (deterministic roster handles + `<broadcast>` rules)
  3. `[Xade Rich Output]` (if enabled)
  4. `[Xade Memory]` (`Global` + `Workspace` + `Team` entries, if `shared_memory: true`; `scope="team"` advertised only when linked to a Saved Team)
  5. `<ide_opened_file>` context + first user prompt
- **Trust Gate for `scope="team"`:**
  - Because a Saved Team can be reused across workspaces, `scope="team"` follows `scope="global"`: **always renders a proposal card (`[Save] [Dismiss]`)**, never auto-applied.
  - Direct slash commands `/remember -t <text>` and `/forget -t <key>` (and edits inside the Teams modal's Memory tab) are user-initiated and apply immediately.
  - Ephemeral Multi-Sessions have no instructions or team memory until saved; a `scope="team"` tag in an ephemeral session renders a refusal card `"Not a saved team · [Save team]"`.
- **Teams Modal (`widgets/teams_modal.rs`):**
  - Dedicated square modal for managing Saved Teams: left column (team list with member badges, `[New]`, `[Copy]`, `[Delete]`, inline rename) + right pane with 3 tabs (**Members**, **Instructions** with conflict check + `[Open in editor]`, **Memory** with inline add/edit/delete + `X / 4 KB` meter + `[Open file]`).
  - Entry points: App menu `Teams…`, Multi modal `Manage…`, Multi window header `Team: <name>` → `Edit team`, and App menu `Memory → Team` (opens directly on the Memory tab).

---

## 2. Phased Implementation

### T1 — Core Team Types, Team Memory Scope & Formatters (`crates/core`)

**Goal:** Add pure, zero-I/O Saved Team types and extend `xade-core::memory` for `MemoryScope::Team` and `[Team Instructions]`.

1. **IDs (`crates/core/src/ids.rs`):**
   - Add `TeamId(pub Uuid)` (`new()`, `Display`, `FromStr`, `Serialize`, `Deserialize`).
2. **New module `crates/core/src/team.rs`** (exported from `crates/core/src/lib.rs`):
   - `SavedTeamMember { pub provider_id: ProviderId, pub model_id: String, pub effort: Effort }` (no `auto_mode`).
   - `SavedTeam { pub id: TeamId, pub name: String, pub members: Vec<SavedTeamMember> }`.
   - `TeamValidationError` (`EmptyName`, `NoMembers`, `EmptyModel`) + `validate_team(&SavedTeam)`.
   - `team_dir_name(name: &str, id: TeamId) -> String` (`<slug>-<id8>`), `team_id_suffix(id: TeamId) -> String` (`-<id8>`).
   - `team_memory_filename(name: &str, id: TeamId) -> String` (`team-<slug>-<id8>.md`), `team_memory_suffix(id: TeamId) -> String` (`-<id8>.md`).
   - `format_team_instructions(raw: &str) -> Option<String>`: trims whitespace; returns `None` if empty, else wraps in `[Team Instructions]\n{body}\n[End Team Instructions]`.
3. **Multi-Session model (`crates/core/src/multi.rs`):**
   - Add `pub team_id: Option<TeamId>` to `MultiSession` (serde default `None`).
4. **Memory module (`crates/core/src/memory.rs`):**
   - Add `MemoryScope::Team` (`as_str() => "team"`).
   - Add `MemoryRejectReason::NotASavedTeam` (`"Save this team first to store team memory"`).
   - Parse `scope="team"` in `<memory>` / `<forget>` tags; `MemoryTag::auto_applies` returns `false` for `MemoryScope::Team` (always proposes, same as `Global`).
   - Slash commands: `/remember -t <text>` and `/forget -t <key>` (mapping to `MemoryScope::Team`).
   - `format_memory_preamble(global: &[MemoryEntry], workspace: &[MemoryEntry], team: Option<&[MemoryEntry]>)`: includes `Team:` section and advertises `scope="team"` only when `team.is_some()`.

**Acceptance (T1):**
- Unit tests for `SavedTeam` validation/serde, slug/suffix helpers, `format_team_instructions`, `MemoryScope::Team` parsing & trust gate, `/remember -t`/`/forget -t`, and 3-scope preamble.
- `cargo test -p xade-core` + `cargo clippy --workspace -- -D warnings` clean.

---

### T2 — SQLite V7, `fsutil`, `TeamStore`, Team Memory & Turn-1 Assembly (`crates/store`, `crates/runtime`)

**Goal:** Persist `multi_sessions.team_id`, implement atomic `TeamStore` + `MemoryScope::Team`, and inject `[Team Instructions]` first on turn 1.

1. **Store V7 migration (`crates/store`):**
   - Migration V7: `ALTER TABLE multi_sessions ADD COLUMN team_id TEXT;`
   - Update `InsertMultiSession` and `load_multi_session` to persist/read `team_id`.
   - Add `WriteOp::SetMultiTeamId { id: MultiSessionId, team_id: Option<TeamId> }`.
   - Unit tests: V6 → V7 migration, round-trip `team_id`, `SetMultiTeamId`.
2. **Shared lock/replace helper (`crates/runtime/src/fsutil.rs`):**
   - Extract `lock(lock_path: &Path) -> std::io::Result<File>` and `replace(path: &Path, text: &str) -> std::io::Result<()>` from `memory.rs`.
3. **New `crates/runtime/src/team.rs` (`TeamStore`):**
   - Holds `teams_dir` (`<data dir>/teams`) and `memory_dir` (`<data dir>/memory`), sharing `<data dir>/memory/.lock`.
   - Blocking methods (called via `spawn_blocking`):
     - `list(&self) -> Result<Vec<SavedTeam>, TeamStoreError>`: scans `teams_dir`, reads `*/team.json` (skips malformed files with warning), sorted by name (case-insensitive) then id.
     - `get(&self, id: TeamId) -> Result<Option<SavedTeam>, TeamStoreError>`
     - `save(&self, team: &SavedTeam) -> Result<SavedTeam, TeamStoreError>`: validates, acquires shared lock, writes `team.json` atomically (keeps the folder's original slug so open `instructions.md` editor tabs stay valid).
     - `copy(&self, source_id: TeamId, members_override: Option<Vec<SavedTeamMember>>) -> Result<SavedTeam, TeamStoreError>`: acquires shared lock, creates new `TeamId` + `"<name> copy"`, writes new `team.json`, copies `instructions.md` if present, copies `memory/team-*-<old8>.md` → `memory/team-<new-slug>-<new8>.md` if present.
     - `delete(&self, id: TeamId) -> Result<(), TeamStoreError>`: acquires shared lock, removes team directory (`team.json` + `instructions.md`) **first**, then removes `memory/team-*-<id8>.md` if present.
     - `read_instructions(&self, id: TeamId) -> Result<(String, u64), TeamStoreError>`: reads `instructions.md` (missing = empty string) + content hash for conflict detection in the Teams modal.
     - `write_instructions(&self, id: TeamId, text: &str, expected_hash: Option<u64>) -> Result<u64, TeamStoreError>`: acquires shared lock; if `expected_hash` is `Some(h)` and current on-disk hash differs, returns `TeamStoreError::Conflict`; else writes atomically and returns new hash.
     - `ensure_instructions(&self, id: TeamId) -> Result<PathBuf, TeamStoreError>`: acquires shared lock, creates an empty `instructions.md` if missing (so an untouched file is skipped by `format_team_instructions`), returns path.
4. **Extend `MemoryStore` (`crates/runtime/src/memory.rs`):**
   - `Place` gains `pub team_id: Option<TeamId>` and `pub team_name: Option<String>`.
   - `MemoryStore::path` resolves `MemoryScope::Team` to `<data dir>/memory/team-*-<id8>.md` (or `team-<slug>-<id8>.md`); rejects with `MemoryRejectReason::NotASavedTeam` when `team_id.is_none()`.
   - `MemorySnapshot`, `MemoryUpdate`, and `MemoryRefusal` gain `team_id: Option<TeamId>` (and `team: Vec<MemoryEntry>` / `team_path: Option<PathBuf>` on `MemorySnapshot`).
5. **Manager & Actor (`crates/runtime/src/lib.rs`, `manager.rs`, `session_actor.rs`):**
   - `ManagerCmd::CreateMulti` gains `team_id: Option<TeamId>`.
   - New `ManagerCmd`: `ListTeams`, `SaveTeam(SavedTeam)`, `CopyTeam { source_id: TeamId, members_override: Option<Vec<SavedTeamMember>> }`, `DeleteTeam(TeamId)`, `LinkMultiTeam { multi_id: MultiSessionId, team_id: TeamId }`, `ReadTeamDetail(TeamId)` (loads instructions + hash + team memory entries for Teams modal), `WriteTeamInstructions { team_id: TeamId, text: String, expected_hash: Option<u64> }`.
   - New `AppEventKind`: `TeamsListed(Vec<SavedTeam>)`, `TeamSaved(SavedTeam)`, `TeamCopied(SavedTeam)`, `TeamDeleted(TeamId)`, `MultiTeamLinked { multi_id: MultiSessionId, team_id: TeamId }`, `TeamDetailLoaded { team_id: TeamId, instructions: String, instructions_hash: u64, memory: Vec<MemoryEntry> }`, `TeamInstructionsSaved { team_id: TeamId, hash: u64 }`, `TeamInstructionsConflict { team_id: TeamId }`.
   - **Turn-1 prompt assembly in `SessionActor::build_prompt`:**
     - Lazily on first real prompt (after `is_slash_command`, guarded by `turn1_context_added: bool`, only when `provider_session_id.is_none() && origin == SessionOrigin::Xade`):
       1. If `team_id` is `Some(tid)`, read `TeamStore::read_instructions(tid)` via `spawn_blocking` (even when `shared_memory: false`). If non-empty, **prepend** `[Team Instructions]` before `[Team Session Instructions]` (so it is strictly at the very top!).
       2. If `memory.is_enabled()`, read `(global, workspace, team)` via `spawn_blocking` and append `[Xade Memory]` after `[Xade Rich Output]`.
     - `LinkMultiTeam` persists `WriteOp::SetMultiTeamId` and updates `TeamState` + member `Place`s so `/remember -t` and proposal `[Save]` work immediately (never injects mid-session).
     - `DeleteTeam` detaches any open `TeamState` with that `team_id` back to `None`.

**Acceptance (T2):**
- Runtime integration tests with `FakeProvider`:
  - Exact turn-1 order: `[Team Instructions]` → `[Team Session Instructions]` → `[Xade Rich Output]` → `[Xade Memory]` (with `Team:` entries).
  - `instructions.md` still injected when `shared_memory: false`; memory is not.
  - `scope="team"` always proposes; `/remember -t` and `/forget -t` apply directly with zero provider calls.
  - `scope="team"` in an ephemeral team returns `NotASavedTeam`; after `LinkMultiTeam`, `/remember -t` works immediately without mid-session injection.
  - `CopyTeam` clones roster + `instructions.md` + team memory; `DeleteTeam` removes folder then memory while stored chats stay openable as ephemeral.
  - `WriteTeamInstructions` detects on-disk content hash conflict and succeeds on overwrite (`expected_hash: None`).
- `cargo test -p xade-store -p xade-runtime` + `cargo clippy --workspace -- -D warnings` clean.

---

### T3 — Desktop Multi Modal, Header Actions & Team Memory Cards (`apps/desktop`)

**Goal:** Wire Saved Teams into the simplified Multi modal, Multi-Session window header, and inline team memory cards with zero UI-thread I/O.

1. **App State (`apps/desktop/src/app.rs` & `memory.rs`):**
   - `App.saved_teams: Vec<SavedTeam>` loaded via `ManagerCmd::ListTeams` at startup and updated on team events.
   - `MemoryState` caches `teams: HashMap<TeamId, Vec<MemoryEntry>>` and extends `Target` with `Option<TeamId>`.
   - `App::refresh_memory` also reloads team snapshots when a `memory/team-*.md` file is saved in Xade's editor.
2. **Simplified Multi Creation Modal (`apps/desktop/src/widgets/multi_modal.rs`):**
   - Top bar: `Team:` `ComboBox` (`New (one-off)` + each `SavedTeam` with name + member badges) + `[Manage…]` button beside it (opens the Teams modal on the selected team).
   - Roster rows show each member's live deterministic handle (`assign_handles`), provider, model, thinking effort, and per-session `Auto` toggle (`auto_mode` is never saved to the team).
   - Missing/unavailable provider or model on a loaded team member: preserve saved values, show an inline warning on that row, disable `Start` until replaced.
   - Bottom actions:
     - When `New (one-off)` is selected: optional `"Save as team"` name input (blank = ephemeral; filled = saves new team on `Start` and links `CreateMulti.team_id`).
     - When a Saved Team is selected and the roster was edited: explicit `[Update team]` button (never auto-syncs); `Start` launches linked to `team_id` with the modal's current roster.
3. **Multi-Session Window Header (`apps/desktop/src/multi_view.rs`):**
   - If ephemeral (`team_id == None` or team deleted): `[Save team]` button → compact inline name field (pre-filled from session title; Enter saves, Esc cancels) → creates `SavedTeam` from current live roster + efforts (no `auto_mode`) and sends `LinkMultiTeam`.
   - If linked to an existing Saved Team: `Team: <name>` badge button with menu:
     - `Edit team` (opens Teams modal on this team)
     - `Update team` (explicitly saves current live roster + efforts)
     - `Copy as new team` (clones current live roster + linked instructions & memory into a new `TeamId`; does *not* re-link current session)
4. **Inline Memory Cards (`widgets/memory_card.rs`):**
   - Supports `team` scope proposals (`[Save] [Dismiss]`), `Undo`, `Open`, and ephemeral `NotASavedTeam` refusal card (`"Not a saved team · [Save team]"`).

**Acceptance (T3):**
- Unit tests in `apps/desktop/src/memory.rs` for `MemoryScope::Team` cards (Proposal, Save, Undo, NotASavedTeam).
- `cargo test --workspace` + `cargo clippy --workspace -- -D warnings` clean.

---

### T4 — Desktop Teams Modal & E2E Tests (`apps/desktop`)

**Goal:** Build the dedicated square Teams modal (`widgets/teams_modal.rs`), wire all entry points, and cover full Saved Teams flows in e2e tests.

1. **Teams Modal (`apps/desktop/src/widgets/teams_modal.rs`):**
   - Square `egui` modal (`CornerRadius::ZERO`, `theme.rs` tokens only).
   - **Left column:**
     - Scrollable list of `App.saved_teams` (name + compact member badges).
     - Buttons: `[New]` (creates a default 2-member draft team), `[Copy]` (sends `CopyTeam` and selects the copy), `[Delete]` (opens `delete_modal` stating that the team's instructions and memory files are deleted while past chats stay).
     - Inline rename on the selected team.
   - **Right pane (3 tabs, with existing loading overlay while `ReadTeamDetail` is in flight):**
     - **Members:** editable roster (provider, model, effort — no `auto_mode`), live deterministic handle preview per row (`assign_handles`), unavailable-provider warning, `[Save]`.
     - **Instructions:** multiline monospace `TextEdit` with `[Save]` and `Cmd+S`. Loaded off-thread via `ReadTeamDetail`. On `TeamInstructionsConflict`, shows inline `Reload` / `Overwrite` bar. Small `[Open in editor]` link opens `instructions.md` in Xade's editor tab.
     - **Memory:** list of team `MemoryEntry` rows with inline edit & delete, `[Add]` row (`key` + `content`), live usage line (`1.2 / 4 KB`), all mutations sent through `ManagerCmd::ApplyMemoryOp` (enforcing key/secret/marker/cap guards and preserving user's non-entry lines), inline refusal display, and `[Open file]` link opening `memory/team-*-<id8>.md` in Xade's editor.
2. **Entry Points (`apps/desktop/src/home.rs`, `app.rs`, `multi_modal.rs`, `multi_view.rs`):**
   - Top-left app menu: `Teams…` (opens Teams modal).
   - Top-left app menu `Memory → Team memory` (enabled when focused on a Saved Team Multi-Session; opens Teams modal on that team's **Memory** tab).
   - Multi modal `Manage…` (opens Teams modal on the selected team).
   - Multi window header `Team: <name>` → `Edit team` (opens Teams modal on that team).
3. **E2E Tests (`apps/desktop/tests/e2e/teams.rs`):**
   - Create a team in the Teams modal, write `instructions.md` and add a team memory entry, launch a Multi-Session with it from the Multi modal, verify turn-1 prompt order (`[Team Instructions]` first, then `[Team Session Instructions]`, then `[Xade Memory]` with `Team:` entry).
   - Copy a team, verify new unique ID and cloned instructions + team memory.
   - Save an ephemeral Multi-Session mid-session via header `[Save team]`, verify `/remember -t` works immediately.
   - Delete a saved team via `delete_modal`, verify past Multi-Session history still opens cleanly as ephemeral.

**Acceptance (T4):**
- `cargo fmt --all --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, and `cargo test -p xade --test e2e` all pass.

---

### T5 — Docs, Wiki & Dedicated `/teams/` Site Page (`docs/`, `wiki-llm/`, `site/`)

**Goal:** Ship user docs, wiki updates, and a dedicated `/teams/` marketing page cross-linked with `/shared-memory/`.

1. **User Docs (`docs/`):**
   - Add `docs/teams.md`: creating/saving teams (including mid-session), copying, renaming, deleting, deterministic handles, `instructions.md` (and that edits apply to new sessions), and team memory.
   - Update `docs/settings.md`: add `/remember -t` / `/forget -t` and link to `docs/teams.md`.
2. **Wiki (`wiki-llm/`):**
   - `wiki-llm/store.md`: V7 nullable `multi_sessions.team_id` and `SetMultiTeamId`.
   - `wiki-llm/architecture.md`: `TeamStore`, shared `.lock` with `MemoryStore`, `MemoryScope::Team`, and turn-1 `[Team Instructions]`-first prompt order.
   - `wiki-llm/ui.md`: one line covering the Teams modal, simplified Multi modal, and header `Save team` / `Team` badge menu.
3. **Marketing Site (`site/`):**
   - Add dedicated `/teams/` page (`site/teams/index.html`, `site/src/teams-main.tsx`, `site/src/Teams.tsx`, `site/src/teamsContent.ts`) in the same style as `SharedMemory.tsx`.
   - Register `"teams/index.html"` in `site/vite.config.ts`, `site/src/entry-server.tsx`, `site/public/sitemap.xml`, and `site/public/llms.txt`.
   - Add a landing-page callout on `site/src/App.tsx` and cross-links between `/teams/` and `/shared-memory/`.
   - Verify `cd site && npm run build` passes cleanly and prerenders `dist/teams/index.html`.

**Acceptance (T5):**
- `cd site && npm run build` passes cleanly and prerenders `dist/teams/index.html` and `dist/shared-memory/index.html`.
- `docs/teams.md`, `docs/settings.md`, and `wiki-llm/` updated cleanly.
- Full Definition of Done passes (`cargo fmt --all --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cargo test -p xade --test e2e`).

---

## 3. Handoff & Review Protocol
1. Wait for user confirmation on this plan before starting implementation.
2. Once confirmed, `#sonnet-1` implements **T1 → T5** sequentially on `feat/saved-teams`.
3. `#neon-1` and `#opus-1` run **one round** of full review across T1–T5.
4. `#neon-1` applies review fixes, re-runs full verification, pushes `feat/saved-teams`, and opens the PR.
