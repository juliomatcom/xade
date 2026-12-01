# Saved Teams (Reusable Rosters, `instructions.md` & Team Memory) — Implementation Plan

Authors: `#neon-1` & `#opus-1` (converged in 2 rounds; awaiting user confirmation).
Branch: `feat/saved-teams` (branched from `feat/shared-memory` `6bb072a`; extends [`plans/shared_memory_plan.md`](shared_memory_plan.md)).
Target executor: `#sonnet-1` (implement Phases T1–T4 sequentially, one commit per phase: `teams: T<n> …`, with `Co-Authored-By` trailer).
Reviewers: `#neon-1` and `#opus-1` (one-round full review after T4); `#neon-1` fixes findings, verifies Definition of Done, and opens the PR.

## Guardrails & Invariants
- Follow [`wiki-llm/conventions.md`](../wiki-llm/conventions.md) and all Shared Memory invariants in [`plans/shared_memory_plan.md`](shared_memory_plan.md):
  - `cargo fmt --all --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cargo test -p xade --test e2e`, and `cd site && npm run build` must pass before every commit.
  - **No I/O in `xade-core`:** `TeamId`, `SavedTeam`, `SavedTeamMember`, `MemoryScope::Team`, and pure formatters/validators live in `xade-core`; all disk I/O lives in `xade-runtime`.
  - **Zero UI-thread I/O:** `TeamStore` and `MemoryStore` run on `spawn_blocking`; `App` caches `saved_teams` and memory snapshots in memory.
  - **Prompt-cache invariant (strictest):** `[Team Instructions]` and `[Xade Memory]` are injected **only once** on a member's first real prompt (`provider_session_id == None`). Resumed sessions never receive them, and in-progress sessions never receive mid-session updates.
  - **User-only `instructions.md`:** Models can **never** write or modify a team's `instructions.md` (no tag, no slash command); only the user edits it in Xade's editor or `$EDITOR`.
  - **`auto_mode` is never saved in a team:** Auto mode grants permissions over a specific repo, not a reusable team trait. Saved Teams store provider, model, thinking effort, `instructions.md`, and team memory only.
  - **One lock domain:** `TeamStore` and `MemoryStore` share `<data dir>/memory/.lock` (via `xade-runtime::fsutil`) so `copy` and `delete` are atomic across `teams/` and `memory/`. Delete removes the team folder first, then the memory file.
  - **No new crate dependencies.**

---

## 1. Design Summary

- **Storage Layout (all under `<data dir>/`, honoring `XADE_DATA_DIR`):**
  - Team roster & instructions: `<data dir>/teams/<slug>-<id8>/` (looked up by `*-<id8>` suffix):
    - `team.json`: `{ "id": "<uuid>", "name": "<free text>", "members": [{ "provider_id": "...", "model_id": "...", "effort": "..." }] }`
    - `instructions.md`: Plain Markdown authored only by the user (roles, lead, workflow, constraints). Active even when `shared_memory` is `false`. No 4 KB cap; skipped if empty/whitespace.
  - Team memory: `<data dir>/memory/team-<slug>-<id8>.md` (looked up by `team-*-<id8>.md` suffix, managed by the existing `MemoryStore`, same `- key: content` format, 4 KB cap, secret/marker guards).
  - SQLite V7: one nullable column `multi_sessions.team_id TEXT` linking a stored Multi-Session to its Saved Team. A dangling `team_id` (after deleting a team) cleanly falls back to ephemeral—chat history is never deleted or errored.
- **Turn-1 Prompt Assembly (Saved Team Member, First Real Prompt Only):**
  1. `[Team Session Instructions]` (roster handles + `<broadcast>` rules)
  2. `[Team Instructions]` (contents of `instructions.md`, if non-empty — always on regardless of `shared_memory`)
  3. `[Xade Rich Output]` (if enabled)
  4. `[Xade Memory]` (`Global` + `Workspace` + `Team` entries, if `shared_memory: true`; `scope="team"` advertised only when linked to a Saved Team)
  5. `<ide_opened_file>` context + first user prompt
- **Trust Gate for `scope="team"`:**
  - Because a Saved Team can be reused across workspaces, `scope="team"` follows `scope="global"`: **always renders a proposal card (`[Save] [Dismiss]`)**, never auto-applied.
  - Direct slash commands `/remember -t <text>` and `/forget -t <key>` apply immediately with zero tokens (same as `-g`).
  - Ephemeral Multi-Sessions have no team memory until saved; a `scope="team"` tag in an ephemeral session renders a refusal card `"Not a saved team · [Save team]"`.
- **Copy, Update, Rename & Delete:**
  - **Copy:** generates a new `TeamId`, names it `"<name> copy"`, clones `members`, `instructions.md` (if present), and `memory/team-*-<id8>.md` (if present). From a live Multi-Session header, Copy uses the current live roster/efforts and does *not* re-link the current session.
  - **Update / Rename:** always explicit (never auto-synced from a live session). Renaming updates `name` in `team.json` and updates the directory/file slug lazily on write; lookup stays by `-<id8>`.
  - **Delete:** uses `delete_modal`, clearly stating that the team's instructions and memory files are deleted while past chats stay. Removes the team folder first, then `memory/team-*-<id8>.md`.

---

## 2. Phased Implementation

### T1 — Core Team Types, Team Memory Scope & Formatters (`crates/core`)

**Goal:** Add pure, zero-I/O Saved Team types and extend `xade-core::memory` for `MemoryScope::Team` and `[Team Instructions]`.

1. **IDs (`crates/core/src/ids.rs`):**
   - Add `TeamId(pub Uuid)` (with `new()`, `Display`, `FromStr`, `Serialize`, `Deserialize`, matching `MultiSessionId`/`WorkspaceId`).
2. **New module `crates/core/src/team.rs`** (exported from `crates/core/src/lib.rs`):
   - `SavedTeamMember { pub provider_id: ProviderId, pub model_id: String, pub effort: Effort }` (no `auto_mode`).
   - `SavedTeam { pub id: TeamId, pub name: String, pub members: Vec<SavedTeamMember> }`.
   - `TeamValidationError` (`EmptyName`, `NoMembers`, `EmptyModel`).
   - `validate_team(team: &SavedTeam) -> Result<(), TeamValidationError>`.
   - `team_dir_name(name: &str, id: TeamId) -> String` (`<slug>-<id8>`), `team_id_suffix(id: TeamId) -> String` (`-<id8>`).
   - `team_memory_filename(name: &str, id: TeamId) -> String` (`team-<slug>-<id8>.md`), `team_memory_suffix(id: TeamId) -> String` (`-<id8>.md` with `team-` prefix).
   - `format_team_instructions(raw: &str) -> Option<String>`: trims whitespace; returns `None` if empty, else wraps in `[Team Instructions]\n{body}\n[End Team Instructions]`.
3. **Multi-Session model (`crates/core/src/multi.rs`):**
   - Add `pub team_id: Option<TeamId>` to `MultiSession` (serde default `None`).
4. **Memory module (`crates/core/src/memory.rs`):**
   - Add `MemoryScope::Team` (`as_str() => "team"`).
   - Add `MemoryRejectReason::NotASavedTeam` (`"Save this team first to store team memory"`).
   - Parse `scope="team"` in `<memory>` / `<forget>` tags.
   - `MemoryTag::auto_applies`: `MemoryScope::Team` returns `false` (always proposes, same as `Global`).
   - Slash commands: support `/remember -t <text>` and `/forget -t <key>` (mapping to `MemoryScope::Team`).
   - `format_memory_preamble(global: &[MemoryEntry], workspace: &[MemoryEntry], team: Option<&[MemoryEntry]>)`:
     - When `team` is `Some(entries)`, include a `Team:` section (when non-empty) and advertise `scope="team"` in the protocol note.
     - When `team` is `None` (single session or ephemeral Multi-Session), keep the existing 2-scope wording.

**Acceptance (T1):**
- Unit tests for `SavedTeam` validation/serde, slug/suffix helpers, `format_team_instructions`, `MemoryScope::Team` tag parsing, always-propose trust gate, `/remember -t` / `/forget -t`, and 3-scope preamble formatting.
- `cargo test -p xade-core` + `cargo clippy --workspace -- -D warnings` clean.

---

### T2 — SQLite V7, `fsutil`, `TeamStore`, Team Memory & Turn-1 Instructions (`crates/store`, `crates/runtime`)

**Goal:** Persist `multi_sessions.team_id`, implement atomic `TeamStore` + `MemoryScope::Team`, and inject `[Team Instructions]` + `Team:` memory on turn 1.

1. **Store V7 migration (`crates/store`):**
   - Migration V7: `ALTER TABLE multi_sessions ADD COLUMN team_id TEXT;`
   - Update `InsertMultiSession`, `load_multi_session`, `list_sessions`/cards (if needed) to read/write `team_id`.
   - Add `WriteOp::SetMultiTeamId { id: MultiSessionId, team_id: Option<TeamId> }`.
   - Store unit tests: V6 → V7 upgrade, round-trip `team_id` (`None` and `Some`), `SetMultiTeamId`.
2. **Shared lock/replace helper (`crates/runtime/src/fsutil.rs`):**
   - Extract `lock(lock_path: &Path) -> std::io::Result<File>` and `replace(path: &Path, text: &str) -> std::io::Result<()>` from `crates/runtime/src/memory.rs`.
3. **New `crates/runtime/src/team.rs` (`TeamStore`):**
   - Holds `teams_dir: PathBuf` (`<data dir>/teams`), `memory_dir: PathBuf` (`<data dir>/memory`), sharing `<data dir>/memory/.lock`.
   - Blocking methods (called via `spawn_blocking`):
     - `list(&self) -> Result<Vec<SavedTeam>, TeamStoreError>`: scans `teams_dir`, reads `*/team.json` (skips malformed entries with a warning, never fatal), sorted by name (case-insensitive) then id.
     - `get(&self, id: TeamId) -> Result<Option<SavedTeam>, TeamStoreError>`
     - `save(&self, team: &SavedTeam) -> Result<SavedTeam, TeamStoreError>`: validates, acquires shared lock, writes `team.json` atomically (renaming dir lazily if slug changed).
     - `copy(&self, source_id: TeamId, members_override: Option<Vec<SavedTeamMember>>) -> Result<SavedTeam, TeamStoreError>`: acquires shared lock, reads source team, creates new `TeamId` + `"<name> copy"`, writes new `team.json`, copies `instructions.md` if present, copies `memory/team-*-<old8>.md` → `memory/team-<new-slug>-<new8>.md` if present.
     - `delete(&self, id: TeamId) -> Result<(), TeamStoreError>`: acquires shared lock, removes team directory (`team.json` + `instructions.md`) **first**, then removes `memory/team-*-<id8>.md` if present.
     - `read_instructions(&self, id: TeamId) -> Result<String, TeamStoreError>`: reads `instructions.md` (missing = empty string).
     - `ensure_instructions(&self, id: TeamId) -> Result<PathBuf, TeamStoreError>`: acquires shared lock, creates `instructions.md` with `# Team instructions\n\n` if missing, returns path.
4. **Extend `MemoryStore` (`crates/runtime/src/memory.rs`):**
   - `Place` gains `pub team_id: Option<TeamId>` and `pub team_name: Option<String>`.
   - `MemoryStore::path` resolves `MemoryScope::Team` to `<data dir>/memory/team-*-<id8>.md` (or `team-<slug>-<id8>.md` if new); returns `MemoryStoreError::Rejected(MemoryRejectReason::NotASavedTeam)` when `team_id` is `None`.
   - `MemorySnapshot` gains `pub team_id: Option<TeamId>`, `pub team: Vec<MemoryEntry>`, `pub team_path: Option<PathBuf>`.
   - `MemoryUpdate` / `MemoryRefusal` gain `pub team_id: Option<TeamId>`.
5. **Manager & Actor (`crates/runtime/src/lib.rs`, `manager.rs`, `session_actor.rs`):**
   - `SessionManager` holds `teams_store: Option<TeamStore>` (derived from `<data dir>/teams` alongside `memory_dir`).
   - `ManagerCmd::CreateMulti` gains `team_id: Option<TeamId>`.
   - New `ManagerCmd`: `ListTeams`, `SaveTeam(SavedTeam)`, `CopyTeam { source_id: TeamId, members_override: Option<Vec<SavedTeamMember>> }`, `DeleteTeam(TeamId)`, `LinkMultiTeam { multi_id: MultiSessionId, team_id: TeamId }`.
   - New `AppEventKind`: `TeamsListed(Vec<SavedTeam>)`, `TeamSaved(SavedTeam)`, `TeamCopied(SavedTeam)`, `TeamDeleted(TeamId)`, `MultiTeamLinked { multi_id: MultiSessionId, team_id: TeamId }`.
   - **Turn-1 prompt assembly in `SessionActor::build_prompt`:**
     - Lazily on first real prompt (after `is_slash_command`, guarded by `turn1_context_added: bool`, only when `provider_session_id.is_none() && origin == SessionOrigin::Xade`):
       1. If `team_id` is `Some(tid)`, read `TeamStore::read_instructions(tid)` via `spawn_blocking` (regardless of `shared_memory`!). If non-empty, insert `[Team Instructions]` directly after `[Team Session Instructions]` (before `[Xade Rich Output]`).
       2. If `memory.is_enabled()`, read `(global, workspace, team)` via `spawn_blocking` and append `[Xade Memory]`.
     - `LinkMultiTeam` updates `WriteOp::SetMultiTeamId`, updates `TeamState` + member `Place`s so `/remember -t` and proposal `[Save]` work immediately (without injecting anything into already-running members).
     - `DeleteTeam` detaches any open `TeamState` with that `team_id` back to `None`.

**Acceptance (T2):**
- Runtime integration tests with `FakeProvider`:
  - Saved Team turn-1 prompt has exact order: `[Team Session Instructions]` → `[Team Instructions]` → `[Xade Rich Output]` → `[Xade Memory]` (with `Team:` entries).
  - `instructions.md` is still injected when `shared_memory` is `false`; memory is not.
  - `scope="team"` never auto-applies (always proposal); `/remember -t` and `/forget -t` apply directly with zero provider calls.
  - `scope="team"` in an ephemeral team returns `NotASavedTeam`; after `LinkMultiTeam`, `/remember -t` works immediately while already-running members receive no mid-session injection.
  - `CopyTeam` clones roster, `instructions.md`, and team memory under a new `TeamId`; `DeleteTeam` removes both folder and memory file while leaving stored Multi-Session history openable as ephemeral.
- `cargo test -p xade-store -p xade-runtime` + `cargo clippy --workspace -- -D warnings` clean.

---

### T3 — Desktop UI: Multi Modal, Header Actions, Menu & Team Memory Cards (`apps/desktop`)

**Goal:** Wire Saved Teams into the Multi creation modal, Multi-Session window header, app menu, and inline memory cards with zero UI-thread I/O.

1. **App State (`apps/desktop/src/app.rs` & `memory.rs`):**
   - `App.saved_teams: Vec<SavedTeam>` loaded at startup via `ManagerCmd::ListTeams` and updated on `TeamsListed` / `TeamSaved` / `TeamCopied` / `TeamDeleted`.
   - `MemoryState` caches `teams: HashMap<TeamId, Vec<MemoryEntry>>` and extends `Target` to include `Option<TeamId>` so `Team` cards track Applied / Proposal / Superseded / Dismissed / Undo independently per team.
   - `App::open_team_instructions(team_id)` calls `TeamStore::ensure_instructions(team_id)` on `spawn_blocking` and opens `instructions.md` in Xade's editor.
   - `App::open_memory(MemoryScope::Team, place)` opens `memory/team-*-<id8>.md` in Xade's editor; saving it triggers `refresh_memory` to reload snapshots for open team sessions.
2. **Multi Creation Modal (`apps/desktop/src/widgets/multi_modal.rs`):**
   - Top bar: `Team:` `ComboBox` (`New (one-off)` + each `SavedTeam` with name + compact member badges).
   - Right beside the dropdown when a Saved Team is selected: `[Instructions]`, `[Memory]`, `[Copy]`, `[Delete]`.
   - Editable `Team name` field when a Saved Team is selected; when name or roster differs from the saved team, show `[Update team]` (explicit save, never auto-sync).
   - When `New (one-off)` is selected: optional `"Save as team"` name input at the bottom (if non-empty, `Start` saves the new team first and links `CreateMulti.team_id`).
   - Missing/unavailable provider or model on a loaded team member: preserve saved values, display an inline warning on that row, and disable `Start` until replaced.
   - `[Delete]` opens `delete_modal` noting that the team's instructions and memory files are deleted while past chats stay.
   - `[Copy]` sends `ManagerCmd::CopyTeam` and selects the new copy once `TeamCopied` arrives.
3. **Multi-Session Window Header (`apps/desktop/src/multi_view.rs`):**
   - If ephemeral (`team_id == None` or team was deleted): `[Save team]` button → compact inline name field (pre-filled from session title; Enter saves, Esc cancels) → creates `SavedTeam` from current live roster + efforts (no `auto_mode`) and sends `LinkMultiTeam`.
   - If linked to an existing Saved Team: `Team: <name>` badge button with dropdown menu:
     - `Team instructions` (opens `instructions.md` in editor)
     - `Team memory` (opens `memory/team-*-<id8>.md` in editor)
     - `Update team` (explicitly saves current live roster + efforts)
     - `Rename` (inline rename)
     - `Copy as new team` (clones current live roster + linked instructions & memory into a new `TeamId`; does *not* re-link current session)
4. **App Menu (`apps/desktop/src/home.rs`) & Memory Cards (`widgets/memory_card.rs`):**
   - `Memory` submenu adds `Team memory` (enabled when the focused window is a Saved Team Multi-Session).
   - Ephemeral `NotASavedTeam` refusal card shows `"Not a saved team"` + `[Save team]` button (opens/focuses the header's inline save-team field).

**Acceptance (T3):**
- Unit tests in `apps/desktop/src/memory.rs` for `MemoryScope::Team` cards (Proposal, Save, Undo, NotASavedTeam).
- E2E tests (`apps/desktop/tests/e2e`):
  - Create & save a team from the Multi modal, open its `instructions.md` in editor, launch a session, verify `[Team Instructions]` + `[Xade Memory]` reach the provider on turn 1.
  - Copy a team (clones roster, `instructions.md`, and team memory), verify new unique ID and independent memory.
  - Save an ephemeral Multi-Session mid-session via header `[Save team]`, verify `/remember -t` works immediately.
  - Delete a saved team via `delete_modal`, verify past Multi-Session history still opens cleanly.
- `cargo test --workspace`, `cargo test -p xade --test e2e`, `cargo clippy --workspace -- -D warnings`, `cargo fmt --all --check` all pass.

---

### T4 — Docs, Wiki & Marketing Site (`docs/`, `wiki-llm/`, `site/`)

**Goal:** Document Saved Teams + `instructions.md` + team memory for users, update wiki invariants, and extend the marketing site.

1. **User Docs (`docs/`):**
   - Update `docs/settings.md` with `/remember -t`, `/forget -t`, and the `team` memory scope.
   - Add concise `docs/teams.md` covering Saved Teams, `instructions.md`, team memory, save/update/copy/delete.
2. **Wiki (`wiki-llm/`):**
   - `wiki-llm/store.md`: V7 nullable `multi_sessions.team_id` and `SetMultiTeamId`.
   - `wiki-llm/architecture.md`: `TeamStore` (`<data dir>/teams/`), shared lock with `MemoryStore`, `MemoryScope::Team`, and turn-1 `[Team Instructions]` injection.
   - `wiki-llm/ui.md`: Multi modal Saved Team picker/actions, header `Save team` / `Team` badge menu, and `Memory → Team memory`.
3. **Marketing Site (`site/`):**
   - Extend `site/src/SharedMemory.tsx` and `site/src/memoryContent.ts` with a **Saved Teams** section (reusable rosters of models + thinking effort, user-only `instructions.md` at the top of turn 1, and team-scoped memory; copy & reuse across projects).
   - Update the landing page callout on `site/src/App.tsx` to highlight **Saved Teams & Shared Memory** together.
   - Verify `cd site && npm run build` passes cleanly (TypeScript + Vite + SSR + prerender).

**Acceptance (T4):**
- `cd site && npm run build` passes cleanly.
- `docs/settings.md`, `docs/teams.md`, and `wiki-llm/` updated cleanly.
- Full Definition of Done passes (`cargo fmt --all --check`, `cargo clippy --workspace -- -D warnings`, `cargo test --workspace`, `cargo test -p xade --test e2e`).

---

## 3. Handoff & Review Protocol
1. Wait for user confirmation on this plan before starting implementation.
2. Once confirmed, `#sonnet-1` implements **T1 → T2 → T3 → T4** sequentially on `feat/saved-teams`.
3. `#neon-1` and `#opus-1` run **one round** of full review across T1–T4.
4. `#neon-1` applies review fixes, re-runs full verification, pushes `feat/saved-teams`, and opens the PR.
