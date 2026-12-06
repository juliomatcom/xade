//! `App`: all UI state, the event bridge, and the shared shell (top bar, status bar, sidebar).

use std::collections::{HashMap, HashSet};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui_commonmark::CommonMarkCache;
use time::OffsetDateTime;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use xade_core::{
    AgentProvider, Delivery, Effort, MemoryScope, Message, ModelOption, MultiSessionId,
    ProviderError, ProviderEvent, ProviderId, QuotaGroup, QuotaKind, QuotaWindow, Role,
    RunningSession, SavedTeam, Session, SessionId, SessionStatus, TeamId, TeamMessageKind,
    Workspace, WorkspaceId,
};
use xade_runtime::git::{git_status, GitState};
use xade_runtime::{AppEvent, AppEventKind, ManagerCmd, MemoryStore, TeamStore};
use xade_store::{Page, SessionCard, StoreReader, WriteOp, WriterHandle};

use crate::agents::memory::{self, SharedMemory};
use crate::agents::running::{self, PendingOpen};
use crate::agents::teams::modal::{self, TeamsModal};
use crate::chat::canvas;
use crate::chat::composer;
use crate::chat::media::{self, MediaCache};
use crate::chat::rich::blocks::RichBlocksCache;
use crate::chat::rich::message;
use crate::chat::rich::path_links::PathLinks;
use crate::chat::session_picker::{self, PickerState};
use crate::errors::{self, ErrorQueue, ErrorReport, ModalAction};
use crate::settings::backup;
use crate::settings::backup_modal;
use crate::settings::config::{self, Config};
use crate::settings::keymap::{self, Action, Chord};
use crate::settings::keymaps_modal;
use crate::settings::theme;
use crate::widgets::about_modal;
use crate::widgets::delete_modal::{self, PendingDelete, PendingDeleteTarget};
use crate::widgets::file_picker::{self, FilePicker};
use crate::widgets::loading;
use crate::widgets::quit_modal;
use crate::widgets::whats_new::{self, WhatsNew};
use crate::windows::guide::GuideVm;
use crate::windows::home::HomeState;
use crate::windows::multi::{MultiSessionVm, MultiTab};
use crate::windows::multi_modal::{self, MultiCreateState};
use crate::windows::saved::Saved;
use crate::windows::{home, status_bar};
use crate::workspace::diff::model::{is_code_change, DiffData};
use crate::workspace::editor::{self, CloseChoice, EditorId, Editors, SaveOutcome};
use crate::workspace::file_tree::{self, FileTree, Listing, TreeAction};
use crate::workspace::{Tiling, WindowKind};
use crate::{logging, workspace};

/// The only provider that reports quota so far; the runtime's quota event carries no provider.
/// A second one adds its id to that event and replaces this constant where it is read.
pub(crate) const QUOTA_PROVIDER: ProviderId = ProviderId::Claude;
/// How often a provider is asked for its quota; a finished turn asks again sooner.
const QUOTA_POLL: Duration = Duration::from_secs(300);
const GIT_REFRESH: Duration = Duration::from_secs(5);
/// A running-set change re-imports at most this often.
const RUNNING_IMPORT_GAP: Duration = Duration::from_secs(30);
/// How long a warning stays in the status bar.
const WARNING_TTL: Duration = Duration::from_secs(10);
const LOG_TAIL_LINES: usize = 50;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum View {
    Home,
    Workspace,
}

/// Everything background tasks send to `App::logic` through the std channel.
pub enum UiMsg {
    App(Box<AppEvent>),
    Cards {
        generation: u64,
        page: Page<SessionCard>,
    },
    Workspaces(u64, Vec<Workspace>),
    /// A folder to select and start a session in, with the list that holds it: a list read
    /// before it was added can still arrive after `OpenWorkspace` does.
    OpenWorkspace(u64, WorkspaceId, Vec<Workspace>),
    /// `open_folder` at startup failed before `OpenWorkspace` could be sent.
    OpenWorkspaceFailed,
    /// One provider's preflight (startup, or its Retry).
    Preflight(ProviderId, Result<(), ProviderError>),
    /// A result for the Local models screen.
    Local(crate::agents::local_models::LocalMsg),
    /// The store holds no session at all, after the first import.
    NoSessions,
    /// Provider of the latest Xade session, the default for a new one.
    LastProvider(Option<ProviderId>),
    /// The fork prompts, read off the UI thread; `warning` says why a bundled one is used.
    ForkPrompt {
        session: SessionId,
        provider: ProviderId,
        prompt: String,
        resume: String,
        warning: Option<String>,
    },
    /// Quota rows saved by earlier runs.
    SavedQuota(Vec<QuotaWindow>),
    /// A provider's answer to `AgentProvider::quota`.
    ProviderQuota(ProviderId, Result<Vec<QuotaGroup>, ProviderError>),
    /// An error from a background task.
    Report(ErrorReport),
    /// A non-fatal problem from a background task, for the status bar.
    Warn(String),
    /// A picture a chat asked for, read and decoded.
    MediaLoaded(media::Loaded),
    /// A canvas or web page handed to the browser, or why not.
    CanvasOpened(canvas::Done),
    PickerCards {
        generation: u64,
        page: Page<SessionCard>,
    },
    /// One `running_sessions` poll, minus Xade's own children, with the live sessions'
    /// transcript mtimes.
    Running {
        list: Vec<RunningSession>,
        transcripts: Vec<running::TranscriptStat>,
    },
    /// The working tree when a turn started (`None` outside a git repo).
    TurnBase {
        session: SessionId,
        base: Option<crate::chat::turn_files::Snapshot>,
    },
    /// What a finished turn changed, for the card after message `anchor`.
    TurnFiles {
        session: SessionId,
        anchor: uuid::Uuid,
        changes: crate::chat::turn_files::TurnChanges,
    },
    /// The git modal's changed files for `dir`.
    GitChanges {
        generation: u64,
        dir: PathBuf,
        result: Result<
            crate::workspace::git::changes::Changes,
            crate::workspace::git::changes::ListError,
        >,
    },
    /// The diff of one file for the git modal.
    GitDiff {
        generation: u64,
        dir: PathBuf,
        rel: String,
        result: Result<DiffData, String>,
    },
    /// The files the quick-open listed, one list per root.
    PickerFiles {
        roots: Vec<PathBuf>,
        files: Vec<Vec<String>>,
    },
    /// A session or multi-session folder's file list for `@` autocomplete.
    Files {
        target: WindowKind,
        files: Vec<String>,
    },
    /// A pasted image could not be saved; shown above the input.
    AttachFailed {
        target: WindowKind,
        message: String,
    },
    /// Files picked with the attach button, or a saved pasted image.
    Attached {
        target: WindowKind,
        paths: Vec<PathBuf>,
    },
    /// A file picked in the Open File dialog.
    FilePicked(PathBuf),
    /// A file an editor window waits for, read and highlighted off the UI thread.
    FileOpened {
        path: PathBuf,
        content: Result<Box<editor::Loaded>, String>,
    },
    /// An `editor::HighlightJob` finished.
    Highlighted {
        id: EditorId,
        done: Box<editor::Highlighted>,
    },
    /// A poll of the open files finished; holds only the ones whose mtime changed.
    EditorsChecked(Vec<(EditorId, SystemTime, editor::DiskChange)>),
    /// A poll of `settings.json` finished; `loaded` is the parsed file (and its error) when the
    /// mtime changed.
    ConfigChecked {
        mtime: Option<SystemTime>,
        // Boxed: two palettes make it far larger than any other message.
        loaded: Option<Box<(Config, Option<String>)>>,
    },
    /// The sessions ended after a quit, or `SHUTDOWN_LIMIT` passed.
    ShutdownDone,
    /// A folder read for the file tree finished.
    DirListed {
        path: PathBuf,
        result: Result<Listing, String>,
    },
    /// Verified outcome of the startup release check.
    UpdateChecked(crate::settings::update::UpdateStatus),
    /// Export Backup finished: the file written, or why not.
    BackupExported(Result<(PathBuf, backup::ExportSummary), String>),
    /// A file picked in Import Backup, read and checked in full, or why it was refused.
    BackupValidated(Result<backup::ValidatedBackup, String>),
    /// Import Backup was applied, or refused with nothing changed.
    BackupImported(Result<backup::ImportOutcome, String>),
    /// A save finished; `revision` is the text version that was written.
    Saved {
        id: EditorId,
        revision: u64,
        outcome: SaveOutcome,
    },
}

/// How long quitting waits for the sessions to end.
const SHUTDOWN_LIMIT: Duration = Duration::from_secs(5);

/// Quitting: the sessions end behind the loading overlay, and the window closes after them.
#[derive(Default)]
struct Quit {
    /// The sessions ended, or `SHUTDOWN_LIMIT` passed.
    done: bool,
    /// The frame the overlay was first drawn in.
    shown: Option<u64>,
    /// The window was told to close.
    closing: bool,
}

/// A config with another theme, applied once the loading overlay is on screen: the frame after
/// rebuilds the font atlas and highlights open files again, which can take seconds.
struct PendingTheme {
    config: Config,
    /// The frame the overlay was first drawn in.
    shown: Option<u64>,
}

/// Sends to the UI thread and wakes it.
#[derive(Clone)]
pub struct Bridge {
    tx: Sender<UiMsg>,
    ctx: egui::Context,
}

impl Bridge {
    pub fn send(&self, msg: UiMsg) {
        let _ = self.tx.send(msg);
        self.ctx.request_repaint();
    }

    /// Sends without waking the UI: for a result that changes nothing on screen, handled on the
    /// next frame that comes anyway.
    pub fn send_silent(&self, msg: UiMsg) {
        let _ = self.tx.send(msg);
    }
}

/// Per-session UI state; lives in `App` so background sessions keep updating.
pub struct SessionVm {
    pub session: Session,
    pub cwd: PathBuf,
    pub status: SessionStatus,
    /// Messages held while a turn runs; the oldest goes out when the session turns idle.
    pub queued: std::collections::VecDeque<String>,
    pub messages: Vec<Message>,
    /// Streaming text of the block in flight; replaced by the finalized block.
    pub live_text: String,
    /// Assistant messages moved out of `live_text` above a steered user prompt while waiting for
    /// their finalizing `AssistantText`, updated in place so they neither reorder nor duplicate.
    pub pre_steer_assistant: std::collections::VecDeque<uuid::Uuid>,
    pub thinking_tokens: Option<u64>,
    /// Transient progress text from the provider (`ProviderEvent::Status`), shown until output
    /// starts.
    pub status_text: Option<String>,
    pub pending_permission: Option<PendingPermission>,
    pub input: String,
    pub error: Option<String>,
    pub path_links: PathLinks,
    /// How finished messages split into rich blocks.
    pub rich_blocks: RichBlocksCache,
    /// The diff modal, when open.
    pub diff: Option<DiffState>,
    /// Per-turn "files changed" summaries, computed once per finished turn.
    pub changes: crate::chat::changes_summary::ChangesCache,
    /// Working tree at the start of the running turn, to find what the turn changed.
    pub turn_base: Option<crate::chat::turn_files::Snapshot>,
    /// A snapshot was requested for the running turn.
    pub turn_snapshotting: bool,
    /// Files each finished turn changed, keyed by the turn's last message; memory only.
    pub turn_files: std::collections::HashMap<uuid::Uuid, crate::chat::turn_files::TurnChanges>,
    /// Model and thinking effort the last message went out with; a different choice now costs
    /// the next message its prompt cache.
    pub sent_model: String,
    pub sent_effort: xade_core::Effort,
    pub collapsed: bool,
    /// Last rect of the expanded window.
    pub window_rect: Option<egui::Rect>,
    /// One-frame layout override (tiling, collapse, expand).
    pub apply_rect: Option<egui::Rect>,
    /// Whether another process shares or has changed this live session's transcript.
    pub sync: running::SessionSync,
    /// `@` file autocomplete of the composer.
    pub mention: crate::chat::mention::MentionState,
    /// Why an attachment was refused, shown above the input until it expires or a send.
    pub attach_note: Option<(String, std::time::Instant)>,
    /// The next composer frame focuses the text box with the cursor at the end (after a quote).
    pub focus_input: bool,
    /// What running subagents did this turn, in memory only (never stored); cleared when the turn ends.
    pub subagent_msgs: Vec<Message>,
    /// The chat area shows `subagent_msgs` instead of the main transcript.
    pub view_subagents: bool,
    /// A fork of this session is being prepared; its fork button stays off until it ends.
    pub fork_preparing: bool,
    /// The header title is being edited; holds the text so far.
    pub renaming: Option<String>,
    /// The user just sent a message: the conversation jumps to the bottom and sticks there.
    pub scroll_to_end: bool,
    /// What the transcript draws from `messages`, kept between frames.
    pub transcript: crate::chat::conversation::TranscriptCache,
    /// Heights of the transcript's rows, so only those on screen are drawn.
    pub row_heights: crate::widgets::scroll_list::VirtualHeights,
}

pub struct DiffState {
    /// Empty for a merged review of several calls, which is never decided.
    pub tool_use_id: String,
    pub data: DiffData,
}

pub struct PendingPermission {
    pub request_id: String,
    pub tool_use_id: String,
    pub tool_name: String,
    pub input_json: String,
    /// A code-change tool whose diff opened in the modal.
    pub reviewable: bool,
}

impl SessionVm {
    /// Opens the diff modal for a tool call, from its stored result when it has finished.
    pub fn open_diff(&mut self, tool_use_id: &str) {
        self.diff = self.diff_of(tool_use_id).map(|data| DiffState {
            tool_use_id: tool_use_id.to_string(),
            data,
        });
    }

    /// Opens one read-only modal over several finished calls to the same file.
    pub fn open_changes(&mut self, tool_use_ids: &[String]) {
        let parts = tool_use_ids.iter().filter_map(|id| self.diff_of(id));
        self.diff = DiffData::merge(parts.collect()).map(|data| DiffState {
            tool_use_id: String::new(),
            data,
        });
    }

    /// Opens one read-only modal for file `index` of the turn that ended with message `anchor`.
    pub fn open_turn_file(&mut self, anchor: uuid::Uuid, index: usize) {
        let Some(f) = self
            .turn_files
            .get(&anchor)
            .and_then(|c| c.files.get(index))
        else {
            return;
        };
        self.diff = Some(DiffState {
            tool_use_id: String::new(),
            data: DiffData::from_texts(&f.path, &f.old, &f.new),
        });
    }

    fn diff_of(&self, tool_use_id: &str) -> Option<DiffData> {
        let find = |role: Role| {
            self.messages
                .iter()
                .find(|m| m.role == role && m.tool_use_id.as_deref() == Some(tool_use_id))
        };
        let (Some(call), result) = (find(Role::ToolCall), find(Role::ToolResult)) else {
            return None;
        };
        DiffData::build(
            call.tool_name.as_deref().unwrap_or_default(),
            call.tool_payload_json.as_deref().unwrap_or_default(),
            result.and_then(|r| r.tool_payload_json.as_deref()),
            &self.cwd,
        )
    }
}

pub struct App {
    pub view: View,
    pub home: HomeState,
    /// The one markdown cache every window draws with: building it loads the syntax and theme
    /// sets, too slow to do per window.
    pub md_cache: CommonMarkCache,
    pub sessions: HashMap<SessionId, SessionVm>,
    pub multi_sessions: HashMap<MultiSessionId, MultiSessionVm>,
    pub multi_create: Option<MultiCreateState>,
    pub open_windows: Vec<WindowKind>,
    /// Where the open windows are saved; `None` for a launch with a path, which leaves the plain window's list alone.
    windows_file: Option<PathBuf>,
    windows_saved: Vec<crate::windows::saved::Saved>,
    /// Restored windows still opening; one that fails is dropped quietly instead of reported.
    restoring: HashSet<Saved>,
    /// The windows file whose restore waits for a provider still running its preflight.
    deferred_restore: Option<PathBuf>,
    /// True when `deferred_restore` has at least one saved window to reopen (cached once so
    /// `draw` never touches disk).
    deferred_restore_has_saved: bool,
    /// True while an initial `xade <path>` workspace is still being registered on startup.
    opening_initial_workspace: bool,
    /// When the app started; caps `startup_loading` so Home can never stay hidden if a task dies.
    started_at: Instant,
    /// An initial `xade <path>` session waiting for providers still running their preflight,
    /// recording the target workspace in case `home.scope` changes while waiting.
    deferred_new_session: Option<WorkspaceId>,
    /// True once the initial `UiMsg::LastProvider` lookup has finished.
    last_provider_loaded: bool,
    pub focused: Option<WindowKind>,
    pub editors: Editors,
    pub tree: FileTree,
    /// The "Get started" window while it is open.
    pub guide: Option<GuideVm>,
    /// The startup checks have reported and the guide was opened if none passed or no sessions exist.
    guide_offered: bool,
    /// The first import of the run finished, so the stored session count is final.
    first_import_done: bool,
    /// Last quota window per provider and kind, in draw order (session before weekly).
    pub quota: Vec<(ProviderId, QuotaWindow)>,
    /// Quota providers report on request (`AgentProvider::quota`), by provider.
    pub provider_quota: HashMap<ProviderId, Vec<QuotaGroup>>,
    /// When each provider's quota was last asked for, and which asks are still out.
    quota_checked: HashMap<ProviderId, Instant>,
    quota_inflight: HashSet<ProviderId>,
    pub cmd_tx: UnboundedSender<ManagerCmd>,
    pub rt: Handle,
    pub git: HashMap<PathBuf, GitState>,
    /// Errors waiting for the modal; see `report`.
    pub errors: ErrorQueue,
    /// A non-fatal notice for the status bar, with when it appeared.
    warning: Option<(String, Instant)>,
    /// Where the log files live; `None` in headless tests.
    pub(crate) log_dir: Option<PathBuf>,
    pub providers: Vec<Arc<dyn AgentProvider>>,
    pub writer: WriterHandle,
    pub reader: StoreReader,
    pub tiling: Tiling,
    /// The session window filling the central area; the others are collapsed.
    pub maximized: Option<WindowKind>,
    /// Window to bring to the front on the next frame.
    pub raise: Option<WindowKind>,
    pub vscode: Option<PathBuf>,
    pub config: Config,
    /// Live-reload watcher of `settings.json`; absent in headless tests.
    config_watch: Option<config::Watch>,
    pub chord: Chord,
    pub fps: crate::windows::status_bar::FpsMeter,
    pub sidebar_visible: bool,
    pub keymaps_open: bool,
    pub about_open: bool,
    pub status_open: bool,
    /// The Local provider, when the app has one: what the Local screens manage.
    pub local: Option<Arc<xade_local::LocalProvider>>,
    /// Set by the Status and guide buttons to open the Local models screen.
    pub open_local_models: bool,
    /// The Local models screen's state, and whether it is showing.
    pub local_models: crate::agents::local_models::LocalModelsVm,
    pub local_models_open: bool,
    /// The git changes modal, when open.
    pub git_modal: Option<crate::workspace::git::modal::GitModal>,
    git_list_gen: u64,
    git_diff_gen: u64,
    /// Monotonic counter for workspace-list reads so a stale read cannot overwrite a newer one.
    workspaces_gen: Arc<std::sync::atomic::AtomicU64>,
    applied_workspaces_gen: u64,
    pub help_open: bool,
    /// The release notes dialog.
    pub whats_new: WhatsNew,
    /// The Cmd+F bar, when open.
    pub find: Option<crate::workspace::find::FindState>,
    /// The session picker, when open.
    pub picker: Option<PickerState>,
    picker_generation: u64,
    /// The file quick-open, when open.
    pub file_picker: Option<FilePicker>,
    /// Sessions running outside Xade, by provider session id.
    pub running: HashMap<String, RunningSession>,
    /// Awaiting confirmation to open a session that is running elsewhere.
    pub pending_open: Option<PendingOpen>,
    /// Awaiting confirmation to delete a session forever.
    pub pending_delete: Option<PendingDelete>,
    /// Awaiting confirmation to quit while sessions are mid-turn.
    pub pending_quit: bool,
    /// Set once quitting started.
    quit: Option<Quit>,
    /// A theme change waiting for the loading overlay to be on screen.
    pending_theme: Option<PendingTheme>,
    /// A checked backup file waiting for the user to confirm its import, or a refusal warning.
    pub pending_import: Option<backup_modal::PendingImport>,
    /// Text selected in a chat and where the pointer left it: the Copy / Quote popup.
    pub selection_menu: Option<crate::widgets::selection_menu::Pending>,
    running_checked: Option<Instant>,
    tree_checked: Option<Instant>,
    running_inflight: bool,
    /// What the last running poll found, so an unchanged one does not wake the UI.
    running_last: (Vec<RunningSession>, Vec<running::TranscriptStat>),
    /// Provider session ids of fork snapshot turns running now; Xade's own, so they never count
    /// as sessions running elsewhere.
    throwaways: HashSet<String>,
    running_polled: bool,
    running_import_due: bool,
    running_import_at: Option<Instant>,
    /// Sessions closed for a reload; each reopens when the import that follows finishes.
    reloading: HashSet<SessionId>,
    /// Sessions being opened from Home with Cmd+click: they get a window but no view switch.
    background: HashSet<SessionId>,
    /// Multi-sessions opened from Home with Cmd+click (no view switch).
    background_multi: HashSet<MultiSessionId>,
    events_rx: Receiver<UiMsg>,
    pub(crate) bridge: Bridge,
    git_inflight: HashSet<PathBuf>,
    git_stale: HashSet<PathBuf>,
    git_dir: Option<PathBuf>,
    git_checked: Instant,
    /// Verified startup release check outcome; `None` while in flight or if check failed.
    pub update_status: Option<crate::settings::update::UpdateStatus>,
    /// The pictures chat shows, shared by every window.
    pub(crate) media: MediaCache,
    /// Every saved team, as last reported.
    pub(crate) saved_teams: Vec<SavedTeam>,
    /// The Teams dialog, while open.
    pub(crate) teams_modal: Option<TeamsModal>,
    /// Shared memory as the chats show it.
    pub(crate) memory: SharedMemory,
    /// The folder of the memory files, beside `settings.json`.
    memory_dir: PathBuf,
}

impl App {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: Handle,
        cmd_tx: UnboundedSender<ManagerCmd>,
        mut manager_events: UnboundedReceiver<AppEvent>,
        providers: Vec<Arc<dyn AgentProvider>>,
        writer: WriterHandle,
        reader: StoreReader,
        config_path: PathBuf,
        log_dir: PathBuf,
        initial_workspace: Option<PathBuf>,
    ) -> Self {
        theme::apply(&cc.egui_ctx);
        // Which GPU draws the app: a software adapter explains a slow UI.
        if let Some(rs) = cc.wgpu_render_state.as_ref() {
            let info = rs.adapter.get_info();
            tracing::info!(
                adapter = %info.name,
                backend = ?info.backend,
                device_type = ?info.device_type,
                driver = %info.driver,
                "wgpu adapter selected"
            );
        }
        cc.egui_ctx
            .add_plugin(crate::widgets::selection_menu::SelectionWatcher::default());
        // Before the first read: an update may rewrite the settings.
        let mut upgrade =
            crate::settings::upgrade::run(&config_path, crate::settings::update::CURRENT_VERSION);
        let upgrade_warning = upgrade.warning.take();
        let (config, config_error) = config::load(&config_path);
        let (tx, events_rx) = std::sync::mpsc::channel();
        let bridge = Bridge {
            tx,
            ctx: cc.egui_ctx.clone(),
        };
        let fwd = bridge.clone();
        rt.spawn(async move {
            while let Some(ev) = manager_events.recv().await {
                fwd.send(UiMsg::App(Box::new(ev)));
            }
        });
        // Every provider's preflight runs in the background: not offered, and not an error,
        // until it reports.
        let pending: HashSet<_> = providers.iter().map(|p| p.id()).collect();
        let memory = SharedMemory::install(&cc.egui_ctx, cmd_tx.clone());
        let mut app = App {
            view: View::Home,
            home: HomeState {
                pending: pending.clone(),
                ..HomeState::default()
            },
            md_cache: crate::chat::rich::markdown::new_cache(),
            sessions: HashMap::new(),
            multi_sessions: HashMap::new(),
            multi_create: None,
            open_windows: Vec::new(),
            windows_file: None,
            windows_saved: Vec::new(),
            restoring: HashSet::new(),
            deferred_restore: None,
            deferred_restore_has_saved: false,
            opening_initial_workspace: false,
            started_at: Instant::now(),
            deferred_new_session: None,
            last_provider_loaded: false,
            focused: None,
            editors: Editors::default(),
            tree: FileTree::default(),
            guide: None,
            guide_offered: false,
            first_import_done: false,
            quota: Vec::new(),
            provider_quota: HashMap::new(),
            quota_checked: HashMap::new(),
            quota_inflight: HashSet::new(),
            cmd_tx,
            rt,
            git: HashMap::new(),
            errors: ErrorQueue::default(),
            warning: None,
            log_dir: Some(log_dir),
            providers,
            writer,
            reader,
            tiling: Tiling::default(),
            maximized: None,
            raise: None,
            vscode: crate::workspace::diff::modal::find_code(),
            // Holds the family `theme::apply` installed; `apply_config` rebuilds for another.
            config: Config::default(),
            config_watch: Some(config::Watch::new(config_path.clone())),
            chord: Chord::default(),
            fps: crate::windows::status_bar::FpsMeter::new(),
            sidebar_visible: true,
            keymaps_open: false,
            about_open: false,
            status_open: false,
            local: None,
            open_local_models: false,
            local_models: crate::agents::local_models::LocalModelsVm::new(),
            local_models_open: false,
            git_modal: None,
            git_list_gen: 0,
            git_diff_gen: 0,
            workspaces_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            applied_workspaces_gen: 0,
            help_open: false,
            whats_new: WhatsNew::new(upgrade),
            find: None,
            picker: None,
            picker_generation: 0,
            file_picker: None,
            running: HashMap::new(),
            pending_open: None,
            pending_delete: None,
            pending_quit: false,
            quit: None,
            pending_theme: None,
            pending_import: None,
            selection_menu: None,
            running_checked: None,
            tree_checked: None,
            running_inflight: false,
            running_last: Default::default(),
            throwaways: HashSet::new(),
            running_polled: false,
            running_import_due: false,
            running_import_at: None,
            reloading: HashSet::new(),
            background: HashSet::new(),
            background_multi: HashSet::new(),
            events_rx,
            bridge,
            git_inflight: HashSet::new(),
            git_stale: HashSet::new(),
            git_dir: None,
            git_checked: Instant::now(),
            update_status: None,
            media: MediaCache::default(),
            saved_teams: Vec::new(),
            teams_modal: None,
            memory,
            memory_dir: config_path.with_file_name("memory"),
        };
        for e in [upgrade_warning, config_error].into_iter().flatten() {
            app.warn(e);
        }
        app.apply_config(&cc.egui_ctx, config);
        app.load_preamble(true);
        for id in pending {
            app.retry_preflight(id);
        }
        app.list_teams();
        app.refresh_workspaces();
        app.refresh_cards();
        app.load_saved_quota();
        app.load_last_provider();
        editor::warm_syntax(&app.rt);
        if let Some(root) = initial_workspace {
            app.opening_initial_workspace = true;
            app.open_folder(root);
        } else {
            app.restore_windows(crate::windows::saved::path(&config_path));
        }
        app.offer_guide();
        if app.any_available() {
            app.start_import();
        }
        app
    }

    /// A bare `App` over a store at `db`, for headless layout tests; starts nothing.
    #[cfg(test)]
    pub fn for_test(ctx: &egui::Context, rt: Handle, db: &std::path::Path) -> Self {
        let (tx, events_rx) = std::sync::mpsc::channel();
        let writer = xade_store::StoreWriter::spawn(db).expect("writer");
        let reader = xade_store::StoreReader::open(db).expect("reader");
        App {
            view: View::Home,
            home: HomeState::default(),
            md_cache: crate::chat::rich::markdown::new_cache(),
            sessions: HashMap::new(),
            multi_sessions: HashMap::new(),
            multi_create: None,
            open_windows: Vec::new(),
            windows_file: None,
            windows_saved: Vec::new(),
            restoring: HashSet::new(),
            deferred_restore: None,
            deferred_restore_has_saved: false,
            opening_initial_workspace: false,
            started_at: Instant::now(),
            deferred_new_session: None,
            last_provider_loaded: true,
            focused: None,
            editors: Editors::default(),
            tree: FileTree::default(),
            guide: None,
            guide_offered: false,
            first_import_done: false,
            quota: Vec::new(),
            provider_quota: HashMap::new(),
            quota_checked: HashMap::new(),
            quota_inflight: HashSet::new(),
            cmd_tx: tokio::sync::mpsc::unbounded_channel().0,
            rt,
            git: HashMap::new(),
            errors: ErrorQueue::default(),
            warning: None,
            log_dir: None,
            providers: vec![Arc::new(StubProvider::claude())],
            writer,
            reader,
            tiling: Tiling::default(),
            maximized: None,
            raise: None,
            vscode: None,
            config: Config::default(),
            config_watch: None,
            chord: Chord::default(),
            fps: crate::windows::status_bar::FpsMeter::new(),
            sidebar_visible: true,
            keymaps_open: false,
            about_open: false,
            status_open: false,
            local: None,
            open_local_models: false,
            local_models: crate::agents::local_models::LocalModelsVm::new(),
            local_models_open: false,
            git_modal: None,
            git_list_gen: 0,
            git_diff_gen: 0,
            workspaces_gen: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            applied_workspaces_gen: 0,
            help_open: false,
            whats_new: WhatsNew {
                open: false,
                notes: String::new(),
                backup: None,
            },
            find: None,
            picker: None,
            picker_generation: 0,
            file_picker: None,
            running: HashMap::new(),
            pending_open: None,
            pending_delete: None,
            pending_quit: false,
            quit: None,
            pending_theme: None,
            pending_import: None,
            selection_menu: None,
            running_checked: None,
            tree_checked: None,
            running_inflight: false,
            running_last: Default::default(),
            throwaways: HashSet::new(),
            running_polled: false,
            running_import_due: false,
            running_import_at: None,
            reloading: HashSet::new(),
            background: HashSet::new(),
            background_multi: HashSet::new(),
            events_rx,
            bridge: Bridge {
                tx,
                ctx: ctx.clone(),
            },
            git_inflight: HashSet::new(),
            git_stale: HashSet::new(),
            git_dir: None,
            git_checked: Instant::now(),
            update_status: None,
            media: MediaCache::default(),
            saved_teams: Vec::new(),
            teams_modal: None,
            memory: SharedMemory::default(),
            memory_dir: db.with_file_name("memory"),
        }
    }

    // ----- errors and warnings -----

    /// Queues an error for the modal (and logs it).
    pub fn report(&mut self, report: ErrorReport) {
        tracing::error!(title = %report.title, message = %report.message, "error reported");
        self.errors.push(report);
    }

    /// Logs a non-fatal problem and shows it in the status bar for `WARNING_TTL`. A warning
    /// that repeats while still shown is not logged again.
    pub fn warn(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.warning_text() != Some(message.as_str()) {
            tracing::warn!(%message, "warning shown");
        }
        self.warning = Some((message, Instant::now()));
    }

    /// The warning still on display.
    pub fn warning_text(&self) -> Option<&str> {
        self.warning
            .as_ref()
            .filter(|(_, at)| at.elapsed() < WARNING_TTL)
            .map(|(m, _)| m.as_str())
    }

    /// Runs one frame step so that a panic never closes the app: it is logged by the panic hook,
    /// recorded as an error report, and the rest of the step is skipped. Returns whether `f`
    /// finished.
    fn guarded(&mut self, what: &str, f: impl FnOnce(&mut Self)) -> bool {
        match catch_unwind(AssertUnwindSafe(|| f(self))) {
            Ok(()) => true,
            Err(payload) => {
                let msg = xade_core::panic_message(&*payload);
                let report = ErrorReport::new(
                    "Xade hit an internal error",
                    format!("A bug stopped part of the {what}: {msg}\nXade is still running."),
                )
                .with_details(logging::take_panic_details().unwrap_or_default());
                self.report(report);
                false
            }
        }
    }

    /// `guarded` for a drawing step: a panic leaves the frame half drawn, so an empty central
    /// panel finishes it. The error modal comes last either way.
    fn guarded_ui(&mut self, ui: &mut egui::Ui, draw: impl FnOnce(&mut Self, &mut egui::Ui)) {
        if !self.guarded("window", |app| draw(app, ui)) {
            egui::CentralPanel::default().show(ui, |_| {});
        }
        self.error_modal(&ui.ctx().clone());
        self.loading_overlay(&ui.ctx().clone());
    }

    /// Shows the first queued error and carries out the button pressed.
    fn error_modal(&mut self, ctx: &egui::Context) {
        let Some((report, count)) = self.errors.current().map(|(r, n)| (r.clone(), n)) else {
            return;
        };
        let action = catch_unwind(AssertUnwindSafe(|| errors::modal(ctx, &self.errors)))
            .unwrap_or_else(|_| {
                tracing::error!("the error modal panicked; dismissing the error");
                ModalAction::Dismiss
            });
        let tail = || {
            let dir = self.log_dir.as_deref();
            dir.map(|d| logging::tail(d, LOG_TAIL_LINES))
                .unwrap_or_default()
        };
        match action {
            ModalAction::None => {}
            ModalAction::Copy => ctx.copy_text(errors::report_text(&report, count, &tail())),
            ModalAction::OpenIssue => {
                let url = errors::issue_url(&report, count, &tail(), dirs::home_dir().as_deref());
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            ModalAction::OpenLogs => {
                if let Some(dir) = &self.log_dir {
                    logging::open_dir(dir);
                }
            }
            ModalAction::Dismiss => self.errors.dismiss(),
        }
    }

    // ----- settings.json -----

    /// Applies `next`; fonts are rebuilt only when the family changed (or at startup with one).
    fn apply_config(&mut self, ctx: &egui::Context, next: Config) {
        theme::set_font_size(ctx, next.font_size);
        theme::set_palette(next.theme_mode, next.palette().clone());
        theme::refresh(ctx);
        keymap::set_current(next.shortcuts.clone());
        self.memory.lock().set_enabled(next.shared_memory);
        let _ = self
            .cmd_tx
            .send(ManagerCmd::SetMemoryEnabled(next.shared_memory));
        if let Some(local) = &self.local {
            local.set_disabled_tools(next.local_ai_disabled_tools.clone());
        }
        if next.font_family != self.config.font_family
            || next.code_font_family != self.config.code_font_family
        {
            let (defs, error) =
                config::font_definitions(next.font_family.as_deref(), &next.code_font_family);
            if let Some(e) = error {
                self.warn(format!("settings.json: {e}"));
            }
            ctx.set_fonts(defs);
        }
        self.config = next;
    }

    /// Re-reads `settings.json` when its mtime changed (checked every `config::POLL`).
    fn reload_config(&mut self, ctx: &egui::Context) {
        if self.config_watch.is_none() {
            return;
        }
        ctx.request_repaint_after(config::POLL);
        self.poll_config(Instant::now());
    }

    /// Starts a check of `settings.json` off the UI thread when one is due at `now`. The result
    /// comes back as `UiMsg::ConfigChecked`, waking the UI only when the file changed.
    fn poll_config(&mut self, now: Instant) {
        let Some(watch) = self.config_watch.as_mut() else {
            return;
        };
        if !watch.due(now) {
            return;
        }
        let (path, known) = (watch.path().to_path_buf(), watch.known());
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let mtime = config::mtime(&path);
            if mtime == known {
                bridge.send_silent(UiMsg::ConfigChecked {
                    mtime,
                    loaded: None,
                });
            } else {
                let loaded = Some(Box::new(config::load(&path)));
                bridge.send(UiMsg::ConfigChecked { mtime, loaded });
            }
        });
    }

    /// Records a finished `settings.json` check and applies the file when it changed.
    fn on_config_checked(
        &mut self,
        mtime: Option<SystemTime>,
        loaded: Option<Box<(Config, Option<String>)>>,
    ) {
        if let Some(watch) = self.config_watch.as_mut() {
            watch.landed(mtime);
        }
        let Some((next, error)) = loaded.map(|b| *b) else {
            return;
        };
        tracing::info!("settings.json reloaded");
        if let Some(e) = error {
            self.warn(e);
        }
        self.change_config(next);
        self.load_preamble(false);
    }

    /// Reads the rich output note off the UI thread and sends it to the manager, `None` when
    /// `rich_output_prompt` is off. `seed` first creates the missing default prompt files.
    fn load_preamble(&self, seed: bool) {
        let Some(dir) = self
            .config_watch
            .as_ref()
            .and_then(|w| w.path().parent().map(Path::to_path_buf))
        else {
            return;
        };
        let path = self.config.rich_output_prompt.as_ref().map(|p| dir.join(p));
        if seed {
            // Sent at once, so a session created while the file is still being read has a note.
            let bundled = path
                .is_some()
                .then(|| config::BUNDLED_RICH_OUTPUT_PROMPT.trim().to_string());
            let _ = self.cmd_tx.send(ManagerCmd::SetPreamble(bundled));
        } else if path.is_none() {
            let _ = self.cmd_tx.send(ManagerCmd::SetPreamble(None));
            return;
        }
        let (cmd_tx, bridge) = (self.cmd_tx.clone(), self.bridge.clone());
        self.rt.spawn_blocking(move || {
            if seed {
                config::ensure_default_prompts(&dir);
            }
            let preamble = path.and_then(|path| {
                let (text, warning) = config::read_rich_output_prompt(&path);
                if let Some(w) = warning {
                    bridge.send(UiMsg::Warn(w));
                }
                text
            });
            let _ = cmd_tx.send(ManagerCmd::SetPreamble(preamble));
        });
    }

    /// Rewrites `settings.json` with the defaults; the watcher applies them within `POLL`.
    pub fn restore_default_settings(&mut self) {
        let Some(path) = self.config_watch.as_ref().map(|w| w.path().to_path_buf()) else {
            return;
        };
        match config::restore_defaults(&path) {
            Ok(()) => {
                self.warn("Settings restored to defaults (old file kept as settings.json.bak)")
            }
            Err(e) => self.warn(e),
        }
    }

    /// Where the files a backup covers are.
    fn backup_paths(&self) -> backup::BackupPaths {
        let settings = self.config_watch.as_ref().map_or_else(
            || self.memory_dir.with_file_name("settings.json"),
            |w| w.path().to_path_buf(),
        );
        backup::BackupPaths {
            settings,
            teams_dir: self.memory_dir.with_file_name("teams"),
            memory_dir: self.memory_dir.clone(),
        }
    }

    /// Asks where to save, then writes the backup off the UI thread.
    pub fn export_backup(&self) {
        let (writer, reader, bridge) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
        );
        let paths = self.backup_paths();
        let name = format!(
            "xade-backup-{}.json",
            chrono::Local::now().format("%Y-%m-%d")
        );
        self.rt.spawn(async move {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title("Export Xade backup")
                .set_file_name(name)
                .add_filter("Xade backup", &["json"])
                .save_file()
                .await
            else {
                return;
            };
            let target = file.path().to_path_buf();
            let result = backup::export_to_path(&writer, &reader, &paths, &target)
                .await
                .map(|summary| (target, summary));
            bridge.send(UiMsg::BackupExported(result));
        });
    }

    /// Asks for a backup file and checks it off the UI thread; a good one waits for the user's
    /// confirmation in `pending_import`.
    pub fn import_backup(&self) {
        let (rt, bridge) = (self.rt.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_title("Import Xade backup")
                .add_filter("Xade backup", &["json"])
                .pick_file()
                .await
            else {
                return;
            };
            let path = file.path().to_path_buf();
            let result = rt
                .spawn_blocking(move || backup::read_and_validate(&path))
                .await
                .unwrap_or_else(|e| Err(format!("The check stopped unexpectedly: {e}")));
            bridge.send(UiMsg::BackupValidated(result));
        });
    }

    /// Applies the confirmed backup off the UI thread.
    pub fn confirm_import(&mut self) {
        let Some(backup_modal::PendingImport::Confirm(validated)) = self.pending_import.take()
        else {
            return;
        };
        let (writer, bridge) = (self.writer.clone(), self.bridge.clone());
        let paths = self.backup_paths();
        self.rt.spawn_blocking(move || {
            bridge.send(UiMsg::BackupImported(backup::apply_import(
                &writer, *validated, &paths,
            )));
        });
    }

    fn on_backup_exported(&mut self, result: Result<(PathBuf, backup::ExportSummary), String>) {
        match result {
            Ok((path, s)) => self.warn(format!(
                "Backup saved to {} ({} sessions, {} multi-sessions)",
                path.display(),
                s.sessions,
                s.multi_sessions
            )),
            Err(e) => self.report(ErrorReport::new("Export failed", e)),
        }
    }

    fn on_backup_validated(&mut self, result: Result<backup::ValidatedBackup, String>) {
        match result {
            Ok(validated) => {
                self.pending_import =
                    Some(backup_modal::PendingImport::Confirm(Box::new(validated)))
            }
            Err(e) => {
                tracing::warn!(reason = %e, "backup import refused");
                self.pending_import = Some(backup_modal::PendingImport::Refused(e));
            }
        }
    }

    fn on_backup_imported(&mut self, result: Result<backup::ImportOutcome, String>) {
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(e) => return self.report(ErrorReport::new("Import failed", e)),
        };
        let c = outcome.counts;
        self.warn(format!(
            "Backup imported: {} sessions and {} multi-sessions added, {} skipped as already here",
            c.sessions_added,
            c.multi_sessions_added,
            c.sessions_skipped + c.multi_sessions_skipped
        ));
        if !outcome.warnings.is_empty() {
            self.report(ErrorReport::new(
                "Backup imported, but some files were not written",
                outcome.warnings.join("\n"),
            ));
        }
        self.refresh_workspaces();
        self.refresh_cards();
        self.list_teams();
        if outcome.settings_replaced {
            self.reload_settings_now();
        }
    }

    /// Applies `settings.json` now rather than at the next poll, off the UI thread.
    fn reload_settings_now(&self) {
        let path = self.backup_paths().settings;
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let mtime = config::mtime(&path);
            let loaded = Some(Box::new(config::load(&path)));
            bridge.send(UiMsg::ConfigChecked { mtime, loaded });
        });
    }

    /// Applies `next`, behind the loading overlay when it changes the theme.
    fn change_config(&mut self, next: Config) {
        let ctx = self.bridge.ctx.clone();
        match &mut self.pending_theme {
            Some(pending) => pending.config = next,
            None if next.theme_mode != self.config.theme_mode => {
                self.pending_theme = Some(PendingTheme {
                    config: next,
                    shown: None,
                });
            }
            None => self.apply_config(&ctx, next),
        }
        ctx.request_repaint();
    }

    /// Switches to the `mode` preset and records it in `settings.json` off the UI thread.
    pub fn set_theme_mode(&mut self, mode: theme::Mode) {
        let latest = self
            .pending_theme
            .as_ref()
            .map_or(&self.config, |p| &p.config);
        if latest.theme_mode == mode {
            return;
        }
        let next = Config {
            theme_mode: mode,
            ..latest.clone()
        };
        self.change_config(next);
        let Some(path) = self.config_watch.as_ref().map(|w| w.path().to_path_buf()) else {
            return;
        };
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            if let Err(e) = config::save_theme_mode(&path, mode) {
                bridge.send(UiMsg::Warn(format!("Theme not saved: {e}")));
            }
        });
    }

    /// Opens `settings.json` in Xade's own editor, focusing the window when it is already open.
    pub fn open_settings(&mut self) {
        if let Some(path) = self.config_watch.as_ref().map(|w| w.path().to_path_buf()) {
            self.open_path(path);
        }
    }

    /// The window a memory change came from, and where it works.
    fn memory_window(
        &self,
        session_id: Option<SessionId>,
        multi_id: Option<MultiSessionId>,
    ) -> Option<(WindowKind, memory::Place)> {
        if let Some(id) = multi_id {
            let team = self.multi_sessions.get(&id)?;
            let place = memory::Place {
                workspace_id: team.multi.workspace_id,
                cwd: team.cwd.clone(),
                team: team.saved_team.clone(),
            };
            return Some((WindowKind::MultiSession(id), place));
        }
        let vm = self.sessions.get(&session_id?)?;
        let place = memory::Place {
            workspace_id: vm.session.workspace_id,
            cwd: vm.cwd.clone(),
            team: None,
        };
        Some((WindowKind::Session(vm.session.id), place))
    }

    /// The workspace `Memory -> Workspace memory` opens: the focused chat's, else the one
    /// selected in the sidebar.
    pub(crate) fn memory_workspace(&self) -> Option<memory::Place> {
        let focused = self
            .focused_session()
            .and_then(|id| self.memory_window(Some(id), None))
            .or_else(|| {
                let id = self.focused_multi_session()?;
                self.memory_window(None, Some(id))
            })
            .map(|(_, place)| place);
        focused.or_else(|| {
            let id = self.home.scope?;
            let ws = self.home.workspaces.iter().find(|w| w.id == id)?;
            Some(memory::Place {
                workspace_id: id,
                cwd: ws.root_path.clone(),
                team: None,
            })
        })
    }

    /// Opens a memory file in Xade's editor, first creating a missing one off the UI thread.
    /// `place` picks the workspace file; the global one needs none.
    pub(crate) fn open_memory(&self, scope: MemoryScope, place: Option<memory::Place>) {
        let place = place.unwrap_or_else(|| memory::Place {
            workspace_id: WorkspaceId::new(),
            cwd: PathBuf::new(),
            team: None,
        });
        let (store, bridge) = (
            MemoryStore::new(self.memory_dir.clone()),
            self.bridge.clone(),
        );
        self.rt
            .spawn_blocking(move || match store.ensure_file(scope, &place) {
                Ok(path) => bridge.send(UiMsg::FilePicked(path)),
                Err(e) => bridge.send(UiMsg::Report(ErrorReport::new(
                    "Could not open the memory file",
                    e.to_string(),
                ))),
            });
    }

    /// Opens a team's `instructions.md` in Xade's editor, creating it empty when missing.
    pub(crate) fn open_team_instructions(&self, id: TeamId) {
        let (store, bridge) = (
            TeamStore::beside(self.memory_dir.clone()),
            self.bridge.clone(),
        );
        self.rt
            .spawn_blocking(move || match store.ensure_instructions(id) {
                Ok(path) => bridge.send(UiMsg::FilePicked(path)),
                Err(e) => bridge.send(UiMsg::Report(ErrorReport::new(
                    "Could not open the instructions",
                    e.to_string(),
                ))),
            });
    }

    /// After the user saved a memory file, the cards ask what the files hold now.
    fn refresh_memory(&self, saved: &Path) {
        let saved_dir = saved.parent().map(file_tree::normalize_path);
        if saved_dir.as_deref() != Some(file_tree::normalize_path(&self.memory_dir).as_path()) {
            return;
        }
        let known: HashSet<WorkspaceId> = self.memory.lock().workspaces().into_iter().collect();
        let mut places: HashMap<WorkspaceId, PathBuf> = HashMap::new();
        for ws in &self.home.workspaces {
            if known.contains(&ws.id) {
                places.entry(ws.id).or_insert_with(|| ws.root_path.clone());
            }
        }
        for vm in self.sessions.values() {
            if known.contains(&vm.session.workspace_id) {
                places
                    .entry(vm.session.workspace_id)
                    .or_insert_with(|| vm.cwd.clone());
            }
        }
        for team in self.multi_sessions.values() {
            if known.contains(&team.multi.workspace_id) {
                places
                    .entry(team.multi.workspace_id)
                    .or_insert_with(|| team.cwd.clone());
            }
        }
        for (workspace_id, cwd) in places {
            let place = memory::Place {
                workspace_id,
                cwd,
                team: None,
            };
            let _ = self.cmd_tx.send(ManagerCmd::ReadMemorySnapshot { place });
        }
        // A team's file is read through a multi-session that belongs to it.
        for multi in self.multi_sessions.values() {
            if multi.saved_team.is_some() {
                let place = memory::Place {
                    workspace_id: multi.multi.workspace_id,
                    cwd: multi.cwd.clone(),
                    team: multi.saved_team.clone(),
                };
                let _ = self.cmd_tx.send(ManagerCmd::ReadMemorySnapshot { place });
            }
        }
    }

    /// A file link clicked in chat: web pages go to the browser, anything else to the editor.
    pub fn open_chat_link(&mut self, path: PathBuf) {
        if canvas::is_html(&path) {
            self.media.canvases.open_file(path);
        } else {
            self.open_path(path);
        }
    }

    fn on_canvas_opened(&mut self, done: canvas::Done) {
        if let Some(hash) = done.hash {
            self.media.canvases.finished(hash, done.result.is_ok());
        }
        if let Err(e) = done.result {
            self.report(ErrorReport::new("Could not open it in the browser", e));
        }
    }

    /// Opens a file in Xade's editor: focuses the window when it is already open, else shows its
    /// window at once, under a loading overlay, while the file is read off the UI thread.
    pub fn open_path(&mut self, path: PathBuf) {
        let path = self
            .resolve_in_open_workspace(&path)
            .map(|(_, target)| target)
            .unwrap_or_else(|| file_tree::normalize_path(&path));
        if let Some(id) = self.editors.find_path(&path) {
            self.focus(WindowKind::Editor(id));
            return;
        }
        let id = self.editors.create_loading(path.clone());
        self.focus(WindowKind::Editor(id));
        let (bridge, style) = (self.bridge.clone(), self.bridge.ctx.global_style());
        self.rt.spawn_blocking(move || {
            let content = editor::Loaded::read(&path, &style).map(Box::new);
            bridge.send(UiMsg::FileOpened { path, content });
        });
    }

    /// Runs the highlightings editor windows asked for, off the UI thread.
    pub fn highlight_later(&self, job: editor::HighlightJob) {
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let id = job.id;
            if let Some(done) = job.run() {
                bridge.send(UiMsg::Highlighted {
                    id,
                    done: Box::new(done),
                });
            }
        });
    }

    /// Expands a tree folder (reading it in the background) or collapses it.
    pub fn toggle_dir(&mut self, path: &std::path::Path) {
        if !self.tree.toggle(path) {
            return;
        }
        self.read_tree_dir(path.to_path_buf());
    }

    /// Ensures a tree folder is expanded, reading it in the background if not already open.
    fn expand_dir(&mut self, path: &std::path::Path) {
        if self.tree.expand(path) {
            self.read_tree_dir(path.to_path_buf());
        }
    }

    fn read_tree_dir(&self, path: PathBuf) {
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let result = file_tree::read_listing(&path);
            bridge.send(UiMsg::DirListed { path, result });
        });
    }

    /// Resolves `path` (handling `.`/`..` and symlinked workspace roots such as macOS `/var` →
    /// `/private/var`) against the deepest containing open workspace, returning `(root, target)`
    /// anchored under that workspace's `root_path` so file-tree keys and editor paths match.
    fn resolve_in_open_workspace(&self, path: &Path) -> Option<(PathBuf, PathBuf)> {
        let find_direct = |target: &Path| {
            self.home
                .workspaces
                .iter()
                .filter(|w| w.is_open && target.starts_with(&w.root_path))
                .max_by_key(|w| w.root_path.as_os_str().len())
                .map(|w| (w.root_path.clone(), target.to_path_buf()))
        };
        let clean = file_tree::normalize_path(path);
        if let Some(found) = find_direct(&clean) {
            return Some(found);
        }
        let canon = std::fs::canonicalize(&clean).ok()?;
        if let Some(found) = find_direct(&canon) {
            return Some(found);
        }
        self.home
            .workspaces
            .iter()
            .filter(|w| w.is_open)
            .filter_map(|w| {
                let canon_root = std::fs::canonicalize(&w.root_path).ok()?;
                let rel = canon.strip_prefix(&canon_root).ok()?;
                Some((
                    canon_root.as_os_str().len(),
                    w.root_path.clone(),
                    w.root_path.join(rel),
                ))
            })
            .max_by_key(|(len, _, _)| *len)
            .map(|(_, root, target)| (root, target))
    }

    /// Shows the sidebar, recursively expands the containing open workspace down to `path`'s
    /// parent folder (stopping before any symlinked ancestor, since the tree never follows
    /// symlinks), and schedules a scroll to the row once loaded.
    pub fn reveal_file_in_sidebar(&mut self, path: &Path) {
        let Some((root, target)) = self.resolve_in_open_workspace(path) else {
            self.warn("This file is not inside an open workspace.");
            return;
        };
        if let Some((dirs, scroll_row)) = file_tree::reveal_plan(&root, &target) {
            self.sidebar_visible = true;
            self.tree.set_scroll_target(scroll_row);
            for dir in dirs {
                self.expand_dir(&dir);
            }
        }
    }

    /// Collapses every expanded folder in the sidebar file tree.
    pub fn collapse_file_tree(&mut self) {
        self.tree.collapse_all();
    }

    /// Re-reads every expanded folder (at most once per `running::POLL`) so files and folders
    /// created outside the tree show up; the old listing stays visible until the new one lands.
    /// A hidden sidebar is not re-read, and an unchanged listing is not sent.
    fn refresh_tree(&mut self) {
        if !self.sidebar_visible
            || self
                .tree_checked
                .is_some_and(|t| t.elapsed() < running::POLL)
        {
            return;
        }
        self.tree_checked = Some(Instant::now());
        for (path, shown) in self.tree.expanded() {
            let bridge = self.bridge.clone();
            self.rt.spawn_blocking(move || {
                let result = file_tree::read_listing(&path);
                if shown.is_none() || result.as_ref().ok() != shown.as_ref() {
                    bridge.send(UiMsg::DirListed { path, result });
                }
            });
        }
    }

    pub fn tree_action(&mut self, action: TreeAction) {
        match action {
            TreeAction::Toggle(path) => self.toggle_dir(&path),
            TreeAction::Open(path) => self.open_path(path),
            TreeAction::Reveal(dir) => logging::open_dir(&dir),
            TreeAction::GitChanges(dir) => self.open_git_changes_in(dir),
        }
    }

    // ----- background work -----

    /// Checks once on startup (in a detached thread so a slow request never delays quit)
    /// whether a newer release is published.
    pub fn check_for_updates(&self) {
        let bridge = self.bridge.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("xade-update-check".into())
            .spawn(move || {
                if let Some(status) = crate::settings::update::check_latest() {
                    bridge.send(UiMsg::UpdateChecked(status));
                }
            })
        {
            tracing::debug!(error = %e, "could not start update check thread");
        }
    }

    pub fn refresh_workspaces(&self) {
        let (reader, bridge, gen_counter) = (
            self.reader.clone(),
            self.bridge.clone(),
            self.workspaces_gen.clone(),
        );
        self.rt.spawn(async move {
            // Taken right before the read so generation order matches SQLite snapshot order.
            let generation = gen_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            match reader.list_workspaces().await {
                Ok(ws) => bridge.send(UiMsg::Workspaces(generation, ws)),
                Err(e) => read_failed(&bridge, "workspaces", &e),
            }
        });
    }

    /// Lists or searches sessions for the current scope, query and page.
    pub fn refresh_cards(&mut self) {
        self.home.generation += 1;
        let generation = self.home.generation;
        let (scope, origin, query, page) = (
            self.home.scope,
            self.home.origin,
            self.home.search.trim().to_string(),
            self.home.page,
        );
        let (writer, reader, bridge) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
        );
        self.rt.spawn(async move {
            xade_runtime::flush(&writer).await;
            let res = if query.is_empty() {
                reader
                    .list_sessions(scope, origin, page, home::PAGE_SIZE)
                    .await
            } else {
                reader
                    .search(scope, origin, query, page, home::PAGE_SIZE)
                    .await
            };
            match res {
                Ok(page) => bridge.send(UiMsg::Cards { generation, page }),
                Err(e) => read_failed(&bridge, "sessions", &e),
            }
        });
    }

    /// Lists or searches every session for the picker's query.
    pub fn refresh_picker(&mut self) {
        let Some(picker) = &self.picker else { return };
        self.picker_generation += 1;
        let generation = self.picker_generation;
        let query = picker.query.trim().to_string();
        let (reader, bridge) = (self.reader.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            let size = session_picker::PAGE_SIZE;
            let res = if query.is_empty() {
                reader.list_sessions(None, None, 0, size).await
            } else {
                reader.search(None, None, query, 0, size).await
            };
            match res {
                Ok(page) => bridge.send(UiMsg::PickerCards { generation, page }),
                Err(e) => read_failed(&bridge, "sessions", &e),
            }
        });
    }

    fn load_saved_quota(&self) {
        let (reader, bridge) = (self.reader.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            match reader.load_quota().await {
                Ok(q) => bridge.send(UiMsg::SavedQuota(q)),
                Err(e) => read_failed(&bridge, "usage limits", &e),
            }
        });
    }

    /// Imports every provider's history; one run at a time, finished by the `ImportDone` that
    /// leaves no provider pending.
    pub fn start_import(&mut self) {
        if self.home.importing {
            return;
        }
        self.home.importing = self.cmd_tx.send(ManagerCmd::Import).is_ok();
    }

    /// Imports one provider's history, e.g. once it became available; the manager runs it after
    /// any read of that provider already going.
    fn import_provider(&mut self, id: ProviderId) {
        if self.cmd_tx.send(ManagerCmd::ImportProvider(id)).is_ok() {
            self.home.importing = true;
        }
    }

    /// The Refresh button: re-checks the providers that failed (so a fresh login shows without a
    /// restart), imports every provider's history now and re-reads the lists, the running
    /// sessions included, without waiting for their timers.
    pub fn refresh_sessions(&mut self) {
        self.recheck_providers();
        self.start_import();
        self.refresh_workspaces();
        self.refresh_cards();
        self.running_checked = None;
    }

    /// Asks each available provider for its quota every `QUOTA_POLL` and after its turns; one ask
    /// per provider in flight. Providers that report quota in events answer with nothing.
    fn poll_provider_quota(&mut self) {
        for p in self.providers.clone() {
            let id = p.id();
            let due = self
                .quota_checked
                .get(&id)
                .is_none_or(|t| t.elapsed() >= QUOTA_POLL);
            if !due || self.quota_inflight.contains(&id) || !self.available(id) {
                continue;
            }
            self.quota_checked.insert(id, Instant::now());
            self.quota_inflight.insert(id);
            let bridge = self.bridge.clone();
            self.rt
                .spawn_blocking(move || bridge.send(UiMsg::ProviderQuota(id, p.quota())));
        }
    }

    /// Polls running sessions every `running::POLL`; one poll in flight at a time.
    fn poll_running(&mut self) {
        let due = self
            .running_checked
            .is_none_or(|t| t.elapsed() >= running::POLL);
        if !due || self.running_inflight {
            return;
        }
        if self.providers.is_empty() {
            return;
        }
        let providers = self.providers.clone();
        self.running_checked = Some(Instant::now());
        self.running_inflight = true;
        let live = self.live_provider_ids();
        let jobs: Vec<running::TranscriptJob> = self
            .sessions
            .values()
            .filter(|vm| live_status(&vm.status))
            .filter_map(|vm| {
                Some(running::TranscriptJob {
                    id: vm.session.id,
                    provider_session_id: vm.session.provider_session_id.clone()?,
                    path: vm.sync.transcript.path.clone(),
                })
            })
            .collect();
        let bridge = self.bridge.clone();
        let last = self.running_last.clone();
        self.rt.spawn_blocking(move || {
            let found = providers
                .iter()
                .flat_map(|p| p.running_sessions())
                .collect();
            let list = running::exclude_own(found, &live, running::is_own_process);
            let transcripts = running::stat_transcripts(jobs);
            let unchanged = (&list, &transcripts) == (&last.0, &last.1);
            let msg = UiMsg::Running { list, transcripts };
            if unchanged {
                bridge.send_silent(msg);
            } else {
                bridge.send(msg);
            }
        });
    }

    /// Provider session ids Xade runs itself: its live sessions and its fork snapshot turns.
    fn live_provider_ids(&self) -> HashSet<String> {
        self.sessions
            .values()
            .filter(|vm| live_status(&vm.status))
            .filter_map(|vm| vm.session.provider_session_id.clone())
            .chain(self.throwaways.iter().cloned())
            .collect()
    }

    /// Stores a poll: the fork state of Xade's live sessions, the other sessions as running
    /// elsewhere, and a queued re-import when that set changed.
    fn on_running(&mut self, list: Vec<RunningSession>, transcripts: Vec<running::TranscriptStat>) {
        self.running_inflight = false;
        self.running_last = (list.clone(), transcripts.clone());
        let own = self.live_provider_ids();
        for vm in self.sessions.values_mut() {
            vm.sync.elsewhere = running::elsewhere(
                vm.session.provider_session_id.as_deref(),
                live_status(&vm.status),
                &list,
            )
            .map(|r| r.location.clone());
        }
        for t in transcripts {
            if let Some(vm) = self.sessions.get_mut(&t.id) {
                vm.sync.transcript.path = t.path;
                vm.sync.transcript.mtime = t.mtime;
            }
        }
        let next: HashMap<String, RunningSession> = list
            .into_iter()
            .filter(|r| !own.contains(&r.provider_session_id))
            .map(|r| (r.provider_session_id.clone(), r))
            .collect();
        let changed =
            next.len() != self.running.len() || next.keys().any(|k| !self.running.contains_key(k));
        // The first poll is the baseline; startup already imports.
        if changed {
            tracing::info!(running = next.len(), "running sessions changed");
        }
        if changed && self.running_polled {
            self.running_import_due = true;
        }
        self.running_polled = true;
        self.running = next;
    }

    /// Closes a session and reopens it once an import has brought in what other processes wrote.
    pub fn reload_session(&mut self, id: SessionId) {
        self.close_session(id);
        self.reloading.insert(id);
        self.start_import();
    }

    /// Runs the queued re-import once the 30 s gap has passed and no import is in flight.
    fn run_due_import(&mut self) {
        let gap_over = self
            .running_import_at
            .is_none_or(|t| t.elapsed() >= RUNNING_IMPORT_GAP);
        if self.running_import_due && !self.home.importing && gap_over {
            self.running_import_due = false;
            self.running_import_at = Some(Instant::now());
            self.start_import();
        }
    }

    /// The process running this session outside Xade, unless Xade has it live itself.
    pub fn running_for(&self, card: &SessionCard) -> Option<&RunningSession> {
        let id = card.session_id()?;
        if self.is_live(id) {
            return None;
        }
        self.running.get(card.provider_session_id.as_deref()?)
    }

    /// Opens a card's session or multi-session, asking first when a standalone session is running
    /// elsewhere.
    pub fn request_open(&mut self, card: &SessionCard, background: bool) {
        match card.target {
            xade_store::CardTarget::Session(id) => match self.running_for(card) {
                Some(r) => {
                    self.pending_open = Some(PendingOpen {
                        id,
                        location: r.location.clone(),
                        background,
                    });
                }
                None => self.open_confirmed(id, background),
            },
            xade_store::CardTarget::Multi(mid) => {
                if background {
                    self.open_multi_session_background(mid);
                } else {
                    self.open_multi_session(mid);
                }
            }
        }
    }

    /// Asks for confirmation before deleting a card's session or multi-session.
    pub fn request_delete(&mut self, card: &SessionCard) {
        let target = match card.target {
            xade_store::CardTarget::Session(id) => PendingDeleteTarget::Session(id),
            xade_store::CardTarget::Multi(id) => PendingDeleteTarget::Multi(id),
        };
        self.pending_delete = Some(PendingDelete {
            target,
            title: card.title.clone(),
            provider: card.provider_id,
        });
    }

    pub fn provider_models(&self, id: ProviderId) -> Vec<ModelOption> {
        self.provider(id).map_or_else(Vec::new, |p| p.models())
    }

    pub fn provider_default_model(&self, id: ProviderId) -> String {
        self.provider(id)
            .map_or_else(|| "default".into(), |p| p.default_model())
    }

    pub fn model_effort_levels(&self, id: ProviderId, model_id: &str) -> Vec<Effort> {
        let Some(p) = self.provider(id) else {
            return vec![Effort::Default];
        };
        let mut levels = vec![Effort::Default];
        if let Some(m) = p.models().into_iter().find(|m| m.id == model_id) {
            for e in m.effort_levels {
                if !levels.contains(&e) {
                    levels.push(e);
                }
            }
        } else {
            for e in p.effort_levels() {
                if !levels.contains(&e) {
                    levels.push(e);
                }
            }
        }
        levels
    }

    /// Opens the "New Multi-Session" dialog for the currently selected workspace.
    pub fn open_multi_create(&mut self) {
        // Another Xade window may have saved teams since the list was read.
        self.list_teams();
        let Some(ws_id) = self.home.scope else {
            return;
        };
        let Some(cwd) = self
            .home
            .workspaces
            .iter()
            .find(|w| w.id == ws_id && w.is_open)
            .map(|w| w.root_path.clone())
        else {
            return;
        };
        self.multi_create = MultiCreateState::default_for(self, ws_id, cwd);
    }

    /// Opens the multi-session dialog pre-filled from an existing single session.
    pub fn open_promote_multi(&mut self, session_id: SessionId) {
        let Some(vm) = self.sessions.get(&session_id) else {
            return;
        };
        self.multi_create = MultiCreateState::from_session(self, vm);
    }

    /// Opens a stored multi-session and focuses its composite window.
    pub fn open_multi_session(&mut self, id: MultiSessionId) {
        self.background_multi.remove(&id);
        if !self.multi_sessions.contains_key(&id) {
            let _ = self.cmd_tx.send(ManagerCmd::OpenMulti { multi_id: id });
        }
        self.focus(WindowKind::MultiSession(id));
    }

    /// Opens a stored multi-session as a window without leaving Home.
    pub fn open_multi_session_background(&mut self, id: MultiSessionId) {
        if self.multi_sessions.contains_key(&id) {
            self.add_window(WindowKind::MultiSession(id));
        } else if self.background_multi.insert(id) {
            let _ = self.cmd_tx.send(ManagerCmd::OpenMulti { multi_id: id });
        }
    }

    pub fn close_multi_session(&mut self, id: MultiSessionId) {
        let _ = self.cmd_tx.send(ManagerCmd::CloseMulti { multi_id: id });
        self.drop_multi_session(id);
    }

    fn drop_multi_session(&mut self, id: MultiSessionId) {
        self.background_multi.remove(&id);
        self.restoring.remove(&Saved::MultiSession(id));
        if let Some(vm) = self.multi_sessions.remove(&id) {
            for sid in vm.member_ids {
                self.sessions.remove(&sid);
            }
        }
        self.drop_window(WindowKind::MultiSession(id));
    }

    pub fn rename_multi_session(&mut self, id: MultiSessionId, title: String) {
        let title = title.trim().to_string();
        let Some(vm) = self.multi_sessions.get_mut(&id) else {
            return;
        };
        if title.is_empty() || vm.multi.title == title {
            return;
        }
        vm.multi.title.clone_from(&title);
        for card in self
            .home
            .cards
            .iter_mut()
            .filter(|c| c.multi_id() == Some(id))
        {
            card.title.clone_from(&title);
        }
        let _ = self.cmd_tx.send(ManagerCmd::RenameMulti {
            multi_id: id,
            title,
        });
    }

    pub fn open_confirmed(&mut self, id: SessionId, background: bool) {
        if background {
            self.open_session_background(id);
        } else {
            self.open_session(id);
        }
    }

    /// Once per run, when every startup check has reported: opens the guide if none passed, or
    /// (once the first import is done) if the store holds no session at all, as on a new install.
    fn offer_guide(&mut self) {
        if self.guide_offered || !self.home.pending.is_empty() {
            return;
        }
        if !self.any_available() {
            self.guide_offered = true;
            self.open_guide();
        } else if self.first_import_done && !self.home.importing {
            self.guide_offered = true;
            self.check_no_sessions();
        }
    }

    /// Sends `UiMsg::NoSessions` when no session exists in any workspace or origin.
    fn check_no_sessions(&self) {
        let (writer, reader, bridge) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
        );
        self.rt.spawn(async move {
            xade_runtime::flush(&writer).await;
            match reader.list_sessions(None, None, 0, 1).await {
                Ok(page) if page.total == 0 => bridge.send(UiMsg::NoSessions),
                Ok(_) => {}
                Err(e) => read_failed(&bridge, "sessions", &e),
            }
        });
    }

    pub fn open_guide(&mut self) {
        self.guide.get_or_insert_with(GuideVm::default);
        self.focus(WindowKind::Guide);
    }

    pub fn close_guide(&mut self) {
        self.guide = None;
        self.drop_window(WindowKind::Guide);
    }

    /// Re-runs every failed preflight, showing those providers as checking until they report.
    pub fn recheck_providers(&mut self) {
        let failed: Vec<_> = self
            .providers
            .iter()
            .map(|p| p.id())
            .filter(|id| !self.available(*id) && !self.home.pending.contains(id))
            .collect();
        for id in failed {
            self.retry_preflight(id);
        }
    }

    /// Re-runs only `id`'s preflight, off the UI thread.
    pub fn retry_preflight(&mut self, id: ProviderId) {
        self.home.pending.insert(id);
        let (provider, bridge) = (self.provider(id).cloned(), self.bridge.clone());
        self.rt.spawn_blocking(move || {
            if let Some(p) = provider {
                bridge.send(UiMsg::Preflight(id, p.preflight()));
            }
        });
    }

    fn provider(&self, id: ProviderId) -> Option<&Arc<dyn AgentProvider>> {
        self.providers.iter().find(|p| p.id() == id)
    }

    /// The provider's name for messages; the id has no name of its own.
    pub fn provider_name(&self, id: ProviderId) -> &'static str {
        self.provider(id).map_or("Provider", |p| p.display_name())
    }

    /// Whether `id` passed its preflight (not one still running in the background).
    pub fn available(&self, id: ProviderId) -> bool {
        !self.home.pending.contains(&id)
            && matches!(self.home.preflight.get(&id), None | Some(Ok(())))
    }

    pub fn any_available(&self) -> bool {
        self.providers.iter().any(|p| self.available(p.id()))
    }

    /// Why `id` failed its preflight, or `None` when it did not.
    pub fn preflight_error(&self, id: ProviderId) -> Option<String> {
        self.home
            .preflight
            .get(&id)?
            .as_ref()
            .err()
            .map(|e| e.to_string())
    }

    /// `preflight_error` naming the provider, or `None` when it is available.
    pub fn unavailable_text(&self, id: ProviderId) -> Option<String> {
        let err = self.preflight_error(id)?;
        Some(format!(
            "{} is not available: {err}",
            self.provider_name(id)
        ))
    }

    /// Providers whose CLI is installed and whose preflight is done.
    pub fn visible_providers(&self) -> Vec<ProviderId> {
        self.providers
            .iter()
            .filter(|p| {
                !self.home.pending.contains(&p.id())
                    && !matches!(
                        self.home.preflight.get(&p.id()),
                        Some(Err(ProviderError::NotInstalled))
                    )
            })
            .map(|p| p.id())
            .collect()
    }

    /// Whether enough startup state has finished to choose a provider for a deferred
    /// `xade <path>` session without waiting on lower-priority pending providers.
    fn ready_for_new_session(&self) -> bool {
        if self.home.provider_pick.is_some_and(|p| self.available(p)) {
            return true;
        }
        if !self.last_provider_loaded {
            return false;
        }
        if self.home.pending.is_empty() {
            return true;
        }
        if let Some(last) = self.home.last_provider {
            if self.available(last) {
                return true;
            }
            if self.home.pending.contains(&last) {
                return false;
            }
        }
        self.providers
            .iter()
            .map(|p| p.id())
            .find(|id| self.home.pending.contains(id) || self.available(*id))
            .is_some_and(|id| self.available(id))
    }

    fn maybe_create_deferred_session(&mut self) {
        if self.ready_for_new_session() {
            if let Some(ws_id) = self.deferred_new_session.take() {
                self.new_session_in(ws_id);
            }
        }
    }

    /// The providers a new session can use, in the app's provider order.
    pub fn selectable_providers(&self) -> Vec<ProviderId> {
        let mut ids: Vec<_> = self.providers.iter().map(|p| p.id()).collect();
        ids.retain(|p| self.available(*p));
        ids
    }

    /// The provider the next new session uses: the user's pick, else the latest Xade
    /// session's, else the first available one. `None` when none is available.
    pub fn new_provider(&self) -> Option<ProviderId> {
        let ids = self.selectable_providers();
        let usable = |p: &ProviderId| ids.contains(p);
        self.home
            .provider_pick
            .filter(usable)
            .or(self.home.last_provider.filter(usable))
            .or_else(|| ids.first().copied())
    }

    fn load_last_provider(&self) {
        let (reader, bridge) = (self.reader.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            match reader.last_provider().await {
                Ok(p) => bridge.send(UiMsg::LastProvider(p)),
                Err(e) => {
                    read_failed(&bridge, "last provider", &e);
                    bridge.send(UiMsg::LastProvider(None));
                }
            }
        });
    }

    /// The provider of a session the UI already knows (open, or on the current Home page).
    fn provider_of(&self, id: SessionId) -> Option<ProviderId> {
        self.sessions
            .get(&id)
            .map(|vm| vm.session.provider_id)
            .or_else(|| {
                self.home
                    .cards
                    .iter()
                    .find(|c| c.session_id() == Some(id))
                    .map(|c| c.provider_id)
            })
    }

    /// Warns and returns true when session `id`'s provider is known and unavailable. A session
    /// whose provider is not known yet (a restored window) opens dormant and fails on Send.
    fn blocked_by_provider(&mut self, id: SessionId) -> bool {
        let Some(text) = self.provider_of(id).and_then(|p| self.unavailable_text(p)) else {
            return false;
        };
        self.warn(text);
        true
    }

    pub fn add_directory(&self) {
        let (writer, reader, bridge, gen_counter) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
            self.workspaces_gen.clone(),
        );
        self.rt.spawn(async move {
            let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            add_workspace(
                &writer,
                &reader,
                &bridge,
                folder.path().to_path_buf(),
                &gen_counter,
            )
            .await;
        });
    }

    /// The guide's last step: pick a folder, then `open_folder` it.
    pub fn open_chosen_folder(&self) {
        let (writer, reader, bridge, gen_counter) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
            self.workspaces_gen.clone(),
        );
        self.rt.spawn(async move {
            let Some(folder) = rfd::AsyncFileDialog::new().pick_folder().await else {
                return;
            };
            let root = folder.path().to_path_buf();
            if let Some((generation, id, ws)) =
                add_workspace(&writer, &reader, &bridge, root, &gen_counter).await
            {
                bridge.send(UiMsg::OpenWorkspace(generation, id, ws));
            }
        });
    }

    /// `xade <path>`: adds the folder like Add Directory, then selects it and starts a session.
    fn open_folder(&self, root_path: PathBuf) {
        let (writer, reader, bridge, gen_counter) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
            self.workspaces_gen.clone(),
        );
        self.rt.spawn(async move {
            if let Some((generation, id, ws)) =
                add_workspace(&writer, &reader, &bridge, root_path, &gen_counter).await
            {
                bridge.send(UiMsg::OpenWorkspace(generation, id, ws));
            } else {
                bridge.send(UiMsg::OpenWorkspaceFailed);
            }
        });
    }

    /// Takes a workspace out of the sidebar; its sessions stay on Home.
    pub fn close_workspace(&mut self, id: WorkspaceId) {
        if self.home.scope == Some(id) {
            self.home.scope = None;
            self.home.page = 0;
            self.refresh_cards();
        }
        let (writer, reader, bridge, gen_counter) = (
            self.writer.clone(),
            self.reader.clone(),
            self.bridge.clone(),
            self.workspaces_gen.clone(),
        );
        self.rt.spawn(async move {
            if let Err(e) = writer.send(WriteOp::CloseWorkspace(id)) {
                let report = ErrorReport::new("Could not close the workspace", e.to_string());
                return bridge.send(UiMsg::Report(report));
            }
            xade_runtime::flush(&writer).await;
            // Taken after the flush, right before the read, so generation order matches snapshot order.
            let generation = gen_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            match reader.list_workspaces().await {
                Ok(ws) => bridge.send(UiMsg::Workspaces(generation, ws)),
                Err(e) => read_failed(&bridge, "workspaces", &e),
            }
        });
    }

    /// At most one run per directory; a request during a run triggers one more afterwards.
    fn refresh_git(&mut self, dir: PathBuf) {
        if !self.git_inflight.insert(dir.clone()) {
            self.git_stale.insert(dir);
            return;
        }
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let state = git_status(&dir).await;
            bridge.send(UiMsg::App(Box::new(AppEvent {
                session_id: None,
                kind: AppEventKind::Git { dir, state },
            })));
        });
    }

    // ----- git changes modal -----

    /// Opens the modal over the active directory's uncommitted changes.
    pub fn open_git_changes(&mut self) {
        if let Some(dir) = self.active_dir() {
            self.open_git_changes_in(dir);
        }
    }

    /// Opens the modal over the uncommitted changes at or below `dir`.
    pub fn open_git_changes_in(&mut self, dir: PathBuf) {
        self.git_modal = Some(crate::workspace::git::modal::GitModal::new(dir));
        self.refresh_git_changes();
    }

    /// Lists the changed files again; the selected file's diff follows once they arrive.
    pub fn refresh_git_changes(&mut self) {
        let Some(modal) = self.git_modal.as_mut() else {
            return;
        };
        self.git_list_gen = self.git_list_gen.wrapping_add(1);
        self.git_diff_gen = self.git_diff_gen.wrapping_add(1);
        let generation = self.git_list_gen;
        modal.state = crate::workspace::git::modal::LoadState::Loading;
        modal.diff = None;
        let (dir, bridge) = (modal.dir.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            let result = crate::workspace::git::changes::list(&dir).await;
            bridge.send(UiMsg::GitChanges {
                generation,
                dir,
                result,
            });
        });
    }

    fn on_git_changes(
        &mut self,
        generation: u64,
        dir: &Path,
        result: Result<
            crate::workspace::git::changes::Changes,
            crate::workspace::git::changes::ListError,
        >,
    ) {
        if generation != self.git_list_gen {
            return;
        }
        let Some(modal) = self.git_modal.as_mut().filter(|m| m.dir == dir) else {
            return;
        };
        let next = modal.apply_changes(result);
        if let Some(rel) = next {
            self.select_git_file(rel);
        }
    }

    /// Selects a file in the git modal and loads its diff off the UI thread.
    pub fn select_git_file(&mut self, rel: String) {
        let Some(modal) = self.git_modal.as_mut() else {
            return;
        };
        let Some((top, base, file)) = modal.lookup_file(&rel) else {
            return;
        };
        self.git_diff_gen = self.git_diff_gen.wrapping_add(1);
        let generation = self.git_diff_gen;
        modal.selected = Some(rel.clone());
        modal.diff = None;
        let (dir, bridge) = (modal.dir.clone(), self.bridge.clone());
        self.rt.spawn(async move {
            let result = crate::workspace::git::changes::diff(&top, &base, &file).await;
            bridge.send(UiMsg::GitDiff {
                generation,
                dir,
                rel,
                result,
            });
        });
    }

    // ----- actions -----

    pub fn new_session(&mut self) {
        if let Some(ws_id) = self.home.scope {
            self.new_session_in(ws_id);
        }
    }

    pub(crate) fn new_session_in(&mut self, ws_id: WorkspaceId) {
        let Some(provider_id) = self.new_provider() else {
            return;
        };
        self.new_session_with(ws_id, provider_id, None);
    }

    /// A new chat on a Local model, in the selected folder or else the first open one. `false`
    /// when there is no folder or Local is not ready, after saying why.
    pub(crate) fn new_local_chat(&mut self, model_id: String) -> bool {
        if !self.available(ProviderId::Local) {
            self.warn("Local is still checking; try again in a moment.");
            return false;
        }
        let ws = self.home.scope.or_else(|| {
            self.home
                .workspaces
                .iter()
                .find(|w| w.is_open)
                .map(|w| w.id)
        });
        let Some(ws_id) = ws else {
            self.warn("Open a folder first to start a Local chat.");
            return false;
        };
        self.new_session_with(ws_id, ProviderId::Local, Some(model_id));
        true
    }

    /// Creates a session in `ws_id` on `provider_id`: on `model` if given, else with the model,
    /// effort and Auto mode of the last one of that provider, across restarts.
    fn new_session_with(
        &mut self,
        ws_id: WorkspaceId,
        provider_id: ProviderId,
        model: Option<String>,
    ) {
        let Some(provider) = self.provider(provider_id) else {
            return;
        };
        let Some(ws) = self.home.workspaces.iter().find(|w| w.id == ws_id) else {
            return;
        };
        let (cmd_tx, reader) = (self.cmd_tx.clone(), self.reader.clone());
        let (cwd, default_model) = (ws.root_path.clone(), provider.default_model());
        let (models, levels) = (provider.models(), provider.effort_levels());
        self.rt.spawn(async move {
            let last = reader
                .last_model_choice(provider_id)
                .await
                .unwrap_or_else(|e| {
                    tracing::warn!(error = %e, "could not read the last model choice");
                    None
                });
            let (model_id, effort, auto_mode) = match (model, last) {
                (Some(model), last) => {
                    (model, xade_core::Effort::Default, last.is_some_and(|l| l.2))
                }
                (None, last) => last.unwrap_or((default_model, xade_core::Effort::Default, false)),
            };
            let supported = composer::effort_choices(&models, &model_id, &levels);
            let effort = if supported.contains(&effort) {
                effort
            } else {
                xade_core::Effort::Default
            };
            let _ = cmd_tx.send(ManagerCmd::Create {
                workspace_id: ws_id,
                cwd,
                provider: provider_id,
                model_id,
                effort,
                auto_mode,
            });
        });
    }

    /// Opens a stored session (spawning it when not live) and shows it.
    pub fn open_session(&mut self, id: SessionId) {
        if self.blocked_by_provider(id) {
            return;
        }
        self.background.remove(&id);
        if !self.is_live(id) {
            let _ = self.cmd_tx.send(ManagerCmd::Open { session_id: id });
        }
        self.focus(WindowKind::Session(id));
    }

    /// Opens a stored session as a window without leaving the current view (Cmd+click on Home).
    pub fn open_session_background(&mut self, id: SessionId) {
        if self.blocked_by_provider(id) {
            return;
        }
        if self.is_live(id) {
            self.add_window(WindowKind::Session(id));
        } else if self.background.insert(id) {
            let _ = self.cmd_tx.send(ManagerCmd::Open { session_id: id });
        }
    }

    fn is_live(&self, id: SessionId) -> bool {
        self.sessions
            .get(&id)
            .is_some_and(|vm| live_status(&vm.status))
    }

    pub fn window_exists(&self, kind: WindowKind) -> bool {
        match kind {
            WindowKind::Session(id) => self.sessions.contains_key(&id),
            WindowKind::MultiSession(id) => self.multi_sessions.contains_key(&id),
            WindowKind::Editor(id) => self.editors.map.contains_key(&id),
            WindowKind::Guide => self.guide.is_some(),
        }
    }

    fn add_window(&mut self, kind: WindowKind) {
        if !self.open_windows.contains(&kind) {
            // The guide has done its job once a chat opens.
            let chat = matches!(kind, WindowKind::Session(_) | WindowKind::MultiSession(_));
            if chat && self.guide.take().is_some() {
                self.open_windows.retain(|k| *k != WindowKind::Guide);
                if self.focused == Some(WindowKind::Guide) {
                    self.focused = Some(kind);
                }
            }
            self.open_windows.push(kind);
            self.maximized = None;
            self.tiling.retile();
            self.save_windows();
        }
    }

    /// Reopens the windows saved by the last plain launch (tiled, in order) and keeps saving.
    /// With no working provider nothing reopens and nothing is saved, so the list survives;
    /// with `restore_windows` off nothing reopens and the saved list is emptied on the next change.
    fn restore_windows(&mut self, file: PathBuf) {
        if !self.any_available() {
            // A provider still checking may make it possible once it reports.
            if !self.home.pending.is_empty() {
                self.deferred_restore_has_saved =
                    self.config.restore_windows && !crate::windows::saved::load(&file).is_empty();
                self.deferred_restore = Some(file);
            }
            return;
        }
        self.deferred_restore_has_saved = false;
        let saved = crate::windows::saved::load(&file);
        self.windows_file = Some(file);
        let reopen = self.config.restore_windows;
        for w in saved.iter().filter(|_| reopen) {
            self.restoring.insert(w.clone());
            match w {
                Saved::Session(id) => self.open_session(*id),
                Saved::MultiSession(id) => self.open_multi_session(*id),
                Saved::File(path) => self.open_path(path.clone()),
            }
        }
        self.windows_saved = saved;
    }

    /// Writes the open windows when they changed (unsaved new files are not kept).
    fn save_windows(&mut self) {
        let Some(file) = self.windows_file.clone() else {
            return;
        };
        let now: Vec<Saved> = self
            .open_windows
            .iter()
            .filter(|_| self.config.restore_windows)
            .filter_map(|k| match k {
                WindowKind::Session(id) => Some(Saved::Session(*id)),
                WindowKind::MultiSession(id) => Some(Saved::MultiSession(*id)),
                WindowKind::Editor(id) => self.editors.map.get(id)?.path.clone().map(Saved::File),
                WindowKind::Guide => None,
            })
            .collect();
        if now == self.windows_saved {
            return;
        }
        self.windows_saved = now.clone();
        crate::windows::saved::save_later(&self.rt, file, now);
    }

    pub fn focus(&mut self, kind: WindowKind) {
        self.add_window(kind);
        self.focused = Some(kind);
        self.raise = Some(kind);
        self.view = View::Workspace;
    }

    /// The focused window when it is a live session.
    pub(crate) fn focused_session(&self) -> Option<SessionId> {
        self.focused
            .and_then(WindowKind::session)
            .filter(|id| self.sessions.contains_key(id))
    }

    /// The focused window when it is an open multi-session.
    pub(crate) fn focused_multi_session(&self) -> Option<MultiSessionId> {
        match self.focused {
            Some(WindowKind::MultiSession(id)) if self.multi_sessions.contains_key(&id) => Some(id),
            _ => None,
        }
    }

    pub fn close_session(&mut self, id: SessionId) {
        let _ = self.cmd_tx.send(ManagerCmd::Close { session_id: id });
        self.drop_session(id);
    }

    fn drop_session(&mut self, id: SessionId) {
        self.sessions.remove(&id);
        self.drop_window(WindowKind::Session(id));
    }

    fn drop_window(&mut self, kind: WindowKind) {
        // The shared cache keeps a viewer per drawn block (and Preview search ranges); clearing it
        // drops the closed window's entries, and open windows / an active find rebuild theirs.
        self.md_cache.clear_viewers();
        if let Some(f) = &mut self.find {
            f.invalidate();
        }
        self.open_windows.retain(|k| *k != kind);
        if self.maximized == Some(kind) {
            self.maximized = None;
        }
        self.tiling.retile();
        if self.focused == Some(kind) {
            self.focused = self.open_windows.last().copied();
        }
        if self.open_windows.is_empty() {
            self.view = View::Home;
        }
        self.save_windows();
    }

    // ----- editors -----

    /// Where file dialogs start: the selected workspace, else the focused session, else home.
    pub fn target_dir(&self) -> PathBuf {
        let selected = self
            .home
            .scope
            .and_then(|id| self.home.workspaces.iter().find(|w| w.id == id))
            .map(|w| w.root_path.clone());
        selected
            .or_else(|| {
                self.focused_session()
                    .and_then(|id| self.sessions.get(&id))
                    .map(|vm| vm.cwd.clone())
            })
            .or_else(|| {
                self.focused_multi_session()
                    .and_then(|id| self.multi_sessions.get(&id))
                    .map(|vm| vm.cwd.clone())
            })
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    /// Lists a session or multi-session folder's files in the background for `@` autocomplete.
    pub fn index_files_for(&mut self, target: WindowKind) {
        let root = match target {
            WindowKind::Session(id) => {
                let Some(vm) = self.sessions.get_mut(&id) else {
                    return;
                };
                vm.mention.files = crate::chat::mention::Files::Loading;
                vm.cwd.clone()
            }
            WindowKind::MultiSession(id) => {
                let Some(vm) = self.multi_sessions.get_mut(&id) else {
                    return;
                };
                vm.mention.files = crate::chat::mention::Files::Loading;
                vm.cwd.clone()
            }
            _ => return,
        };
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let listed =
                tokio::task::spawn_blocking(move || crate::chat::mention::list_files(&root)).await;
            match listed {
                Ok(files) => bridge.send(UiMsg::Files { target, files }),
                Err(e) => {
                    let report = ErrorReport::new("Could not list files", e.to_string());
                    bridge.send(UiMsg::Report(report));
                    bridge.send(UiMsg::Files {
                        target,
                        files: Vec::new(),
                    });
                }
            }
        });
    }

    /// Opens the file quick-open over the selected workspace, or every open one when none is
    /// selected, listing their files in the background.
    fn open_file_picker(&mut self) {
        let roots: Vec<(String, PathBuf)> = self
            .home
            .workspaces
            .iter()
            .filter(|w| w.is_open && self.home.scope.is_none_or(|id| id == w.id))
            .map(|w| (w.display_name.clone(), w.root_path.clone()))
            .collect();
        let paths: Vec<PathBuf> = roots.iter().map(|(_, p)| p.clone()).collect();
        self.file_picker = Some(FilePicker::new(roots, self.home.scope.is_some()));
        if paths.is_empty() {
            return;
        }
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let walk = paths.clone();
            let listed = tokio::task::spawn_blocking(move || {
                walk.iter()
                    .map(|p| crate::chat::mention::list_files(p))
                    .collect::<Vec<_>>()
            })
            .await;
            match listed {
                Ok(files) => bridge.send(UiMsg::PickerFiles {
                    roots: paths,
                    files,
                }),
                Err(e) => {
                    let report = ErrorReport::new("Could not list files", e.to_string());
                    bridge.send(UiMsg::Report(report));
                    bridge.send(UiMsg::PickerFiles {
                        files: vec![Vec::new(); paths.len()],
                        roots: paths,
                    });
                }
            }
        });
    }

    /// Encodes and saves a pasted clipboard image off the UI thread; it comes back as an
    /// `Attached` mention.
    pub fn attach_image_for(&self, target: WindowKind, image: std::sync::Arc<egui::ColorImage>) {
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let saved =
                tokio::task::spawn_blocking(move || crate::chat::attach::save_pasted_image(&image))
                    .await;
            match saved {
                Ok(Ok(path)) => bridge.send(UiMsg::Attached {
                    target,
                    paths: vec![path],
                }),
                Ok(Err(message)) => bridge.send(UiMsg::AttachFailed { target, message }),
                Err(e) => bridge.send(UiMsg::AttachFailed {
                    target,
                    message: format!("Could not save the image: {e}"),
                }),
            }
        });
    }

    /// A multi-file dialog starting in the session or multi-session folder; picks become mentions.
    pub fn attach_dialog_for(&self, target: WindowKind) {
        let dir = match target {
            WindowKind::Session(id) => self.sessions.get(&id).map(|vm| vm.cwd.clone()),
            WindowKind::MultiSession(id) => self.multi_sessions.get(&id).map(|vm| vm.cwd.clone()),
            _ => None,
        };
        let Some(dir) = dir else {
            return;
        };
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let Some(files) = rfd::AsyncFileDialog::new()
                .set_directory(dir)
                .pick_files()
                .await
            else {
                return;
            };
            let paths = files.iter().map(|f| f.path().to_path_buf()).collect();
            bridge.send(UiMsg::Attached { target, paths });
        });
    }

    pub fn new_editor(&mut self) {
        let id = self.editors.create(None, String::new());
        self.focus(WindowKind::Editor(id));
    }

    /// Cmd+O: a file dialog off the UI thread, then `open_path`.
    pub fn open_file_dialog(&self) {
        let (dir, bridge) = (self.target_dir(), self.bridge.clone());
        self.rt.spawn(async move {
            let Some(file) = rfd::AsyncFileDialog::new()
                .set_directory(dir)
                .pick_file()
                .await
            else {
                return;
            };
            bridge.send(UiMsg::FilePicked(file.path().to_path_buf()));
        });
    }

    fn on_file_opened(&mut self, path: PathBuf, content: Result<Box<editor::Loaded>, String>) {
        let restoring = self.restoring.remove(&Saved::File(path.clone()));
        // A window closed while its file was read waits for nothing.
        let Some(id) = self.editors.find_loading(&path) else {
            return;
        };
        match content {
            Ok(loaded) => {
                if let Some(vm) = self.editors.map.get_mut(&id) {
                    vm.finish_loading(*loaded);
                }
            }
            Err(e) => {
                self.close_editor(id);
                if restoring {
                    tracing::warn!(error = %e, "skipping a window that did not reopen");
                } else {
                    self.report(ErrorReport::new("Could not open the file", e));
                }
            }
        }
    }

    fn on_image_reloaded(&mut self, id: EditorId, result: Result<egui::ColorImage, String>) {
        let Some(vm) = self.editors.map.get_mut(&id) else {
            return;
        };
        match result {
            Ok(pixels) => vm.set_image(pixels),
            Err(e) => {
                if let Some(img) = vm.image.as_mut() {
                    img.reloading = false;
                }
                self.warn(e);
            }
        }
    }

    /// Writes the editor's text, asking for a path first when it has none or `as_new`.
    pub fn save_editor(&mut self, id: EditorId, as_new: bool, close_after: bool) {
        let dir = self.target_dir();
        let Some(vm) = self
            .editors
            .map
            .get_mut(&id)
            // A loading editor holds no text yet: saving it would empty the file.
            .filter(|vm| !vm.busy && !vm.loading && !vm.is_image())
        else {
            return;
        };
        vm.busy = true;
        vm.close_after_save = close_after;
        let (text, revision, name) = (vm.text.clone(), vm.revision, vm.title());
        let known = vm.path.clone().filter(|_| !as_new);
        let start = vm
            .path
            .as_deref()
            .and_then(|p| p.parent())
            .map_or(dir, |p| p.to_path_buf());
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let path = match known {
                Some(p) => p,
                None => {
                    let picked = rfd::AsyncFileDialog::new()
                        .set_directory(start)
                        .set_file_name(name)
                        .save_file()
                        .await;
                    match picked {
                        Some(f) => f.path().to_path_buf(),
                        None => {
                            let outcome = SaveOutcome::Cancelled;
                            bridge.send(UiMsg::Saved {
                                id,
                                revision,
                                outcome,
                            });
                            return;
                        }
                    }
                }
            };
            let target = path.clone();
            let written =
                tokio::task::spawn_blocking(move || editor::write_atomic(&target, &text)).await;
            let outcome = match written {
                Ok(Ok(())) => SaveOutcome::Saved(path),
                Ok(Err(e)) => SaveOutcome::Failed(e.to_string()),
                Err(e) => SaveOutcome::Failed(e.to_string()),
            };
            bridge.send(UiMsg::Saved {
                id,
                revision,
                outcome,
            });
        });
    }

    fn on_saved(&mut self, id: EditorId, revision: u64, outcome: SaveOutcome) {
        let Some(vm) = self.editors.map.get_mut(&id) else {
            return;
        };
        vm.busy = false;
        let close = std::mem::take(&mut vm.close_after_save);
        match outcome {
            SaveOutcome::Saved(path) => {
                if vm.revision == revision {
                    vm.dirty = false;
                }
                vm.disk_mtime = editor::mtime(&path);
                vm.disk_changed = false;
                vm.path = Some(path.clone());
                if close && !vm.dirty {
                    self.close_editor(id);
                }
                self.refresh_memory(&path);
            }
            SaveOutcome::Cancelled => {}
            SaveOutcome::Failed(e) => self.report(ErrorReport::new("Could not save the file", e)),
        }
    }

    /// Closes at once when clean; a dirty editor asks first.
    pub fn request_close_editor(&mut self, id: EditorId) {
        match self.editors.map.get(&id) {
            Some(vm) if vm.dirty => {
                self.editors.pending_close = Some(id);
                self.focus(WindowKind::Editor(id));
            }
            Some(_) => self.close_editor(id),
            None => {}
        }
    }

    fn close_editor(&mut self, id: EditorId) {
        self.editors.map.remove(&id);
        if self.editors.pending_close == Some(id) {
            self.editors.pending_close = None;
        }
        self.drop_window(WindowKind::Editor(id));
    }

    /// Draws the "Save changes?" modal while an editor waits to close.
    fn editor_modal(&mut self, ctx: &egui::Context) {
        let Some(id) = self.editors.pending_close else {
            return;
        };
        match self.editors.map.get(&id).map(|vm| vm.title()) {
            Some(name) => {
                if let Some(choice) = editor::close_modal(ctx, &name) {
                    self.resolve_close(id, choice);
                }
            }
            None => self.editors.pending_close = None,
        }
    }

    fn resolve_close(&mut self, id: EditorId, choice: CloseChoice) {
        self.editors.pending_close = None;
        match choice {
            CloseChoice::Save => self.save_editor(id, false, true),
            CloseChoice::DontSave => self.close_editor(id),
            CloseChoice::Cancel => {}
        }
    }

    /// Compares open files with disk every `DISK_POLL`, or at once when `force`. The stats and
    /// reads run off the UI thread and come back as `UiMsg::EditorsChecked`.
    fn check_editors(&mut self, ctx: &egui::Context, force: bool) {
        if self.editors.map.is_empty() {
            return;
        }
        ctx.request_repaint_after(editor::DISK_POLL);
        let due = self
            .editors
            .checked
            .is_none_or(|t| t.elapsed() >= editor::DISK_POLL);
        if !(due || force) || self.editors.checking {
            return;
        }
        self.editors.checked = Some(Instant::now());
        let mut jobs = Vec::new();
        for (&id, vm) in &mut self.editors.map {
            let Some(path) = vm.path.clone().filter(|_| !vm.busy && !vm.loading) else {
                continue;
            };
            let image = match vm.image.as_mut() {
                Some(img) if img.reloading => continue,
                Some(img) => {
                    img.reloading = true;
                    true
                }
                None => false,
            };
            jobs.push(editor::DiskJob {
                id,
                path,
                known: vm.disk_mtime,
                image,
                dirty: vm.dirty,
            });
        }
        if jobs.is_empty() {
            return;
        }
        self.editors.checking = true;
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let changed: Vec<_> = jobs.into_iter().filter_map(editor::check_disk).collect();
            if changed.is_empty() {
                bridge.send_silent(UiMsg::EditorsChecked(changed));
            } else {
                bridge.send(UiMsg::EditorsChecked(changed));
            }
        });
    }

    /// Applies what a disk poll found: clean text reloads, dirty text is flagged, images are
    /// re-decoded already. Skips files the editor has caught up with or is saving meanwhile.
    fn on_editors_checked(&mut self, changed: Vec<(EditorId, SystemTime, editor::DiskChange)>) {
        self.editors.checking = false;
        for img in self
            .editors
            .map
            .values_mut()
            .filter_map(|vm| vm.image.as_mut())
        {
            img.reloading = false;
        }
        for (id, mtime, change) in changed {
            let Some(vm) = self.editors.map.get_mut(&id) else {
                continue;
            };
            if vm.busy || vm.disk_mtime == Some(mtime) {
                continue;
            }
            match change {
                editor::DiskChange::Text { text: Ok(text) } if !vm.dirty => {
                    vm.apply_disk_text(text, Some(mtime));
                }
                editor::DiskChange::Text { text: Ok(_) }
                | editor::DiskChange::ChangedWhileDirty => {
                    vm.disk_changed = true;
                    vm.disk_mtime = Some(mtime);
                }
                editor::DiskChange::Text { text: Err(e) } => self.warn(e),
                editor::DiskChange::Image { pixels } => {
                    vm.disk_mtime = Some(mtime);
                    self.on_image_reloaded(id, pixels);
                }
            }
        }
    }

    /// The directory the status bar describes.
    pub fn active_dir(&self) -> Option<PathBuf> {
        if self.view == View::Workspace {
            match self.focused {
                Some(WindowKind::Session(id)) => {
                    if let Some(vm) = self.sessions.get(&id) {
                        return Some(vm.cwd.clone());
                    }
                }
                Some(WindowKind::MultiSession(id)) => {
                    if let Some(vm) = self.multi_sessions.get(&id) {
                        return Some(vm.cwd.clone());
                    }
                }
                Some(WindowKind::Editor(id)) => {
                    if let Some(vm) = self.editors.map.get(&id) {
                        let parent = vm.path.as_deref().and_then(|p| p.parent());
                        return Some(parent.map_or_else(|| self.target_dir(), PathBuf::from));
                    }
                }
                Some(WindowKind::Guide) | None => {}
            }
        }
        let ws = &self.home.workspaces;
        match self.home.scope {
            Some(id) => ws.iter().find(|w| w.id == id),
            None => ws.iter().find(|w| w.is_open),
        }
        .map(|w| w.root_path.clone())
    }

    pub fn workspace_name(&self, id: WorkspaceId) -> String {
        self.home
            .workspaces
            .iter()
            .find(|w| w.id == id)
            .map(|w| w.display_name.clone())
            .unwrap_or_default()
    }

    /// Open sessions (standalone and multi-session) in the workspace.
    pub fn live_count(&self, id: WorkspaceId) -> usize {
        let standalone = self
            .sessions
            .values()
            .filter(|vm| vm.session.multi_session_id.is_none() && vm.session.workspace_id == id)
            .count();
        let multi = self
            .multi_sessions
            .values()
            .filter(|mvm| mvm.multi.workspace_id == id)
            .count();
        standalone + multi
    }

    /// Whether `action` would do something now; the menu greys out the ones that would not.
    pub fn action_enabled(&self, action: Action) -> bool {
        let in_workspace = self.view == View::Workspace;
        let focused = self.focused.filter(|k| self.window_exists(*k));
        match action {
            Action::NewSession | Action::NewMultiSession => {
                self.home.scope.is_some() && self.new_provider().is_some()
            }
            Action::Save | Action::SaveAs => matches!(focused, Some(WindowKind::Editor(_))),
            Action::RevealInSidebar => {
                in_workspace
                    && matches!(
                        focused,
                        Some(WindowKind::Editor(id))
                            if self.editors.map.get(&id).is_some_and(|vm| vm.path.is_some())
                    )
            }
            Action::CollapseTree => self.tree.has_expanded(),
            Action::Find | Action::CloseWindow | Action::Maximize => {
                in_workspace && focused.is_some()
            }
            Action::NextWindow | Action::PrevWindow => {
                focused.is_some() && self.open_windows.len() > 1
            }
            Action::Retile => in_workspace && !self.open_windows.is_empty(),
            Action::ToggleView => in_workspace || !self.open_windows.is_empty(),
            Action::Stop => {
                let streaming = |vm: &SessionVm| vm.status == SessionStatus::Streaming;
                match (self.focused_session(), self.focused_multi_session()) {
                    (Some(id), _) => self.sessions.get(&id).is_some_and(streaming),
                    (None, Some(mid)) => self
                        .sessions
                        .values()
                        .any(|vm| vm.session.multi_session_id == Some(mid) && streaming(vm)),
                    (None, None) => false,
                }
            }
            Action::ToggleAuto => self
                .auto_target()
                .is_some_and(|id| self.sessions.contains_key(&id)),
            _ => true,
        }
    }

    /// The session Auto mode toggles: the focused one, or the member tab a multi-session shows.
    fn auto_target(&self) -> Option<SessionId> {
        self.focused_session().or_else(|| {
            let mid = self.focused_multi_session()?;
            match self.multi_sessions.get(&mid)?.active_tab {
                MultiTab::Member(sid) => Some(sid),
                MultiTab::Team => None,
            }
        })
    }

    /// Runs one shortcut. Actions that need a focused session do nothing without one.
    pub fn run_action(&mut self, action: Action) {
        let focused = self.focused_session();
        let focused_editor = match self.focused {
            Some(WindowKind::Editor(id)) if self.editors.map.contains_key(&id) => Some(id),
            _ => None,
        };
        let in_workspace = self.view == View::Workspace;
        match action {
            Action::NewSession => {
                if self.home.scope.is_none() {
                    self.warn("Select a workspace in the sidebar first.");
                } else {
                    self.new_session();
                }
            }
            Action::NewMultiSession => {
                if self.home.scope.is_none() {
                    self.warn("Select a workspace in the sidebar first.");
                } else if self.selectable_providers().is_empty() {
                    self.warn("No provider is available.");
                } else {
                    self.open_multi_create();
                }
            }
            Action::NewFile => self.new_editor(),
            Action::OpenFile => self.open_file_dialog(),
            Action::Save | Action::SaveAs => {
                if let Some(id) = focused_editor {
                    self.save_editor(id, action == Action::SaveAs, false);
                }
            }
            Action::OpenPicker => {
                if self.picker.take().is_none() {
                    self.picker = Some(PickerState::default());
                    self.refresh_picker();
                }
            }
            Action::SearchSessions => {
                self.view = View::Home;
                self.home.focus_search = true;
            }
            Action::Find => match (&mut self.find, self.focused) {
                (_, None) => self.warn("Focus a window to search in it."),
                (Some(f), _) => f.refocus(),
                (None, _) => self.find = Some(crate::workspace::find::FindState::new()),
            },
            Action::QuickOpen => {
                if self.file_picker.take().is_none() {
                    self.open_file_picker();
                }
            }
            Action::RevealInSidebar => {
                if let (true, Some(id)) = (in_workspace, focused_editor) {
                    match self.editors.map.get(&id).and_then(|vm| vm.path.clone()) {
                        Some(path) => self.reveal_file_in_sidebar(&path),
                        None => self.warn("Save this file before revealing it in the sidebar."),
                    }
                }
            }
            Action::CollapseTree => self.collapse_file_tree(),
            Action::Stop => {
                if let Some(vm) = focused.and_then(|id| self.sessions.get(&id)) {
                    if vm.status == SessionStatus::Streaming {
                        let _ = self.cmd_tx.send(ManagerCmd::Interrupt {
                            session_id: vm.session.id,
                        });
                    }
                } else if let Some(mid) = self.focused_multi_session() {
                    let _ = self
                        .cmd_tx
                        .send(ManagerCmd::InterruptMultiAll { multi_id: mid });
                }
            }
            Action::CloseWindow => {
                if let (true, Some(id)) = (in_workspace, focused) {
                    self.close_session(id);
                } else if let (true, Some(mid)) = (in_workspace, self.focused_multi_session()) {
                    self.close_multi_session(mid);
                } else if let (true, Some(id)) = (in_workspace, focused_editor) {
                    self.request_close_editor(id);
                } else if in_workspace && self.focused == Some(WindowKind::Guide) {
                    self.close_guide();
                }
            }
            Action::FocusWindow(n) => {
                let kind = self
                    .open_windows
                    .get(usize::from(n).saturating_sub(1))
                    .copied();
                if let Some(kind) = kind.filter(|k| self.window_exists(*k)) {
                    self.focus(kind);
                }
            }
            Action::NextWindow | Action::PrevWindow => {
                let n = self.open_windows.len();
                let at = self
                    .focused
                    .and_then(|f| self.open_windows.iter().position(|id| *id == f));
                if let (true, Some(at)) = (n > 1, at) {
                    let next = if action == Action::NextWindow {
                        (at + 1) % n
                    } else {
                        (at + n - 1) % n
                    };
                    self.focus(self.open_windows[next]);
                }
            }
            Action::Maximize => {
                if let (true, Some(kind)) = (
                    in_workspace,
                    self.focused.filter(|k| self.window_exists(*k)),
                ) {
                    self.maximized = (self.maximized != Some(kind)).then_some(kind);
                    self.tiling.retile();
                    self.raise = Some(kind);
                }
            }
            Action::ToggleSidebar => self.sidebar_visible = !self.sidebar_visible,
            Action::Retile => self.tiling.retile(),
            Action::ToggleView => {
                if in_workspace {
                    self.view = View::Home;
                    self.refresh_cards();
                } else if !self.open_windows.is_empty() {
                    self.view = View::Workspace;
                }
            }
            Action::ToggleAuto => {
                let target = self.auto_target();
                if let Some(vm) = target.and_then(|id| self.sessions.get_mut(&id)) {
                    vm.session.auto_mode = !vm.session.auto_mode;
                    let _ = self.cmd_tx.send(ManagerCmd::SetAutoMode {
                        session_id: vm.session.id,
                        on: vm.session.auto_mode,
                    });
                }
            }
            Action::Shortcuts => self.keymaps_open = !self.keymaps_open,
            #[cfg(debug_assertions)]
            Action::DebugPanic => panic!("forced panic (debug key)"),
            #[cfg(debug_assertions)]
            Action::DebugKillWriter => {
                let _ = self.writer.send(WriteOp::Poison);
            }
            Action::OpenSettings => self.open_settings(),
            // Handled by the composer and the modals themselves.
            Action::Send | Action::SendOther | Action::CloseModal => {}
        }
    }

    /// Reads this frame's shortcuts, before any widget can take the keys.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let now = Instant::now();
        self.chord.expire(now);
        let actions = ctx.input_mut(|i| keymap::poll(i, &mut self.chord, now));
        for action in actions {
            if self.teams_modal.is_none() {
                self.run_action(action);
            } else if action == Action::Save {
                // The dialog is on top: the shortcut saves there, and the rest wait.
                self.save_in_teams_modal();
            }
        }
        if let Some(left) = self.chord.remaining(now) {
            ctx.request_repaint_after(left);
        }
        let typed_help = ctx.input(|i| {
            i.events
                .iter()
                .any(|e| matches!(e, egui::Event::Text(t) if t == "?"))
        });
        if typed_help && self.teams_modal.is_none() && !ctx.egui_wants_keyboard_input() {
            self.keymaps_open = true;
        }
    }

    // ----- event folding -----

    pub(crate) fn on_msg(&mut self, msg: UiMsg) {
        match msg {
            UiMsg::App(ev) => self.on_app_event(*ev),
            UiMsg::Cards { generation, page } => {
                if generation == self.home.generation {
                    self.home.cards = page.items;
                    self.home.total = page.total;
                }
            }
            UiMsg::PickerCards { generation, page } => {
                if let Some(p) = self
                    .picker
                    .as_mut()
                    .filter(|_| generation == self.picker_generation)
                {
                    p.results = page.items;
                    p.selected = p.selected.min(p.results.len().saturating_sub(1));
                }
            }
            UiMsg::PickerFiles { roots, files } => {
                if let Some(p) = self.file_picker.as_mut().filter(|p| p.has_roots(&roots)) {
                    p.set_files(files);
                }
            }
            UiMsg::Running { list, transcripts } => self.on_running(list, transcripts),
            UiMsg::TurnBase { session, base } => {
                if let Some(vm) = self.sessions.get_mut(&session) {
                    // A turn too short to outlive its snapshot has no use for it.
                    if vm.turn_snapshotting {
                        vm.turn_base = base;
                    }
                }
            }
            UiMsg::TurnFiles {
                session,
                anchor,
                changes,
            } => {
                if let Some(vm) = self.sessions.get_mut(&session) {
                    if !changes.files.is_empty() {
                        vm.turn_files.insert(anchor, changes);
                    }
                }
            }
            UiMsg::Files { target, files } => match target {
                WindowKind::Session(id) => {
                    if let Some(vm) = self.sessions.get_mut(&id) {
                        vm.mention.set_files(files);
                    }
                }
                WindowKind::MultiSession(id) => {
                    if let Some(vm) = self.multi_sessions.get_mut(&id) {
                        vm.mention.set_files(files);
                    }
                }
                _ => {}
            },
            UiMsg::AttachFailed { target, message } => match target {
                WindowKind::Session(id) => {
                    if let Some(vm) = self.sessions.get_mut(&id) {
                        composer::set_attach_note(vm, message);
                    }
                }
                WindowKind::MultiSession(id) => {
                    if let Some(vm) = self.multi_sessions.get_mut(&id) {
                        vm.attach_note = Some((message, std::time::Instant::now()));
                    }
                }
                _ => {}
            },
            UiMsg::Attached { target, paths } => match target {
                WindowKind::Session(id) => {
                    if let Some(vm) = self.sessions.get_mut(&id) {
                        composer::insert_mentions(vm, &paths);
                    }
                }
                WindowKind::MultiSession(id) => {
                    if let Some(vm) = self.multi_sessions.get_mut(&id) {
                        let before = vm.input.len();
                        if let Some(msg) = composer::append_mentions(&mut vm.input, &vm.cwd, &paths)
                        {
                            vm.attach_note = Some((msg, std::time::Instant::now()));
                        }
                        if vm.input.len() > before {
                            vm.focus_input = true;
                        }
                    }
                }
                _ => {}
            },
            UiMsg::FilePicked(path) => self.open_path(path),
            UiMsg::FileOpened { path, content } => self.on_file_opened(path, content),
            UiMsg::Highlighted { id, done } => {
                if let Some(vm) = self.editors.map.get_mut(&id) {
                    vm.highlighted(*done);
                }
            }
            UiMsg::EditorsChecked(changed) => self.on_editors_checked(changed),
            UiMsg::ConfigChecked { mtime, loaded } => self.on_config_checked(mtime, loaded),
            UiMsg::DirListed { path, result } => self.tree.loaded(&path, result),
            UiMsg::UpdateChecked(status) => self.update_status = Some(status),
            UiMsg::GitChanges {
                generation,
                dir,
                result,
            } => self.on_git_changes(generation, &dir, result),
            UiMsg::GitDiff {
                generation,
                dir,
                rel,
                result,
            } => {
                if generation == self.git_diff_gen {
                    if let Some(m) = self.git_modal.as_mut().filter(|m| m.dir == dir) {
                        if m.selected.as_deref() == Some(rel.as_str()) {
                            m.diff = Some((rel, result));
                        }
                    }
                }
            }
            UiMsg::Saved {
                id,
                revision,
                outcome,
            } => self.on_saved(id, revision, outcome),
            UiMsg::Workspaces(generation, ws) => {
                if generation < self.applied_workspaces_gen {
                    return;
                }
                self.applied_workspaces_gen = generation;
                if self
                    .home
                    .scope
                    .is_some_and(|s| !ws.iter().any(|w| w.id == s && w.is_open))
                {
                    self.home.scope = None;
                }
                self.home.workspaces = ws;
            }
            UiMsg::OpenWorkspace(generation, id, ws) => {
                self.opening_initial_workspace = false;
                if generation >= self.applied_workspaces_gen {
                    self.applied_workspaces_gen = generation;
                    self.home.workspaces = ws;
                }
                self.home.scope = Some(id);
                self.home.page = 0;
                self.refresh_cards();
                if self.ready_for_new_session() {
                    self.new_session_in(id);
                } else {
                    self.deferred_new_session = Some(id);
                }
            }
            UiMsg::OpenWorkspaceFailed => {
                self.opening_initial_workspace = false;
            }
            UiMsg::Preflight(id, result) => {
                match &result {
                    Err(ProviderError::NotInstalled) => {
                        tracing::debug!(provider = ?id, "provider CLI not installed");
                    }
                    Err(e) => {
                        tracing::warn!(provider = ?id, error = %e, "provider preflight failed");
                    }
                    Ok(()) => {}
                }
                let recovered = result.is_ok() && !self.available(id);
                self.home.pending.remove(&id);
                self.home.preflight.insert(id, result);
                if recovered {
                    self.import_provider(id);
                    if let Some(file) = self.deferred_restore.take() {
                        self.deferred_restore_has_saved = false;
                        self.restore_windows(file);
                    }
                } else if self.home.pending.is_empty() {
                    self.deferred_restore_has_saved = false;
                }
                self.maybe_create_deferred_session();
                self.offer_guide();
            }
            UiMsg::Local(msg) => self.on_local_msg(msg),
            UiMsg::NoSessions => {
                if self.sessions.is_empty() && self.multi_sessions.is_empty() {
                    self.open_guide();
                }
            }
            UiMsg::ProviderQuota(id, result) => {
                self.quota_inflight.remove(&id);
                match result {
                    Ok(groups) => {
                        self.provider_quota.insert(id, groups);
                    }
                    // Keep what was shown; the next poll tries again.
                    Err(e) => tracing::warn!(provider = ?id, error = %e, "quota unavailable"),
                }
            }
            UiMsg::LastProvider(p) => {
                self.last_provider_loaded = true;
                self.home.last_provider = p;
                self.maybe_create_deferred_session();
            }
            UiMsg::Report(report) => self.report(report),
            UiMsg::Warn(message) => self.warn(message),
            UiMsg::BackupExported(result) => self.on_backup_exported(result),
            UiMsg::BackupValidated(result) => self.on_backup_validated(result),
            UiMsg::BackupImported(result) => self.on_backup_imported(result),
            UiMsg::ShutdownDone => {
                if let Some(quit) = &mut self.quit {
                    quit.done = true;
                }
            }
            UiMsg::MediaLoaded(loaded) => self.media.on_loaded(&self.bridge.ctx, loaded),
            UiMsg::CanvasOpened(done) => self.on_canvas_opened(done),
            UiMsg::ForkPrompt {
                session,
                provider,
                prompt,
                resume,
                warning,
            } => {
                if let Some(w) = warning {
                    self.warn(w);
                }
                let sent = self.cmd_tx.send(ManagerCmd::Fork {
                    session_id: session,
                    provider,
                    handoff_prompt: prompt,
                    resume_prompt: resume,
                });
                if sent.is_err() {
                    if let Some(vm) = self.sessions.get_mut(&session) {
                        vm.fork_preparing = false;
                    }
                }
            }
            UiMsg::SavedQuota(saved) => {
                // A live report may have arrived first; it wins.
                for q in saved {
                    if !self.quota.iter().any(|(_, x)| x.kind == q.kind) {
                        self.quota.push((QUOTA_PROVIDER, q));
                    }
                }
                self.quota
                    .sort_by_key(|(p, q)| (*p as u8, q.kind == QuotaKind::SevenDay));
            }
        }
    }

    fn build_session_vm(
        &self,
        session: Session,
        messages: Vec<Message>,
        status: SessionStatus,
    ) -> SessionVm {
        let cwd = self
            .home
            .workspaces
            .iter()
            .find(|w| w.id == session.workspace_id)
            .map(|w| w.root_path.clone())
            .unwrap_or_default();
        let sent_model = if session.sent_model_id.is_empty() {
            session.model_id.clone()
        } else {
            session.sent_model_id.clone()
        };
        let sent_effort = if session.sent_model_id.is_empty() {
            session.effort
        } else {
            session.sent_effort
        };
        SessionVm {
            cwd,
            session,
            status,
            queued: Default::default(),
            messages,
            live_text: String::new(),
            pre_steer_assistant: Default::default(),
            thinking_tokens: None,
            status_text: None,
            pending_permission: None,
            input: String::new(),
            error: None,
            path_links: PathLinks::default(),
            rich_blocks: RichBlocksCache::default(),
            diff: None,
            changes: Default::default(),
            turn_base: None,
            turn_snapshotting: false,
            turn_files: Default::default(),
            sent_model,
            sent_effort,
            collapsed: false,
            window_rect: None,
            apply_rect: None,
            sync: Default::default(),
            mention: Default::default(),
            attach_note: None,
            focus_input: false,
            subagent_msgs: Vec::new(),
            view_subagents: false,
            fork_preparing: false,
            renaming: None,
            scroll_to_end: false,
            transcript: Default::default(),
            row_heights: Default::default(),
        }
    }

    fn insert_multi_vm(
        &mut self,
        multi: xade_core::MultiSession,
        members: Vec<(Session, Vec<Message>)>,
        team_messages: Vec<xade_core::TeamMessage>,
    ) {
        let mid = multi.id;
        let cwd = self
            .home
            .workspaces
            .iter()
            .find(|w| w.id == multi.workspace_id)
            .map(|w| w.root_path.clone())
            .unwrap_or_default();
        let mut member_ids = Vec::with_capacity(members.len());
        for (session, messages) in members {
            let sid = session.id;
            member_ids.push(sid);
            let vm = self.build_session_vm(session, messages, SessionStatus::Idle);
            self.sessions.insert(sid, vm);
        }
        let mvm = MultiSessionVm::new(multi, cwd, member_ids, team_messages);
        self.multi_sessions.insert(mid, mvm);
        self.sync_team_links();
        if self.background_multi.remove(&mid) {
            self.add_window(WindowKind::MultiSession(mid));
        } else {
            self.focus(WindowKind::MultiSession(mid));
        }
    }

    fn insert_vm(&mut self, session: Session, messages: Vec<Message>) {
        let id = session.id;
        let vm = self.build_session_vm(session, messages, SessionStatus::Starting);
        self.sessions.insert(id, vm);
        if self.background.remove(&id) {
            self.add_window(WindowKind::Session(id));
        } else {
            self.focus(WindowKind::Session(id));
        }
    }

    fn on_app_event(&mut self, ev: AppEvent) {
        let AppEvent { session_id, kind } = ev;
        // A fork ends with one of these two for its source; unrelated errors leave it alone.
        match &kind {
            AppEventKind::ForkPreparing { from } => self.set_fork_preparing(*from, true),
            AppEventKind::SessionForked { from, .. } | AppEventKind::ForkFailed { from, .. } => {
                self.set_fork_preparing(*from, false)
            }
            _ => {}
        }
        match (session_id, kind) {
            (
                _,
                AppEventKind::Throwaway {
                    provider_session_id,
                    active,
                },
            ) => {
                if active {
                    self.throwaways.insert(provider_session_id);
                } else {
                    self.throwaways.remove(&provider_session_id);
                }
            }
            (_, AppEventKind::ForkFailed { message, .. }) => {
                self.report(ErrorReport::new("Something went wrong", message))
            }
            (_, AppEventKind::Quota(q)) => {
                self.quota.retain(|(_, x)| x.kind != q.kind);
                self.quota.push((QUOTA_PROVIDER, q));
                self.quota
                    .sort_by_key(|(p, q)| (*p as u8, q.kind == QuotaKind::SevenDay));
            }
            (
                _,
                AppEventKind::ImportDone {
                    imported,
                    updated,
                    pending,
                },
            ) => {
                // One per provider; the run is over once none is still being read.
                self.home.importing = pending > 0;
                tracing::info!(imported, updated, pending, "import done");
                if imported > 0 || updated > 0 || pending == 0 {
                    self.refresh_workspaces();
                    self.refresh_cards();
                }
                if pending == 0 {
                    self.first_import_done = true;
                    self.offer_guide();
                    for id in std::mem::take(&mut self.reloading) {
                        self.open_session(id);
                    }
                }
            }
            (_, AppEventKind::Git { dir, state }) => {
                self.git.insert(dir.clone(), state);
                self.git_inflight.remove(&dir);
                if self.git_stale.remove(&dir) {
                    self.refresh_git(dir);
                }
            }
            (Some(id), AppEventKind::Error(msg)) if self.restoring.remove(&Saved::Session(id)) => {
                tracing::warn!(error = %msg, "skipping a window that did not reopen");
                self.drop_session(id);
            }
            (_, AppEventKind::Error(msg)) => {
                if let Some(modal) = self.teams_modal.as_mut() {
                    modal.on_error();
                }
                self.report(ErrorReport::new("Something went wrong", msg));
            }
            (Some(id), AppEventKind::SessionDeleted { .. }) => {
                self.drop_session(id);
                self.background.remove(&id);
                self.reloading.remove(&id);
                if self.pending_open.as_ref().is_some_and(|p| p.id == id) {
                    self.pending_open = None;
                }
                self.refresh_workspaces();
                self.refresh_cards();
            }
            (Some(id), AppEventKind::SessionForked { .. }) => {
                self.refresh_workspaces();
                self.refresh_cards();
                self.open_session(id);
            }
            (Some(_), AppEventKind::SessionCreated(s)) => {
                self.insert_vm(s, Vec::new());
                self.refresh_workspaces();
                self.refresh_cards();
            }
            (Some(_), AppEventKind::SessionStored) => self.refresh_cards(),
            (Some(_), AppEventKind::SessionOpened { session, messages }) => {
                self.restoring.remove(&Saved::Session(session.id));
                self.insert_vm(session, messages);
                self.media.refresh_files();
                self.refresh_workspaces();
            }
            (Some(id), AppEventKind::Status(status)) => {
                if status == SessionStatus::Closed {
                    if self
                        .sessions
                        .get(&id)
                        .is_some_and(|vm| vm.session.multi_session_id.is_some())
                    {
                        if let Some(vm) = self.sessions.get_mut(&id) {
                            vm.status = SessionStatus::Closed;
                        }
                        return;
                    }
                    return self.drop_session(id);
                }
                if let Some(vm) = self.sessions.get_mut(&id) {
                    if status != SessionStatus::NeedsApproval {
                        vm.pending_permission = None;
                    }
                    vm.status = status;
                    if matches!(vm.status, SessionStatus::Error(_)) {
                        vm.turn_snapshotting = false;
                        vm.turn_base = None;
                    }
                    if vm.status == SessionStatus::Streaming && !vm.turn_snapshotting {
                        vm.turn_snapshotting = true;
                        let (dir, bridge) = (vm.cwd.clone(), self.bridge.clone());
                        self.rt.spawn(async move {
                            let base = crate::chat::turn_files::snapshot(&dir).await;
                            bridge.send(UiMsg::TurnBase { session: id, base });
                        });
                    }
                    if vm.status == SessionStatus::Idle {
                        if let Some(text) = vm.queued.pop_front() {
                            let delivery = Some(Delivery::Queued);
                            push_user_message(vm, text.clone(), delivery);
                            vm.error = None;
                            let _ = self.cmd_tx.send(ManagerCmd::Send {
                                session_id: id,
                                text,
                                delivery,
                                context: self.editors.ide_context(),
                            });
                        }
                    }
                }
            }
            (Some(id), AppEventKind::Provider(p)) => self.on_provider_event(id, p),
            (Some(id), AppEventKind::MemberMessage(msg)) => {
                if let Some(vm) = self.sessions.get_mut(&id) {
                    // Only a new user prompt jumps to the end; broadcasts and replies follow `stick_to_bottom`.
                    vm.scroll_to_end |= msg.role == Role::User && msg.sender_handle.is_none();
                    if msg.role == Role::User {
                        flush_live_before_steer(vm);
                        mark_sent(vm);
                    }
                    vm.messages.push(msg);
                    vm.error = None;
                }
            }
            (_, AppEventKind::MultiCreated { multi, members }) => {
                let pairs = members.into_iter().map(|s| (s, Vec::new())).collect();
                self.insert_multi_vm(multi, pairs, Vec::new());
                self.refresh_workspaces();
                self.refresh_cards();
            }
            (
                _,
                AppEventKind::MultiPromoted {
                    source_session_id,
                    multi,
                    members,
                    team_messages,
                },
            ) => {
                self.insert_multi_vm(multi, members, team_messages);
                self.close_session(source_session_id);
                self.refresh_workspaces();
                self.refresh_cards();
            }
            (
                _,
                AppEventKind::MultiOpened {
                    multi,
                    members,
                    team_messages,
                },
            ) => {
                self.restoring.remove(&Saved::MultiSession(multi.id));
                self.insert_multi_vm(multi, members, team_messages);
                self.media.refresh_files();
                self.refresh_workspaces();
            }
            (_, AppEventKind::MultiOpenFailed { multi_id, message }) => {
                let was_restoring = self.restoring.remove(&Saved::MultiSession(multi_id));
                self.drop_multi_session(multi_id);
                if !was_restoring {
                    self.report(ErrorReport::new(
                        "Could not open the multi-session",
                        message,
                    ));
                }
            }
            (_, AppEventKind::MultiTeamMessage { multi_id, message }) => {
                if let Some(mvm) = self.multi_sessions.get_mut(&multi_id) {
                    // Only a new user prompt jumps to the end; broadcasts follow `stick_to_bottom`.
                    mvm.scroll_to_end |= matches!(message.kind, TeamMessageKind::User { .. });
                    mvm.team_messages.push(message);
                }
                self.refresh_cards();
            }
            (_, AppEventKind::MultiRenamed { multi_id, title }) => {
                if let Some(mvm) = self.multi_sessions.get_mut(&multi_id) {
                    mvm.multi.title.clone_from(&title);
                }
                for card in self
                    .home
                    .cards
                    .iter_mut()
                    .filter(|c| c.multi_id() == Some(multi_id))
                {
                    card.title.clone_from(&title);
                }
            }
            (
                _,
                AppEventKind::MultiBroadcastPaused {
                    multi_id,
                    paused,
                    hops,
                },
            ) => {
                if let Some(mvm) = self.multi_sessions.get_mut(&multi_id) {
                    mvm.broadcasts_paused = paused;
                    mvm.paused_hops = hops;
                }
            }
            (_, AppEventKind::TeamsListed(teams)) => self.on_teams_listed(teams),
            (_, AppEventKind::TeamSaved(team)) => self.on_team_saved(team),
            (_, AppEventKind::TeamCopied(team)) => self.on_team_copied(team),
            (
                _,
                AppEventKind::TeamDetailLoaded {
                    team_id,
                    instructions,
                    instructions_hash,
                    memory,
                    memory_hash,
                },
            ) => {
                if let Some(modal) = &mut self.teams_modal {
                    modal.on_detail(
                        team_id,
                        instructions,
                        instructions_hash,
                        memory,
                        memory_hash,
                    );
                }
            }
            (_, AppEventKind::TeamDetailFailed { team_id, message }) => {
                if let Some(modal) = &mut self.teams_modal {
                    modal.on_detail_failed(team_id, message);
                }
            }
            (_, AppEventKind::TeamInstructionsSaved { team_id, hash }) => {
                if let Some(modal) = &mut self.teams_modal {
                    modal.on_instructions_saved(team_id, hash);
                }
            }
            (_, AppEventKind::TeamInstructionsConflict { team_id }) => {
                if let Some(modal) = &mut self.teams_modal {
                    modal.on_instructions_conflict(team_id);
                }
            }
            (_, AppEventKind::TeamMemorySaved { team_id, hash }) => {
                if let Some(modal) = &mut self.teams_modal {
                    modal.on_memory_saved(team_id, hash);
                }
            }
            (_, AppEventKind::TeamMemoryConflict { team_id }) => {
                if let Some(modal) = &mut self.teams_modal {
                    modal.on_memory_conflict(team_id);
                }
            }
            (_, AppEventKind::TeamDeleted(id)) => self.on_team_deleted(id),
            (_, AppEventKind::MultiTeamLinked { multi_id, team_id }) => {
                self.on_multi_team_linked(multi_id, team_id);
            }
            (_, AppEventKind::MemorySnapshot(snapshot)) => {
                self.memory.lock().on_snapshot(snapshot);
            }
            (id, AppEventKind::MemoryUpdated(update)) => {
                if let (Some(modal), Some(team_id)) = (&self.teams_modal, update.team_id) {
                    if modal.is_selected(team_id) {
                        let _ = self.cmd_tx.send(ManagerCmd::ReadTeamDetail(team_id));
                    }
                }
                let window = self.memory_window(id, update.multi_id);
                self.memory.lock().on_updated(update, window);
            }
            (id, AppEventKind::MemoryRejected(refusal)) => {
                let window = self.memory_window(id, refusal.multi_id);
                self.memory.lock().on_rejected(refusal, window);
            }
            (_, AppEventKind::MultiClosed { multi_id }) => self.drop_multi_session(multi_id),
            (_, AppEventKind::MultiDeleted { multi_id }) => {
                self.drop_multi_session(multi_id);
                self.refresh_cards();
                self.refresh_workspaces();
            }
            _ => {}
        }
    }

    /// Renames a session: the title shows at once, the store and the runtime follow.
    pub fn rename_session(&mut self, id: SessionId, title: String) {
        let title = title.trim().to_string();
        let Some(vm) = self.sessions.get_mut(&id) else {
            return;
        };
        if title.is_empty() || vm.session.title == title {
            return;
        }
        vm.session.title.clone_from(&title);
        // The card is patched in place: a re-read could land before the store write does.
        for card in self
            .home
            .cards
            .iter_mut()
            .filter(|c| c.session_id() == Some(id))
        {
            card.title.clone_from(&title);
        }
        let _ = self.cmd_tx.send(ManagerCmd::Rename {
            session_id: id,
            title,
        });
    }

    fn set_fork_preparing(&mut self, id: SessionId, on: bool) {
        if let Some(vm) = self.sessions.get_mut(&id) {
            vm.fork_preparing = on;
        }
    }

    /// Forks a session to `provider`: reads the hand-off prompt off the UI thread, then sends
    /// `ManagerCmd::Fork`. The session's fork button is off from now until the fork ends.
    pub fn fork_session(&mut self, id: SessionId, provider: ProviderId) {
        self.set_fork_preparing(id, true);
        let dir = self
            .config_watch
            .as_ref()
            .and_then(|w| w.path().parent().map(Path::to_path_buf));
        let path = dir
            .as_ref()
            .map(|dir| dir.join(&self.config.fork_handoff_prompt));
        let resume_path = dir
            .as_ref()
            .map(|dir| dir.join(&self.config.fork_resume_prompt));
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let (prompt, warning) = config::read_fork_prompt(path.as_deref());
            let (resume, resume_warning) = config::read_fork_resume_prompt(resume_path.as_deref());
            let warning = match (warning, resume_warning) {
                (Some(a), Some(b)) => Some(format!("{a}; {b}")),
                (a, b) => a.or(b),
            };
            bridge.send(UiMsg::ForkPrompt {
                session: id,
                provider,
                prompt,
                resume,
                warning,
            });
        });
    }

    /// Sessions mid-turn or waiting on an approval.
    pub fn busy_sessions(&self) -> usize {
        self.sessions
            .values()
            .filter(|vm| {
                matches!(
                    vm.status,
                    SessionStatus::Streaming | SessionStatus::NeedsApproval
                )
            })
            .count()
    }

    /// Cancels a window close: busy sessions are asked about first, and every close waits for
    /// the sessions to end.
    fn guard_close(&mut self, ctx: &egui::Context) {
        let closing = self.quit.as_ref().is_some_and(|q| q.closing);
        if !ctx.input(|i| i.viewport().close_requested()) || closing {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.quit.is_some() {
            return;
        }
        if self.busy_sessions() > 0 {
            self.pending_quit = true;
        } else {
            self.begin_exit(ctx);
        }
    }

    /// Quits although sessions are busy.
    pub fn confirm_quit(&mut self, ctx: &egui::Context) {
        self.pending_quit = false;
        self.begin_exit(ctx);
    }

    /// Ends the sessions off the UI thread, so the loading overlay keeps moving meanwhile.
    fn begin_exit(&mut self, ctx: &egui::Context) {
        self.quit = Some(Quit::default());
        let (tx, rx) = tokio::sync::oneshot::channel();
        // A manager that is gone drops `tx`, which ends the wait at once.
        let _ = self.cmd_tx.send(ManagerCmd::ShutdownAll(tx));
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            if tokio::time::timeout(SHUTDOWN_LIMIT, rx).await.is_err() {
                tracing::warn!("sessions did not shut down in time");
            }
            bridge.send(UiMsg::ShutdownDone);
        });
        ctx.request_repaint();
    }

    /// Closes the window once the sessions have ended and the overlay has had a frame on
    /// screen. Part of the update, which a hidden window gets too, though it is never drawn.
    fn close_after_quit(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        let Some(quit) = self.quit.as_mut().filter(|q| q.done && !q.closing) else {
            return;
        };
        if quit.shown.is_none_or(|shown| frame > shown) {
            quit.closing = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint();
        }
    }

    /// Draws the loading overlay while quitting or changing themes, and applies a pending theme
    /// once it is on screen. Runs after everything else, so nothing drawn in this frame sees
    /// the new theme.
    fn loading_overlay(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        if let Some(quit) = self.quit.as_mut() {
            loading::show(ctx, "Saving workspaces…");
            quit.shown.get_or_insert(frame);
        } else if let Some(pending) = self.pending_theme.as_mut() {
            loading::show(ctx, "Applying theme…");
            let shown = *pending.shown.get_or_insert(frame);
            // A later frame, in a pass egui will not throw away.
            if frame > shown && !ctx.will_discard() {
                if let Some(pending) = self.pending_theme.take() {
                    self.apply_config(ctx, pending.config);
                }
            }
        } else {
            return;
        }
        ctx.request_repaint();
    }

    fn on_provider_event(&mut self, id: SessionId, ev: ProviderEvent) {
        let Some(vm) = self.sessions.get_mut(&id) else {
            return;
        };
        let dir = vm.cwd.clone();
        let mut refresh_git = false;
        let mut refresh_cards = false;
        let provider = vm.session.provider_id;
        let mut quota_stale = false;
        let mut invalidate_multi = None;
        match ev {
            ProviderEvent::TextDelta(t) => {
                vm.thinking_tokens = None;
                vm.status_text = None;
                vm.live_text.push_str(&t);
            }
            ProviderEvent::ThinkingProgress { estimated_tokens } => {
                vm.status_text = None;
                vm.thinking_tokens = Some(estimated_tokens);
            }
            ProviderEvent::Status(text) => vm.status_text = Some(text).filter(|t| !t.is_empty()),
            ProviderEvent::AssistantText { text } => {
                vm.live_text.clear();
                vm.thinking_tokens = None;
                vm.status_text = None;
                let updated = vm.pre_steer_assistant.pop_front().is_some_and(|target| {
                    let Some(m) = vm.messages.iter_mut().find(|m| m.id == target) else {
                        return false;
                    };
                    if m.content_text != text {
                        m.id = uuid::Uuid::new_v4();
                        m.content_text = text.clone();
                        invalidate_multi = vm.session.multi_session_id;
                    }
                    true
                });
                if !updated {
                    let m = new_message(vm, Role::Assistant, text, None);
                    vm.messages.push(m);
                }
            }
            ProviderEvent::ToolUse {
                tool_use_id,
                name,
                input_json,
            } => {
                vm.thinking_tokens = None;
                vm.status_text = None;
                let mut m = new_message(vm, Role::ToolCall, String::new(), Some(tool_use_id));
                m.tool_name = Some(name);
                m.tool_payload_json = Some(input_json);
                vm.messages.push(m);
            }
            ProviderEvent::ToolResult {
                tool_use_id,
                output,
                is_error,
                structured_json,
            } => {
                let mut m = new_message(vm, Role::ToolResult, output, Some(tool_use_id));
                m.tool_payload_json = structured_json;
                m.is_error = is_error;
                vm.messages.push(m);
                refresh_git = true;
                // An agent edit may have changed an open file.
                self.editors.checked = None;
            }
            ProviderEvent::Subagent { event, .. } => match *event {
                ProviderEvent::AssistantText { text } => {
                    let m = new_message(vm, Role::Assistant, text, None);
                    vm.subagent_msgs.push(m);
                }
                ProviderEvent::ToolUse {
                    tool_use_id,
                    name,
                    input_json,
                } => {
                    let mut m = new_message(vm, Role::ToolCall, String::new(), Some(tool_use_id));
                    m.tool_name = Some(name);
                    m.tool_payload_json = Some(input_json);
                    vm.subagent_msgs.push(m);
                }
                ProviderEvent::ToolResult {
                    tool_use_id,
                    output,
                    is_error,
                    structured_json,
                } => {
                    let mut m = new_message(vm, Role::ToolResult, output, Some(tool_use_id));
                    m.tool_payload_json = structured_json;
                    m.is_error = is_error;
                    vm.subagent_msgs.push(m);
                }
                _ => {}
            },
            ProviderEvent::PermissionRequest {
                request_id,
                tool_use_id,
                tool_name,
                input_json,
            } => {
                vm.status_text = None;
                let diff = is_code_change(&tool_name)
                    .then(|| DiffData::build(&tool_name, &input_json, None, &vm.cwd))
                    .flatten();
                vm.pending_permission = Some(PendingPermission {
                    request_id,
                    tool_use_id: tool_use_id.clone(),
                    tool_name,
                    input_json,
                    reviewable: diff.is_some(),
                });
                let is_active_tab = vm.session.multi_session_id.is_none_or(|mid| {
                    self.focused == Some(WindowKind::MultiSession(mid))
                        && self
                            .multi_sessions
                            .get(&mid)
                            .is_some_and(|m| m.active_tab == MultiTab::Member(id))
                });
                if is_active_tab {
                    if let Some(data) = diff {
                        vm.diff = Some(DiffState { tool_use_id, data });
                    }
                }
            }
            ProviderEvent::TurnComplete { usage, .. } => {
                // The turn may have redrawn a picture the chat shows.
                self.media.refresh_files();
                vm.turn_snapshotting = false;
                quota_stale = true;
                if let (Some(base), Some(anchor)) =
                    (vm.turn_base.take(), vm.messages.last().map(|m| m.id))
                {
                    let (dir, bridge) = (vm.cwd.clone(), self.bridge.clone());
                    self.rt.spawn(async move {
                        let files = crate::chat::turn_files::since(&base, &dir).await;
                        bridge.send(UiMsg::TurnFiles {
                            session: id,
                            anchor,
                            changes: crate::chat::turn_files::TurnChanges { files },
                        });
                    });
                }
                vm.subagent_msgs.clear();
                vm.view_subagents = false;
                vm.sync.transcript.own_write = std::time::SystemTime::now();
                vm.live_text.clear();
                vm.pre_steer_assistant.clear();
                vm.thinking_tokens = None;
                vm.status_text = None;
                vm.session.usage.accumulate(&usage);
                refresh_git = true;
                refresh_cards = true;
            }
            ProviderEvent::Error(e) => {
                vm.status_text = None;
                vm.error = Some(e);
            }
            ProviderEvent::Exited { .. } => vm.status_text = None,
            ProviderEvent::Started { .. } | ProviderEvent::Quota(_) => {}
        }
        if let Some(mid) = invalidate_multi {
            if let Some(multi) = self.multi_sessions.get_mut(&mid) {
                multi.feed.invalidate();
            }
        }
        if refresh_git {
            self.refresh_git(dir);
        }
        if refresh_cards {
            self.refresh_cards();
        }
        if quota_stale {
            // The turn used some: ask again at the next frame, unless an ask is out.
            self.quota_checked.remove(&provider);
        }
    }
}

/// A store read that failed in a background task: the user sees it, with the cause.
fn read_failed(bridge: &Bridge, what: &str, e: &xade_store::StoreError) {
    let report = ErrorReport::new(format!("Could not read {what}"), e.to_string());
    bridge.send(UiMsg::Report(report));
}

/// Lists `root_path` in the sidebar and refreshes the list; returns its workspace id.
async fn add_workspace(
    writer: &WriterHandle,
    reader: &StoreReader,
    bridge: &Bridge,
    root_path: PathBuf,
    gen_counter: &std::sync::atomic::AtomicU64,
) -> Option<(u64, WorkspaceId, Vec<Workspace>)> {
    let display_name = root_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| root_path.display().to_string());
    let added = writer.send(WriteOp::UpsertWorkspace(Workspace {
        id: WorkspaceId::new(),
        root_path: root_path.clone(),
        display_name,
        last_opened_at: OffsetDateTime::now_utc(),
        is_open: true,
    }));
    if let Err(e) = added {
        let report = ErrorReport::new("Could not add the folder", e.to_string());
        bridge.send(UiMsg::Report(report));
        return None;
    }
    xade_runtime::flush(writer).await;
    // Taken after the flush, right before the read, so generation order matches snapshot order.
    let generation = gen_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    match reader.list_workspaces().await {
        Ok(ws) => {
            let id = ws.iter().find(|w| w.root_path == root_path).map(|w| w.id);
            bridge.send(UiMsg::Workspaces(generation, ws.clone()));
            id.map(|id| (generation, id, ws))
        }
        Err(e) => {
            read_failed(bridge, "workspaces", &e);
            None
        }
    }
}

/// A session whose child is alive (or starting); an errored one has none.
fn live_status(status: &SessionStatus) -> bool {
    !matches!(status, SessionStatus::Error(_))
}

/// Builds a message for local display (not persisted here; the session actor owns writes).
pub(crate) fn new_message(
    vm: &SessionVm,
    role: Role,
    text: String,
    tool_use_id: Option<String>,
) -> Message {
    Message {
        id: uuid::Uuid::new_v4(),
        session_id: vm.session.id,
        seq: vm.messages.last().map_or(1, |m| m.seq + 1),
        role,
        content_text: text,
        thinking_text: None,
        tool_name: None,
        tool_use_id,
        tool_payload_json: None,
        is_error: false,
        created_at: OffsetDateTime::now_utc(),
        provider_id: None,
        sender_handle: None,
    }
}

/// A prompt went out with the current model and effort, so changing them is no longer pending.
fn mark_sent(vm: &mut SessionVm) {
    vm.sent_model.clone_from(&vm.session.model_id);
    vm.sent_effort = vm.session.effort;
}

/// Moves in-flight streaming text into `vm.messages` before a steered user prompt so the older
/// assistant text stays above the new Steering bubble instead of rendering below it.
fn flush_live_before_steer(vm: &mut SessionVm) {
    if vm.live_text.is_empty() {
        return;
    }
    let text = std::mem::take(&mut vm.live_text);
    vm.thinking_tokens = None;
    vm.status_text = None;
    let m = new_message(vm, Role::Assistant, text, None);
    vm.pre_steer_assistant.push_back(m.id);
    vm.messages.push(m);
}

/// Appends the user's prompt to the local transcript.
pub fn push_user_message(vm: &mut SessionVm, text: String, delivery: Option<Delivery>) {
    // The runtime titles the stored row the same way; this keeps the window in step.
    if vm.session.title.is_empty() {
        vm.session.title = xade_core::Session::derive_title(&text);
    }
    flush_live_before_steer(vm);
    // A steered prompt joins the running turn, which keeps the model and effort it started with.
    if delivery != Some(Delivery::Steered) {
        mark_sent(vm);
    }
    let mut m = new_message(vm, Role::User, text, None);
    m.tool_name = delivery.map(|d| d.tag().to_string());
    vm.messages.push(m);
}

impl eframe::App for App {
    /// Drains the bridge and runs timers; no painting here.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.fps.frame_start(Instant::now());
        self.guarded("frame update", |app| app.update(ctx));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.guarded_ui(ui, Self::draw);
        self.fps.frame_end(Instant::now());
    }

    /// eframe calls this on the window close button and on Cmd+Q (via `exiting`),
    /// possibly twice; a repeat `ShutdownAll` returns at once. A window close has already
    /// waited behind the loading overlay; only a quit that skips it waits here, blocking.
    fn on_exit(&mut self) {
        let dirty = self.editors.map.values().filter(|vm| vm.dirty).count();
        if dirty > 0 {
            tracing::warn!(dirty, "exiting with unsaved editors");
        }
        if self.quit.as_ref().is_some_and(|q| q.done) {
            self.stop_local_servers();
            return;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        if self.cmd_tx.send(ManagerCmd::ShutdownAll(tx)).is_ok() {
            // The timer must be built inside the runtime; on this thread there is none.
            let waited = self
                .rt
                .block_on(async { tokio::time::timeout(SHUTDOWN_LIMIT, rx).await });
            if waited.is_err() {
                tracing::warn!("sessions did not shut down in time");
            }
        }
        self.stop_local_servers();
    }
}

impl App {
    /// Kills every llama-server now, whatever idle grace is pending: after the sessions are
    /// shut down and before the runtime stops, which would drop the grace timers and leave the
    /// servers running. Safe to repeat.
    fn stop_local_servers(&self) {
        if let Some(local) = &self.local {
            local.shutdown();
        }
    }
}

/// The window under `pointer`, else `fallback`.
fn drop_target<T: Copy>(
    pointer: Option<egui::Pos2>,
    rects: &[(T, egui::Rect)],
    fallback: Option<T>,
) -> Option<T> {
    pointer
        .and_then(|p| rects.iter().find(|(_, r)| r.contains(p)).map(|(id, _)| *id))
        .or(fallback)
}

impl App {
    /// Drains the bridge and runs timers; no painting here.
    fn update(&mut self, ctx: &egui::Context) {
        if let Some(reason) = self.writer.take_failure() {
            self.report(ErrorReport::new(
                "Saving is disabled",
                format!(
                    "{reason}. New messages and sessions are no longer saved; restart Xade to \
                     recover."
                ),
            ));
        }
        // The Status and guide buttons set the flag; the model picker leaves a request.
        if std::mem::take(&mut self.open_local_models)
            | crate::agents::local_models::take_request(ctx)
        {
            self.open_local_models_modal();
        }
        if let Some((_, at)) = &self.warning {
            let left = WARNING_TTL.saturating_sub(at.elapsed());
            if left.is_zero() {
                self.warning = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        if self.quit.is_some() {
            // Only the end of the shutdown matters now: folding session events or polling
            // could rewrite what the next launch restores.
            while let Ok(msg) = self.events_rx.try_recv() {
                if matches!(msg, UiMsg::ShutdownDone) {
                    self.on_msg(msg);
                }
            }
            self.close_after_quit(ctx);
            self.guard_close(ctx);
            return;
        }
        while let Ok(msg) = self.events_rx.try_recv() {
            self.on_msg(msg);
        }
        let opens = self.memory.lock().take_opens();
        for (scope, place) in opens {
            self.open_memory(scope, Some(place));
        }
        let team_saves = self.memory.lock().take_team_saves();
        for multi_id in team_saves {
            self.start_saving_team(multi_id);
        }
        self.guard_close(ctx);
        self.handle_shortcuts(ctx);
        self.handle_drops(ctx);
        self.reload_config(ctx);
        self.check_editors(ctx, false);
        self.poll_running();
        self.poll_provider_quota();
        self.refresh_tree();
        self.run_due_import();
        ctx.request_repaint_after(running::POLL);
        if let Some(changed) = self.home.search_changed_at {
            let wait = home::SEARCH_DEBOUNCE.saturating_sub(changed.elapsed());
            if wait.is_zero() {
                self.home.search_changed_at = None;
                self.home.page = 0;
                self.refresh_cards();
            } else {
                ctx.request_repaint_after(wait);
            }
        }
        if let Some(d) = self.active_dir() {
            let focused = ctx.input(|i| i.focused);
            let changed = self.git_dir.as_ref() != Some(&d);
            if changed || (focused && self.git_checked.elapsed() >= GIT_REFRESH) {
                self.git_dir = Some(d.clone());
                self.git_checked = Instant::now();
                self.refresh_git(d);
            }
            ctx.request_repaint_after(GIT_REFRESH);
        }
    }

    /// Files dropped on the window become mentions in a session's input. macOS reports no
    /// pointer position while a file is dragged in, so the target falls back to the focused
    /// (or only) session.
    fn handle_drops(&mut self, ctx: &egui::Context) {
        let (dropped, pointer): (Vec<PathBuf>, _) = ctx.input(|i| {
            let files = i.raw.dropped_files.iter();
            (
                files.map(|f| f.path().to_path_buf()).collect(),
                i.pointer.latest_pos(),
            )
        });
        if dropped.is_empty() {
            return;
        }
        let target = if self.view == View::Workspace {
            // Build z-ordered rects across all open Session and MultiSession windows so a drop over
            // a MultiSession is never hijacked by a focused standalone session.
            let rects: Vec<(WindowKind, egui::Rect)> = self
                .open_windows
                .iter()
                .rev()
                .filter_map(|&k| match k {
                    WindowKind::Session(id) => Some((k, self.sessions.get(&id)?.window_rect?)),
                    WindowKind::MultiSession(mid) => {
                        Some((k, self.multi_sessions.get(&mid)?.window_rect?))
                    }
                    WindowKind::Editor(_) | WindowKind::Guide => None,
                })
                .collect();
            let chat_windows: Vec<WindowKind> = self
                .open_windows
                .iter()
                .copied()
                .filter(|k| matches!(k, WindowKind::Session(_) | WindowKind::MultiSession(_)))
                .collect();
            let only = (chat_windows.len() == 1).then(|| chat_windows[0]);
            let fallback = self
                .focused_session()
                .map(WindowKind::Session)
                .or_else(|| self.focused_multi_session().map(WindowKind::MultiSession))
                .or(only);
            drop_target(pointer, &rects, fallback)
        } else {
            None
        };
        match target {
            Some(WindowKind::Session(id)) => {
                if let Some(vm) = self.sessions.get_mut(&id) {
                    composer::insert_mentions(vm, &dropped);
                    return;
                }
            }
            Some(WindowKind::MultiSession(mid)) => {
                if let Some(mvm) = self.multi_sessions.get_mut(&mid) {
                    let before = mvm.input.len();
                    let rejected =
                        crate::chat::composer::append_mentions(&mut mvm.input, &mvm.cwd, &dropped);
                    if mvm.input.len() > before {
                        mvm.focus_input = true;
                    }
                    if let Some(msg) = rejected {
                        mvm.attach_note = Some((msg, std::time::Instant::now()));
                    }
                    return;
                }
            }
            _ => {}
        }
        self.warn("Drop files on a session window to mention them.");
    }

    /// True while startup is still waiting to know whether a saved window or initial-workspace
    /// session will open, so Home does not flash before the session appears.
    fn startup_loading(&self) -> bool {
        if self.view != View::Home || self.started_at.elapsed() >= Duration::from_secs(30) {
            return false;
        }
        (self.deferred_restore.is_some()
            && self.deferred_restore_has_saved
            && !self.home.pending.is_empty())
            || self.opening_initial_workspace
            || self.deferred_new_session.is_some()
    }

    /// Draws the whole window except the error modal.
    fn draw(&mut self, ui: &mut egui::Ui) {
        // Keeps the editors' galleys valid across views that draw none (Home, a Preview).
        editor::atlas_stamp(ui);
        crate::workspace::find::update(self, ui.ctx());
        home::top_bar(self, ui);
        match status_bar::show(self, ui) {
            status_bar::Click::None => {}
            status_bar::Click::Status => self.status_open = true,
            status_bar::Click::Git => self.open_git_changes(),
        }
        if self.sidebar_visible {
            home::sidebar(self, ui);
        } else {
            home::sidebar_collapsed(self, ui);
        }
        // Session windows sit close to the edge, but the Home grid keeps its breathing room.
        let startup_loading = self.startup_loading();
        let margin = match self.view {
            View::Home if startup_loading => 0,
            View::Home => 16,
            View::Workspace => 6,
        };
        let frame = egui::Frame::new()
            .fill(theme::bg_panel())
            .inner_margin(egui::Margin::same(margin));
        egui::CentralPanel::default()
            .frame(frame)
            .show(ui, |ui| match self.view {
                View::Home if startup_loading => {
                    loading::show_over(ui, ui.max_rect(), "Loading\u{2026}");
                }
                View::Home => home::grid(self, ui),
                View::Workspace => workspace::show(self, ui),
            });
        let ctx = ui.ctx().clone();
        session_picker::show(self, &ctx);
        file_picker::show(self, &ctx);
        running::confirm_modal(self, &ctx);
        multi_modal::show(self, &ctx);
        modal::show(self, &ctx);
        // Last, so its question is on top of the dialog that asked it.
        delete_modal::show(self, &ctx);
        backup_modal::show(self, &ctx);
        quit_modal::show(self, &ctx);
        crate::widgets::selection_menu::show(self, &ctx);
        about_modal::show(self, &ctx);
        whats_new::show(self, &ctx);
        crate::widgets::status_modal::show(self, &ctx);
        crate::agents::local_models::modal::show(self, &ctx);
        crate::workspace::git::modal::show(self, &ctx);
        crate::widgets::help_modal::show(self, &ctx);
        crate::workspace::find::show(self, &ctx);
        self.editor_modal(&ctx);
        if self.keymaps_open && keymaps_modal::show(&ctx, self.config.send_on_enter) {
            self.keymaps_open = false;
        }
        message::lightbox(&ctx, &self.media);
        self.run_chat_jobs();
    }

    /// Runs the loads and browser opens the chats asked for this frame, off the UI thread.
    fn run_chat_jobs(&self) {
        for job in self.media.canvases.take_jobs() {
            let bridge = self.bridge.clone();
            self.rt.spawn_blocking(move || {
                bridge.send(UiMsg::CanvasOpened(job.run()));
            });
        }
        for job in self.media.take_jobs() {
            let bridge = self.bridge.clone();
            self.rt.spawn_blocking(move || {
                if let Some(loaded) = job.run() {
                    bridge.send(UiMsg::MediaLoaded(loaded));
                }
            });
        }
    }
}

/// A provider with fixed models and a preflight that always passes, for tests.
#[cfg(test)]
pub(crate) struct StubProvider {
    id: ProviderId,
    name: &'static str,
    models: Vec<xade_core::ModelOption>,
    /// How long `preflight` takes and what it returns.
    preflight: (Duration, Result<(), ProviderError>),
    version: Option<String>,
}

#[cfg(test)]
impl StubProvider {
    /// A preflight that takes `delay` and returns `result`.
    pub(crate) fn preflighting(
        mut self,
        delay: Duration,
        result: Result<(), ProviderError>,
    ) -> Self {
        self.preflight = (delay, result);
        self
    }

    pub(crate) fn with_version(mut self, version: &str) -> Self {
        self.version = Some(version.into());
        self
    }

    pub(crate) fn claude() -> Self {
        Self::new(ProviderId::Claude, "Claude", &["opus"])
    }

    pub(crate) fn antigravity() -> Self {
        Self::new(ProviderId::Antigravity, "Antigravity", &["gemini-4-neon"])
    }

    pub(crate) fn codex() -> Self {
        Self::new(ProviderId::Codex, "Codex", &["gpt-6-luna"])
    }

    pub(crate) fn opencode() -> Self {
        Self::new(
            ProviderId::OpenCode,
            "OpenCode",
            &["opencode-go/glm-5.3-flash"],
        )
    }

    pub(crate) fn grok() -> Self {
        Self::new(ProviderId::Grok, "Grok", &["grok-4.7"])
    }

    pub(crate) fn copilot() -> Self {
        Self::new(ProviderId::Copilot, "Copilot", &["auto"])
    }

    fn new(id: ProviderId, name: &'static str, models: &[&str]) -> Self {
        let models = models
            .iter()
            .map(|m| xade_core::ModelOption {
                id: (*m).into(),
                label: (*m).into(),
                description: String::new(),
                effort_levels: vec![xade_core::Effort::Low, xade_core::Effort::High],
            })
            .collect();
        Self {
            id,
            name,
            models,
            preflight: (Duration::ZERO, Ok(())),
            version: None,
        }
    }
}

#[cfg(test)]
impl AgentProvider for StubProvider {
    fn id(&self) -> ProviderId {
        self.id
    }
    fn display_name(&self) -> &'static str {
        self.name
    }
    fn models(&self) -> Vec<xade_core::ModelOption> {
        self.models.clone()
    }
    fn default_model(&self) -> String {
        self.models[0].id.clone()
    }
    fn effort_levels(&self) -> Vec<xade_core::Effort> {
        vec![xade_core::Effort::Low, xade_core::Effort::High]
    }
    fn cli_version(&self) -> Option<String> {
        self.version.clone()
    }
    fn preflight(&self) -> Result<(), ProviderError> {
        std::thread::sleep(self.preflight.0);
        self.preflight.1.clone()
    }
    fn spawn(
        &self,
        _cfg: xade_core::SpawnConfig,
    ) -> Result<xade_core::SessionHandle, ProviderError> {
        Err(ProviderError::NotInstalled)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn key(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }
    }

    /// Settings opens in Xade's editor (once), and saving there reaches the mtime watch.
    #[test]
    fn settings_open_in_the_editor_and_saving_triggers_reload() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let file = config::path(&dir);
        config::load(&file);
        app.config_watch = Some(config::Watch::new(file.clone()));
        app.open_settings();
        pump(&mut app);
        let id = app.editors.find_path(&file).expect("editor opened");
        assert_eq!(app.focused, Some(WindowKind::Editor(id)));
        app.view = View::Home;
        app.open_settings();
        assert_eq!(app.editors.map.len(), 1);
        assert!(app.view == View::Workspace);
        assert_eq!(app.focused, Some(WindowKind::Editor(id)));
        // The editor saves with `write_atomic`; the poll sees the new mtime and reloads.
        std::thread::sleep(Duration::from_millis(20));
        editor::write_atomic(&file, "{\"font_size\": 20}\n").unwrap();
        app.poll_config(Instant::now() + config::POLL);
        let msg = app.events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        app.on_msg(msg);
        assert_eq!(app.config.font_size, 20.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn chord_and_plain_shortcuts_drive_the_app() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let frame = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                events,
                ..Default::default()
            };
            ctx.run_pass(input, |ctx| app.handle_shortcuts(ctx))
                .drop_without_applying_deltas();
        };
        frame(&mut app, vec![key(egui::Key::B)]);
        assert!(!app.sidebar_visible);
        frame(&mut app, vec![key(egui::Key::K)]);
        assert!(app.chord.armed(Instant::now()) && !app.keymaps_open);
        frame(&mut app, vec![key(egui::Key::S)]);
        assert!(app.keymaps_open);
        frame(&mut app, vec![key(egui::Key::P)]);
        assert!(app.file_picker.is_some() && app.picker.is_none());
        app.file_picker = None;
        // Cmd+P must be released first, or egui reads the next P press as a key repeat.
        let p = |pressed, modifiers| egui::Event::Key {
            key: egui::Key::P,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers,
        };
        frame(&mut app, vec![p(false, egui::Modifiers::COMMAND)]);
        let cmd_shift = egui::Modifiers::COMMAND | egui::Modifiers::SHIFT;
        frame(&mut app, vec![p(true, cmd_shift)]);
        assert!(app.picker.is_some() && app.file_picker.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_forces_the_next_running_poll_and_a_new_list_read() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.running_checked = Some(Instant::now());
        let before = app.home.generation;
        app.refresh_sessions();
        assert!(app.running_checked.is_none());
        assert!(app.home.generation > before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_windows_are_saved_and_restored_in_order() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let file = crate::windows::saved::path(&dir.join("settings.json"));
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.windows_file = Some(file.clone());
        let (a, b) = (SessionId::new(), SessionId::new());
        app.add_window(WindowKind::Session(a));
        app.add_window(WindowKind::Session(b));
        app.drop_window(WindowKind::Session(a));
        app.add_window(WindowKind::Session(a));
        let want = vec![Saved::Session(b), Saved::Session(a)];
        // The write runs on the blocking pool.
        let deadline = Instant::now() + Duration::from_secs(5);
        while crate::windows::saved::load(&file) != want && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(crate::windows::saved::load(&file), want);
        let mut again = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace2.db"));
        again.restore_windows(file);
        assert_eq!(
            again.open_windows,
            vec![WindowKind::Session(b), WindowKind::Session(a)]
        );
        assert!(again.view == View::Workspace);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_windows_off_reopens_nothing_and_clears_the_list() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let file = crate::windows::saved::path(&dir.join("settings.json"));
        crate::windows::saved::save(&file, &[Saved::Session(SessionId::new())]).unwrap();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.config.restore_windows = false;
        app.restore_windows(file.clone());
        assert!(app.open_windows.is_empty() && app.restoring.is_empty());
        app.add_window(WindowKind::Session(SessionId::new()));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !crate::windows::saved::load(&file).is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(crate::windows::saved::load(&file).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_window_that_fails_to_reopen_is_skipped_quietly() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let file = crate::windows::saved::path(&dir.join("settings.json"));
        let (gone, good) = (SessionId::new(), SessionId::new());
        let (missing, present) = (dir.join("missing.rs"), dir.join("present.rs"));
        crate::windows::saved::save(
            &file,
            &[
                Saved::Session(gone),
                Saved::File(missing.clone()),
                Saved::Session(good),
                Saved::File(present.clone()),
            ],
        )
        .unwrap();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.restore_windows(file);
        let event = |id, kind| {
            UiMsg::App(Box::new(AppEvent {
                session_id: Some(id),
                kind,
            }))
        };
        app.on_msg(event(gone, AppEventKind::Error("not found".into())));
        app.on_msg(UiMsg::FileOpened {
            path: missing,
            content: Err("No such file".into()),
        });
        app.on_msg(UiMsg::FileOpened {
            path: present.clone(),
            content: Ok(Box::new(
                editor::FileContent::Text("fn main() {}".into()).into(),
            )),
        });
        // Only the failed ones went, with no error shown; the rest kept their place.
        assert!(app.errors.current().is_none());
        let editor = app.editors.find_path(&present).expect("editor opened");
        assert_eq!(
            app.open_windows,
            vec![WindowKind::Session(good), WindowKind::Editor(editor)]
        );
        // An error for a session that was not being restored is reported as usual.
        app.on_msg(event(SessionId::new(), AppEventKind::Error("other".into())));
        assert!(app.errors.current().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_or_closing_a_window_retiles_and_clears_maximize() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let (a, b, c) = (
            WindowKind::Session(SessionId::new()),
            WindowKind::Session(SessionId::new()),
            WindowKind::Session(SessionId::new()),
        );
        app.add_window(a);
        app.maximized = Some(a);
        app.tiling.auto = false;
        app.add_window(b);
        assert!(app.maximized.is_none() && app.tiling.auto);
        app.tiling.auto = false;
        app.add_window(b);
        assert!(!app.tiling.auto, "an already open window changes nothing");
        app.add_window(c);
        assert!(app.tiling.auto);
        app.tiling.auto = false;
        app.drop_window(b);
        assert!(app.tiling.auto && app.open_windows == vec![a, c]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &std::path::Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Ok(Vec::new())
        }
    }

    fn new_session_row() -> Session {
        let now = OffsetDateTime::now_utc();
        Session {
            origin: xade_core::SessionOrigin::default(),
            id: SessionId::new(),
            workspace_id: WorkspaceId::new(),
            provider_id: xade_core::ProviderId::Claude,
            provider_session_id: None,
            title: "t".into(),
            preview_snippet: String::new(),
            model_id: "opus".into(),
            effort: xade_core::Effort::Default,
            sent_model_id: String::new(),
            sent_effort: xade_core::Effort::Default,
            auto_mode: false,
            usage: xade_core::UsageTotals::default(),
            created_at: now,
            updated_at: now,
            multi_session_id: None,
            agent_handle: None,
        }
    }

    #[test]
    fn a_snapshot_turn_is_xades_own_until_it_is_deleted() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let throwaway = |active| AppEvent {
            session_id: None,
            kind: AppEventKind::Throwaway {
                provider_session_id: "psid-1".into(),
                active,
            },
        };
        assert!(!app.live_provider_ids().contains("psid-1"));
        app.on_app_event(throwaway(true));
        assert!(app.live_provider_ids().contains("psid-1"));
        // A poll that lists it (a child of Xade) is no change in what runs elsewhere.
        let entry = RunningSession {
            provider_session_id: "psid-1".into(),
            state: xade_core::RunState::Busy,
            location: "SDK".into(),
            pid: 1,
        };
        app.on_running(Vec::new(), Vec::new());
        app.on_running(vec![entry], Vec::new());
        assert!(app.running.is_empty() && !app.running_import_due);
        app.on_app_event(throwaway(false));
        assert!(!app.live_provider_ids().contains("psid-1"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_chat_link_to_a_web_page_goes_to_the_browser_and_others_to_the_editor() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        app.open_chat_link(dir.join("page.HTML"));
        assert_eq!(app.media.canvases.take_jobs().len(), 1);
        assert!(
            app.events_rx.try_recv().is_err(),
            "not read into the editor"
        );
        app.open_chat_link(dir.join("notes.md"));
        assert!(app.media.canvases.take_jobs().is_empty());
        let msg = app.events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(msg, UiMsg::FileOpened { .. }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn renaming_updates_the_window_and_card_and_sends_one_command() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let mut session = new_session_row();
        session.title = "old".into();
        let id = session.id;
        app.insert_vm(session, Vec::new());

        app.rename_session(id, "  new name ".into());
        assert_eq!(app.sessions[&id].session.title, "new name");
        match cmds.try_recv() {
            Ok(ManagerCmd::Rename { session_id, title }) => {
                assert_eq!((session_id, title.as_str()), (id, "new name"));
            }
            _ => panic!("expected Rename"),
        }
        // Unchanged and empty names send nothing.
        app.rename_session(id, "new name".into());
        app.rename_session(id, "   ".into());
        assert!(cmds.try_recv().is_err());
        assert_eq!(app.sessions[&id].session.title, "new name");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_fork_reads_the_prompt_file_off_thread_and_stays_off_until_it_ends() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        app.config_watch = Some(config::Watch::new(dir.join("settings.json")));
        std::fs::create_dir_all(dir.join("prompts")).unwrap();
        std::fs::write(dir.join("prompts/mine.md"), "my prompt").unwrap();
        app.config.fork_handoff_prompt = PathBuf::from("prompts/mine.md");
        std::fs::write(dir.join("prompts/resume.md"), "my resume").unwrap();
        app.config.fork_resume_prompt = PathBuf::from("prompts/resume.md");
        let session = new_session_row();
        let id = session.id;
        app.insert_vm(session, Vec::new());

        app.fork_session(id, ProviderId::Claude);
        assert!(
            app.sessions[&id].fork_preparing,
            "off at once, before the read"
        );
        assert!(
            cmds.try_recv().is_err(),
            "nothing is sent before the file is read"
        );
        pump(&mut app);
        match cmds.try_recv() {
            Ok(ManagerCmd::Fork {
                session_id,
                provider,
                handoff_prompt,
                resume_prompt,
            }) => assert_eq!(
                (session_id, provider, handoff_prompt.as_str(), resume_prompt),
                (id, ProviderId::Claude, "my prompt", "my resume".to_string())
            ),
            _ => panic!("no Fork sent"),
        }
        assert!(app.warning_text().is_none());

        // The manager's events keep it off, then clear it, for the source session.
        let event = |kind| AppEvent {
            session_id: Some(id),
            kind,
        };
        app.on_app_event(event(AppEventKind::ForkPreparing { from: id }));
        assert!(app.sessions[&id].fork_preparing);
        // An unrelated error for the source does not end the fork.
        app.on_app_event(event(AppEventKind::Error("nope".into())));
        assert!(app.sessions[&id].fork_preparing);
        // A failed fork ends it, and shows its message like any error.
        assert_eq!(app.errors.pending(), 1, "the unrelated error");
        app.on_app_event(event(AppEventKind::ForkFailed {
            from: id,
            message: "Could not fork the session: x".into(),
        }));
        assert!(!app.sessions[&id].fork_preparing);
        assert_eq!(app.errors.pending(), 2);
        app.errors.dismiss();
        let (report, _) = app.errors.current().unwrap();
        assert!(report.message.contains("Could not fork"));
        app.on_app_event(event(AppEventKind::ForkPreparing { from: id }));
        app.on_app_event(AppEvent {
            session_id: Some(SessionId::new()),
            kind: AppEventKind::SessionForked {
                from: id,
                session_id: SessionId::new(),
            },
        });
        assert!(!app.sessions[&id].fork_preparing);

        // A missing file sends the bundled prompt and warns.
        while cmds.try_recv().is_ok() {}
        app.config.fork_handoff_prompt = PathBuf::from("prompts/gone.md");
        app.config.fork_resume_prompt = PathBuf::from("prompts/gone-resume.md");
        app.fork_session(id, ProviderId::Claude);
        pump_until_fork(&mut app, &mut cmds);
        match cmds.try_recv() {
            Ok(ManagerCmd::Fork {
                handoff_prompt,
                resume_prompt,
                ..
            }) => {
                assert_eq!(handoff_prompt, config::BUNDLED_FORK_PROMPT);
                assert_eq!(resume_prompt, config::BUNDLED_FORK_RESUME_PROMPT);
            }
            _ => panic!("no Fork sent"),
        }
        assert!(app
            .warning_text()
            .is_some_and(|w| w.contains("gone.md") && w.contains("gone-resume.md")));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn dropped_files_become_mentions_without_a_pointer_position() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let session = new_session_row();
        let id = session.id;
        app.insert_vm(session, Vec::new());
        app.sessions.get_mut(&id).unwrap().cwd = dir.clone();
        app.add_window(WindowKind::Session(id));
        app.focus(WindowKind::Session(id));
        app.view = View::Workspace;
        std::fs::write(dir.join("a.rs"), "x").unwrap();
        std::fs::write(dir.join("b.rs"), "x").unwrap();

        // A drag from Finder on macOS carries no pointer position.
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            dropped_files: vec![std::sync::Arc::new(Dropped(dir.join("a.rs")))],
            ..Default::default()
        };
        ctx.run_pass(raw, |ctx| app.handle_drops(ctx))
            .drop_without_applying_deltas();
        assert_eq!(app.sessions[&id].input, "@a.rs ");
        assert!(app.warning_text().is_none());

        // On Home there is no session window to receive it.
        app.view = View::Home;
        let raw = egui::RawInput {
            dropped_files: vec![std::sync::Arc::new(Dropped(dir.join("b.rs")))],
            ..Default::default()
        };
        ctx.run_pass(raw, |ctx| app.handle_drops(ctx))
            .drop_without_applying_deltas();
        assert_eq!(app.sessions[&id].input, "@a.rs ");
        assert!(app.warning_text().is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drop_target_prefers_the_window_under_the_pointer() {
        let (a, b) = (SessionId::new(), SessionId::new());
        let rect = |x: f32| egui::Rect::from_min_size(egui::pos2(x, 0.0), egui::vec2(100.0, 100.0));
        let rects = [(a, rect(0.0)), (b, rect(100.0))];
        assert_eq!(
            drop_target(Some(egui::pos2(150.0, 5.0)), &rects, Some(a)),
            Some(b)
        );
        assert_eq!(
            drop_target(Some(egui::pos2(500.0, 5.0)), &rects, Some(a)),
            Some(a)
        );
        assert_eq!(drop_target(None, &rects, Some(b)), Some(b));
        assert_eq!(drop_target(None, &rects, None), None);
    }

    fn test_app(rt: &tokio::runtime::Runtime) -> (App, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        (app, dir)
    }

    #[test]
    fn backup_results_are_reported_and_a_checked_file_waits_for_confirmation() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let title = |app: &App| app.errors.current().map(|(r, _)| r.title.clone());

        app.on_msg(UiMsg::BackupValidated(Err("not a backup".into())));
        assert!(app.errors.current().is_none());
        assert!(matches!(
            app.pending_import.as_ref(),
            Some(backup_modal::PendingImport::Refused(r)) if r == "not a backup"
        ));
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            backup_modal::show(&mut app, ui.ctx())
        });
        out.textures_delta.clear();
        app.pending_import = None;
        app.on_msg(UiMsg::BackupExported(Err("disk full".into())));
        assert_eq!(title(&app).as_deref(), Some("Export failed"));
        app.errors.dismiss();
        app.on_msg(UiMsg::BackupImported(Err("rolled back".into())));
        assert_eq!(title(&app).as_deref(), Some("Import failed"));
        app.errors.dismiss();

        // A real export, read back: it waits in `pending_import`, and Cancel drops it.
        let file = dir.join("backup.json");
        let paths = app.backup_paths();
        rt.block_on(backup::export_to_path(
            &app.writer,
            &app.reader,
            &paths,
            &file,
        ))
        .unwrap();
        let validated = backup::read_and_validate(&file).unwrap();
        app.on_msg(UiMsg::BackupValidated(Ok(validated)));
        assert!(
            matches!(
                app.pending_import,
                Some(backup_modal::PendingImport::Confirm(_))
            ) && app.errors.current().is_none()
        );
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            backup_modal::show(&mut app, ui.ctx())
        });
        out.textures_delta.clear();
        assert!(app.pending_import.is_some(), "drawing never decides");

        app.on_msg(UiMsg::BackupImported(Ok(backup::ImportOutcome::default())));
        assert!(app
            .warning_text()
            .is_some_and(|w| w.starts_with("Backup imported")));
        assert!(app.errors.current().is_none());
        app.on_msg(UiMsg::BackupImported(Ok(backup::ImportOutcome {
            warnings: vec!["Could not write x".into()],
            ..backup::ImportOutcome::default()
        })));
        assert_eq!(
            title(&app).as_deref(),
            Some("Backup imported, but some files were not written")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn closing_the_window_waits_for_shutdown_without_panicking() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        // `for_test` drops the manager's end, which would skip the wait entirely.
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        rt.spawn(async move {
            if let Some(ManagerCmd::ShutdownAll(done)) = cmds.recv().await {
                let _ = done.send(());
            }
        });
        let started = Instant::now();
        eframe::App::on_exit(&mut app);
        assert!(
            started.elapsed() < Duration::from_secs(4),
            "did not wait for the ack"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    /// One frame of the update, and of the overlay when the window is `drawn`, as a close
    /// request arrives or not; returns the window commands it sent.
    fn quit_frame(
        app: &mut App,
        ctx: &egui::Context,
        drawn: bool,
        close_requested: bool,
    ) -> Vec<egui::ViewportCommand> {
        let mut input = egui::RawInput::default();
        if close_requested {
            let root = input.viewports.entry(egui::ViewportId::ROOT).or_default();
            root.events.push(egui::ViewportEvent::Close);
        }
        let mut out = ctx.run_ui(input, |ui| {
            app.update(ui.ctx());
            if drawn {
                app.loading_overlay(ui.ctx());
            }
        });
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT]
            .commands
            .clone()
    }

    #[test]
    fn a_close_waits_behind_the_overlay_until_the_sessions_end() {
        use egui::ViewportCommand::{CancelClose, Close};
        let rt = tokio::runtime::Runtime::new().unwrap();
        // A hidden window is updated but never drawn, and has to close all the same.
        for drawn in [true, false] {
            let dir = std::env::temp_dir().join(format!("xade-app-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&dir).unwrap();
            let ctx = egui::Context::default();
            let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
            let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
            app.cmd_tx = tx;
            assert!(quit_frame(&mut app, &ctx, drawn, true).contains(&CancelClose));
            let done = loop {
                match cmds.try_recv() {
                    Ok(ManagerCmd::ShutdownAll(done)) => break done,
                    Ok(_) => {}
                    Err(e) => panic!("no shutdown was asked for: {e}"),
                }
            };
            // Still ending: the window stays, also when asked to close again.
            for close_requested in [false, true, false] {
                let sent = quit_frame(&mut app, &ctx, drawn, close_requested);
                assert!(!sent.contains(&Close), "{sent:?}");
                assert_eq!(sent.contains(&CancelClose), close_requested);
            }
            done.send(()).unwrap();
            let started = Instant::now();
            while !quit_frame(&mut app, &ctx, drawn, false).contains(&Close) {
                assert!(started.elapsed() < Duration::from_secs(4), "never closed");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(!quit_frame(&mut app, &ctx, drawn, true).contains(&CancelClose));
            // The wait is over, so `on_exit` asks for no second one.
            while cmds.try_recv().is_ok() {}
            eframe::App::on_exit(&mut app);
            assert!(cmds.try_recv().is_err());
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn a_file_gets_its_window_before_it_is_read_and_cannot_be_saved_until_then() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let path = dir.join("note.md");
        std::fs::write(&path, "kept").unwrap();
        app.open_path(path.clone());
        let id = app.editors.find_path(&path).expect("a window at once");
        assert!(app.editors.map[&id].loading);
        assert_eq!(app.focused, Some(WindowKind::Editor(id)));
        // Saving now would write the empty window over the file.
        app.save_editor(id, false, false);
        assert!(!app.editors.map[&id].busy);
        pump(&mut app);
        let vm = &app.editors.map[&id];
        assert!(!vm.loading && vm.text == "kept");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "kept");
        // Closed while it is read: the result opens nothing.
        app.request_close_editor(id);
        app.open_path(path.clone());
        let id = app.editors.find_path(&path).unwrap();
        app.request_close_editor(id);
        pump(&mut app);
        assert!(app.editors.map.is_empty() && app.open_windows.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Folds in bridge messages until one sends a `Fork` (other tasks report on the same channel).
    fn pump_until_fork(app: &mut App, cmds: &mut tokio::sync::mpsc::UnboundedReceiver<ManagerCmd>) {
        for _ in 0..20 {
            if !cmds.is_empty() {
                return;
            }
            pump(app);
        }
    }

    /// Waits for the next bridge message and folds it in.
    fn pump(app: &mut App) {
        let msg = app
            .events_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("bridge message");
        app.on_msg(msg);
    }

    #[test]
    fn an_unchanged_editor_poll_is_silent_and_a_changed_file_reloads() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let path = dir.join("note.md");
        std::fs::write(&path, "one").unwrap();
        let id = app.editors.create(Some(path.clone()), "one".into());
        let ctx = egui::Context::default();
        app.editors.checked = None;
        app.check_editors(&ctx, false);
        assert!(app.editors.checking);
        pump(&mut app);
        assert!(!app.editors.checking);
        assert_eq!(app.editors.map[&id].text, "one");
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(&path, "two").unwrap();
        app.editors.checked = None;
        app.check_editors(&ctx, false);
        pump(&mut app);
        assert!(!app.editors.checking);
        assert_eq!(app.editors.map[&id].text, "two");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn save_writes_atomically_and_clears_dirty() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let path = dir.join("note.md");
        let id = app.editors.create(Some(path.clone()), String::new());
        {
            let vm = app.editors.map.get_mut(&id).unwrap();
            vm.text = "hello".into();
            vm.dirty = true;
            vm.revision = 1;
        }
        app.save_editor(id, false, false);
        pump(&mut app);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "hello");
        assert!(!app.editors.map[&id].dirty && !app.editors.map[&id].busy);
        assert!(app.errors.current().is_none());
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
        // An edit made while a save is in flight keeps the editor dirty.
        {
            let vm = app.editors.map.get_mut(&id).unwrap();
            vm.text = "hello!".into();
            vm.dirty = true;
            vm.revision = 2;
        }
        app.save_editor(id, false, false);
        app.editors.map.get_mut(&id).unwrap().revision = 3;
        pump(&mut app);
        assert!(app.editors.map[&id].dirty);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirty_close_asks_and_each_choice_acts() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let path = dir.join("a.md");
        let make = |app: &mut App, dirty: bool| {
            let id = app.editors.create(Some(path.clone()), "x".into());
            app.editors.map.get_mut(&id).unwrap().dirty = dirty;
            app.focus(WindowKind::Editor(id));
            id
        };
        // Clean: closes at once.
        let id = make(&mut app, false);
        app.request_close_editor(id);
        assert!(app.editors.map.is_empty() && app.open_windows.is_empty());
        // Dirty: asks; Cancel keeps it.
        let id = make(&mut app, true);
        app.request_close_editor(id);
        assert_eq!(app.editors.pending_close, Some(id));
        app.resolve_close(id, CloseChoice::Cancel);
        assert!(app.editors.pending_close.is_none() && app.editors.map.contains_key(&id));
        // Don't Save: closes without writing.
        app.request_close_editor(id);
        app.resolve_close(id, CloseChoice::DontSave);
        assert!(app.editors.map.is_empty() && !path.exists());
        // Save: writes, then closes.
        let id = make(&mut app, true);
        app.request_close_editor(id);
        app.resolve_close(id, CloseChoice::Save);
        pump(&mut app);
        assert!(app.editors.map.is_empty() && app.open_windows.is_empty());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "x");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dirty_close_modal_draws_for_the_pending_editor() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let id = app.editors.create(None, "x".into());
        app.editors.map.get_mut(&id).unwrap().dirty = true;
        app.focus(WindowKind::Editor(id));
        app.request_close_editor(id);
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 800.0),
                )),
                ..Default::default()
            };
            ctx.run_pass(input, |ctx| app.editor_modal(ctx))
                .drop_without_applying_deltas();
        }
        assert_eq!(app.editors.pending_close, Some(id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_editor_ignores_image_windows() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let path = dir.join("shot.png");
        let original = b"original-bytes";
        std::fs::write(&path, original).unwrap();
        let pixels = egui::ColorImage::filled([8, 8], egui::Color32::RED);
        let id = app.editors.create_image(path.clone(), pixels);
        app.focus(WindowKind::Editor(id));
        app.save_editor(id, false, false);
        assert!(!app.editors.map[&id].busy);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_panic_in_a_step_is_reported_and_does_not_propagate() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        assert!(app.guarded("test step", |_| {}));
        assert!(app.errors.current().is_none());
        let finished = app.guarded("test step", |_| panic!("boom in a handler"));
        assert!(!finished);
        let (report, count) = app.errors.current().unwrap();
        assert_eq!(count, 1);
        assert!(
            report.message.contains("boom in a handler") && report.message.contains("test step")
        );
        // The same panic again collapses into one entry.
        app.guarded("test step", |_| panic!("boom in a handler"));
        assert_eq!(app.errors.current().unwrap().1, 2);
        assert_eq!(app.errors.pending(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A panic while drawing still ends the frame: the empty panel and the error modal are
    /// drawn, and the next frame draws normally.
    #[test]
    fn a_panic_while_drawing_finishes_the_frame_with_the_modal() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        let ctx = egui::Context::default();
        theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 800.0));
        let frame = |app: &mut App, panics: bool| {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                app.guarded_ui(ui, |app, ui| {
                    if panics {
                        panic!("draw failed");
                    }
                    app.draw(ui);
                });
            });
            out.textures_delta.clear();
            out.shapes
        };
        let has_text = |shapes: &[egui::epaint::ClippedShape], needle: &str| {
            fn walk(s: &egui::Shape, needle: &str) -> bool {
                match s {
                    egui::Shape::Text(t) => t.galley.text().contains(needle),
                    egui::Shape::Vec(l) => l.iter().any(|s| walk(s, needle)),
                    _ => false,
                }
            }
            shapes.iter().any(|c| walk(&c.shape, needle))
        };
        frame(&mut app, true);
        let shapes = frame(&mut app, false);
        assert!(
            has_text(&shapes, "Xade hit an internal error"),
            "modal shown"
        );
        assert!(has_text(&shapes, "Dismiss"));
        assert_eq!(app.errors.current().map(|(_, n)| n), Some(1));
        app.errors.dismiss();
        let shapes = frame(&mut app, false);
        assert!(!has_text(&shapes, "Dismiss"), "modal gone once dismissed");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_entry_point_opens_the_local_models_screen() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        let ctx = egui::Context::default();
        app.update(&ctx);
        assert!(!app.local_models_open);
        // The menu, the Status button and the guide button set the flag.
        app.status_open = true;
        app.open_local_models = true;
        app.update(&ctx);
        assert!(app.local_models_open && !app.status_open && !app.open_local_models);
        // The session model picker has no handle on the app: it asks through the context.
        app.local_models_open = false;
        crate::agents::local_models::request_open(&ctx);
        app.update(&ctx);
        assert!(app.local_models_open);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_dead_writer_shows_saving_is_disabled_once() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        let ctx = egui::Context::default();
        app.update(&ctx);
        assert!(app.errors.current().is_none());
        app.writer.send(WriteOp::Poison).unwrap();
        for _ in 0..200 {
            app.update(&ctx);
            if app.errors.current().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let (report, _) = app.errors.current().expect("writer death reported");
        assert_eq!(report.title, "Saving is disabled");
        app.update(&ctx);
        assert_eq!(app.errors.current().unwrap().1, 1, "reported only once");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn warnings_expire_and_repeats_are_not_stacked() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        assert!(app.warning_text().is_none());
        app.warn("settings.json: bad");
        assert_eq!(app.warning_text(), Some("settings.json: bad"));
        assert!(app.errors.current().is_none(), "warnings get no modal");
        app.warning = app
            .warning
            .take()
            .map(|(m, at)| (m, at - WARNING_TTL - Duration::from_secs(1)));
        assert!(app.warning_text().is_none());
        // An expired warning is dropped, so it no longer asks for an immediate frame forever.
        app.update(&egui::Context::default());
        assert!(app.warning.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_tree_refresh_skips_a_hidden_sidebar_and_unchanged_listings() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        let folder = dir.join("tree");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.txt"), "").unwrap();
        assert!(app.tree.toggle(&folder));
        let listing = file_tree::read_listing(&folder);
        app.tree.loaded(&folder, listing);
        // Waits up to `ms` for the refresh to report the folder.
        let listed = |app: &App, ms: u64| {
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                if let Ok(UiMsg::DirListed { .. }) = app.events_rx.try_recv() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        };

        app.sidebar_visible = false;
        app.refresh_tree();
        assert!(app.tree_checked.is_none(), "hidden: not even scheduled");

        app.sidebar_visible = true;
        app.refresh_tree();
        assert!(app.tree_checked.is_some());
        assert!(!listed(&app, 300), "unchanged listing not sent");

        std::fs::write(folder.join("b.txt"), "").unwrap();
        app.tree_checked = None;
        app.refresh_tree();
        assert!(listed(&app, 5000), "a changed listing is sent");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn target_folder_prefers_workspace_then_session_then_home() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, dir) = test_app(&rt);
        assert_eq!(app.target_dir(), dirs::home_dir().unwrap());
        let ws = Workspace {
            id: WorkspaceId::new(),
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        };
        app.home.scope = Some(ws.id);
        app.home.workspaces = vec![ws];
        assert_eq!(app.target_dir(), dir);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn two_provider_app(rt: &tokio::runtime::Runtime) -> (App, std::path::PathBuf) {
        let (mut app, dir) = test_app(rt);
        app.providers = vec![
            Arc::new(StubProvider::claude()),
            Arc::new(StubProvider::antigravity()),
        ];
        (app, dir)
    }

    fn fail(app: &mut App, id: ProviderId, e: ProviderError) {
        app.home.preflight.insert(id, Err(e));
    }

    #[test]
    fn a_not_installed_provider_is_hidden_while_another_is_shown() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        assert_eq!(app.visible_providers(), vec![claude, agy]);
        assert_eq!(app.selectable_providers(), vec![claude, agy]);

        // Antigravity missing: Claude-only users see today's UI.
        fail(&mut app, agy, ProviderError::NotInstalled);
        assert_eq!(app.visible_providers(), vec![claude]);
        assert_eq!(app.selectable_providers(), vec![claude]);
        assert!(app.available(claude) && !app.available(agy));

        // Installed but signed out: shown, with its error, but not selectable.
        fail(&mut app, agy, ProviderError::NotLoggedIn);
        assert_eq!(app.visible_providers(), vec![claude, agy]);
        assert_eq!(app.selectable_providers(), vec![claude]);
        let text = app.unavailable_text(agy).unwrap();
        assert!(text.starts_with("Antigravity is not available: "), "{text}");

        // Claude missing, Antigravity fine: only Antigravity shows.
        app.home.preflight.remove(&agy);
        fail(&mut app, claude, ProviderError::NotInstalled);
        assert_eq!(app.visible_providers(), vec![agy]);
        assert_eq!(app.new_provider(), Some(agy));

        // Neither installed: no provider is shown (never falls back to Claude).
        fail(&mut app, agy, ProviderError::NotInstalled);
        assert!(app.visible_providers().is_empty());
        assert!(!app.any_available() && app.new_provider().is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_a_folder_survives_a_workspace_list_read_before_it_was_added() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let added = Workspace {
            id: WorkspaceId::new(),
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        };
        app.on_msg(UiMsg::Workspaces(1, Vec::new()));
        app.on_msg(UiMsg::OpenWorkspace(2, added.id, vec![added.clone()]));
        // A stale workspace read arriving *after* OpenWorkspace must not wipe home.scope.
        app.on_msg(UiMsg::Workspaces(1, Vec::new()));
        assert_eq!(app.home.scope, Some(added.id));
        assert_eq!(app.home.workspaces.len(), 1);
        // A newer read taken after the write keeps scope intact.
        app.on_msg(UiMsg::Workspaces(3, vec![added]));
        assert_eq!(app.home.scope, Some(app.home.workspaces[0].id));
        let cmd = rt
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), cmds.recv()).await })
            .unwrap();
        assert!(matches!(cmd, Some(ManagerCmd::Create { .. })));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_new_session_provider_is_the_pick_then_the_last_then_the_first_available() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        assert_eq!(app.new_provider(), Some(claude));
        app.on_msg(UiMsg::LastProvider(Some(agy)));
        assert_eq!(app.new_provider(), Some(agy));
        app.home.provider_pick = Some(claude);
        assert_eq!(app.new_provider(), Some(claude));
        // An unavailable choice is skipped.
        fail(&mut app, claude, ProviderError::NotLoggedIn);
        assert_eq!(app.new_provider(), Some(agy));
        app.home.provider_pick = Some(agy);
        fail(&mut app, agy, ProviderError::NotLoggedIn);
        assert_eq!(app.new_provider(), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Runs `new_session` and returns the `Create` it sent.
    fn created(
        rt: &tokio::runtime::Runtime,
        app: &mut App,
    ) -> (ProviderId, String, xade_core::Effort, bool) {
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        app.new_session();
        let cmd = rt
            .block_on(async { tokio::time::timeout(Duration::from_secs(5), cmds.recv()).await })
            .unwrap()
            .unwrap();
        let ManagerCmd::Create {
            provider,
            model_id,
            effort,
            auto_mode,
            ..
        } = cmd
        else {
            panic!("not a Create");
        };
        (provider, model_id, effort, auto_mode)
    }

    fn stored(
        app: &App,
        ws: WorkspaceId,
        provider: ProviderId,
        model: &str,
        effort: xade_core::Effort,
    ) {
        let mut row = new_session_row();
        row.workspace_id = ws;
        row.provider_id = provider;
        row.model_id = model.into();
        row.effort = effort;
        row.origin = xade_core::SessionOrigin::Xade;
        app.writer.send(WriteOp::InsertSession(row)).unwrap();
        app.writer.flush().unwrap();
    }

    #[test]
    fn new_session_uses_the_picked_provider_and_only_its_own_last_choice() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        let ws = WorkspaceId::new();
        app.home.workspaces = vec![Workspace {
            id: ws,
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        }];
        app.home.scope = Some(ws);
        app.writer
            .send(WriteOp::UpsertWorkspace(app.home.workspaces[0].clone()))
            .unwrap();
        // Only Claude has a stored session, with a Claude-only model and effort.
        stored(&app, ws, claude, "opus", xade_core::Effort::High);

        app.home.provider_pick = Some(agy);
        let (p, model, effort, _) = created(&rt, &mut app);
        assert_eq!(p, agy);
        assert_eq!(
            model, "gemini-4-neon",
            "the provider default, not a Claude id"
        );
        assert_eq!(effort, xade_core::Effort::Default);

        app.home.provider_pick = Some(claude);
        let (p, model, effort, _) = created(&rt, &mut app);
        assert_eq!(
            (p, model.as_str(), effort),
            (claude, "opus", xade_core::Effort::High)
        );

        // An effort the model does not offer falls back to Default.
        stored(&app, ws, agy, "gemini-4-neon", xade_core::Effort::Max);
        app.home.provider_pick = Some(agy);
        let (p, model, effort, _) = created(&rt, &mut app);
        assert_eq!((p, model.as_str()), (agy, "gemini-4-neon"));
        assert_eq!(effort, xade_core::Effort::Default);

        // With the pick unavailable, nothing is created for it.
        fail(&mut app, agy, ProviderError::NotLoggedIn);
        fail(&mut app, claude, ProviderError::NotLoggedIn);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        app.new_session();
        assert!(cmds.try_recv().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_is_blocked_only_for_the_provider_that_is_unavailable() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let mut claude_row = new_session_row();
        claude_row.provider_id = ProviderId::Claude;
        let mut agy_row = new_session_row();
        agy_row.provider_id = ProviderId::Antigravity;
        let (claude_id, agy_id) = (claude_row.id, agy_row.id);
        app.insert_vm(claude_row, Vec::new());
        app.insert_vm(agy_row, Vec::new());
        // An errored session is not live, so `open_session` sends `Open` for it.
        for vm in app.sessions.values_mut() {
            vm.status = SessionStatus::Error("x".into());
        }
        fail(
            &mut app,
            ProviderId::Antigravity,
            ProviderError::NotLoggedIn,
        );

        app.open_session(agy_id);
        assert!(cmds.try_recv().is_err(), "Antigravity is blocked");
        let text = app.warning_text().unwrap();
        assert!(text.starts_with("Antigravity is not available"), "{text}");
        app.open_session_background(agy_id);
        assert!(cmds.try_recv().is_err());

        app.open_session(claude_id);
        assert!(
            matches!(cmds.try_recv(), Ok(ManagerCmd::Open { session_id }) if session_id == claude_id)
        );
        assert!(app.open_windows.contains(&WindowKind::Session(claude_id)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_reruns_one_provider_and_a_recovery_starts_the_import() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let agy = ProviderId::Antigravity;
        fail(&mut app, agy, ProviderError::NotLoggedIn);
        app.retry_preflight(agy);
        let msg = app.events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let UiMsg::Preflight(id, result) = msg else {
            panic!("not a Preflight");
        };
        assert_eq!(id, agy, "only the retried provider reports");
        assert!(app.events_rx.try_recv().is_err());
        app.on_msg(UiMsg::Preflight(id, result));
        assert!(app.available(agy));
        assert!(matches!(cmds.try_recv(), Ok(ManagerCmd::ImportProvider(p)) if p == agy));
        // A provider that was already fine does not re-import.
        app.on_msg(UiMsg::Preflight(agy, Ok(())));
        assert!(cmds.try_recv().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refresh_sessions_rechecks_failed_providers_before_importing() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        fail(&mut app, agy, ProviderError::NotLoggedIn);
        app.refresh_sessions();
        assert!(app.home.pending.contains(&agy), "the failed one re-checks");
        assert!(!app.home.pending.contains(&claude), "a passing one is left");
        assert!(matches!(cmds.try_recv(), Ok(ManagerCmd::Import)));
        let msg = app.events_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let UiMsg::Preflight(id, result) = msg else {
            panic!("not a Preflight");
        };
        assert_eq!(id, agy);
        app.on_msg(UiMsg::Preflight(id, result));
        assert!(app.available(agy), "the new login shows without a restart");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_provider_still_checking_is_neither_offered_nor_an_error_until_it_reports() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        app.home.pending.insert(agy);
        assert!(app.available(claude) && !app.available(agy));
        assert_eq!(app.selectable_providers(), vec![claude]);
        assert_eq!(app.visible_providers(), vec![claude]);
        assert_eq!(app.preflight_error(agy), None);
        assert_eq!(app.unavailable_text(agy), None);

        // Its report ends the wait and offers it.
        app.on_msg(UiMsg::Preflight(agy, Ok(())));
        assert!(app.home.pending.is_empty());
        assert_eq!(app.selectable_providers(), vec![claude, agy]);
        assert_eq!(app.visible_providers(), vec![claude, agy]);
        assert!(matches!(cmds.try_recv(), Ok(ManagerCmd::ImportProvider(p)) if p == agy));

        // A failure shows as today's error.
        app.home.pending.insert(agy);
        app.on_msg(UiMsg::Preflight(agy, Err(ProviderError::NotLoggedIn)));
        assert_eq!(app.selectable_providers(), vec![claude]);
        assert!(app.unavailable_text(agy).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_window_restore_waits_for_a_pending_provider_when_none_is_usable_yet() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        fail(&mut app, claude, ProviderError::NotInstalled);
        app.home.pending.insert(agy);
        let file = dir.join("windows.json");
        app.restore_windows(file.clone());
        assert_eq!(app.deferred_restore, Some(file.clone()));
        assert!(app.windows_file.is_none());
        app.on_msg(UiMsg::Preflight(agy, Ok(())));
        assert!(app.deferred_restore.is_none());
        assert_eq!(app.windows_file, Some(file));
        assert!(matches!(cmds.try_recv(), Ok(ManagerCmd::ImportProvider(p)) if p == agy));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn startup_loading_hides_home_until_saved_restore_resolves() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        fail(&mut app, claude, ProviderError::NotInstalled);
        app.home.pending.insert(agy);

        // With no saved windows, Home shows right away (no unnecessary loading screen).
        let empty_file = dir.join("empty.json");
        app.restore_windows(empty_file);
        assert!(!app.startup_loading());

        // With a saved session, startup_loading stays true until preflight finishes.
        let file = dir.join("windows.json");
        let saved_id = SessionId::new();
        crate::windows::saved::save(&file, &[Saved::Session(saved_id)]).unwrap();
        app.restore_windows(file.clone());
        assert!(app.startup_loading());

        // Preflight succeeds -> restores session -> switches to Workspace -> not loading.
        app.on_msg(UiMsg::Preflight(agy, Ok(())));
        assert!(app.view == View::Workspace);
        assert!(!app.startup_loading());

        // If all preflights fail instead, startup_loading clears so Home is never stuck.
        let (mut app2, dir2) = two_provider_app(&rt);
        fail(&mut app2, claude, ProviderError::NotInstalled);
        app2.home.pending.insert(agy);
        let file2 = dir2.join("windows.json");
        crate::windows::saved::save(&file2, &[Saved::Session(saved_id)]).unwrap();
        app2.restore_windows(file2);
        assert!(app2.startup_loading());
        app2.on_msg(UiMsg::Preflight(agy, Err(ProviderError::NotInstalled)));
        assert!(!app2.startup_loading());

        // Folder-launch failure clears opening_initial_workspace.
        let (mut app3, dir3) = two_provider_app(&rt);
        app3.opening_initial_workspace = true;
        assert!(app3.startup_loading());
        app3.on_msg(UiMsg::OpenWorkspaceFailed);
        assert!(!app3.startup_loading());

        // Folder launch with pending preflights stays loading until preflights finish/fail.
        fail(&mut app3, claude, ProviderError::NotInstalled);
        app3.home.pending.insert(agy);
        let ws = Workspace {
            id: WorkspaceId::new(),
            root_path: dir3.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        };
        app3.on_msg(UiMsg::OpenWorkspace(1, ws.id, vec![ws]));
        assert!(app3.startup_loading());
        app3.on_msg(UiMsg::Preflight(agy, Err(ProviderError::NotInstalled)));
        assert!(!app3.startup_loading());

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
        let _ = std::fs::remove_dir_all(&dir3);
    }

    #[test]
    fn opening_a_folder_waits_for_pending_providers_before_creating_a_session() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        app.providers.push(Arc::new(StubProvider::opencode()));
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let (claude, agy, opencode) = (
            ProviderId::Claude,
            ProviderId::Antigravity,
            ProviderId::OpenCode,
        );
        fail(&mut app, claude, ProviderError::NotInstalled);
        fail(&mut app, agy, ProviderError::NotInstalled);
        app.home.pending.insert(opencode);
        assert!(app.visible_providers().is_empty());

        let ws = Workspace {
            id: WorkspaceId::new(),
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        };
        app.on_msg(UiMsg::OpenWorkspace(1, ws.id, vec![ws.clone()]));
        assert_eq!(app.deferred_new_session, Some(ws.id));
        assert!(cmds.try_recv().is_err());

        // Switching scope while preflights run must not redirect the deferred session.
        app.home.scope = None;
        app.on_msg(UiMsg::Preflight(opencode, Ok(())));
        assert_eq!(app.deferred_new_session, None);
        let mut saw_create = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match cmds.try_recv() {
                Ok(ManagerCmd::Create {
                    workspace_id,
                    provider,
                    ..
                }) => {
                    assert_eq!(workspace_id, ws.id);
                    assert_eq!(provider, opencode);
                    saw_create = true;
                    break;
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        assert!(saw_create, "expected deferred OpenCode session creation");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deferred_open_workspace_waits_for_last_provider_before_falling_back() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        app.last_provider_loaded = false;
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        app.home.pending.insert(agy);
        // Claude is already available, but last_provider hasn't loaded yet.
        let ws = Workspace {
            id: WorkspaceId::new(),
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        };
        app.on_msg(UiMsg::OpenWorkspace(1, ws.id, vec![ws.clone()]));
        assert_eq!(app.deferred_new_session, Some(ws.id));
        assert!(cmds.try_recv().is_err());

        // LastProvider reports Antigravity, which is still pending -> still wait.
        app.on_msg(UiMsg::LastProvider(Some(agy)));
        assert_eq!(app.deferred_new_session, Some(ws.id));
        assert!(cmds.try_recv().is_err());

        // Antigravity finishes preflight -> creates session on Antigravity (not Claude).
        app.on_msg(UiMsg::Preflight(agy, Ok(())));
        assert_eq!(app.deferred_new_session, None);
        let mut saw_create = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match cmds.try_recv() {
                Ok(ManagerCmd::Create { provider, .. }) => {
                    assert_eq!(provider, agy);
                    assert_ne!(provider, claude);
                    saw_create = true;
                    break;
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
        assert!(saw_create, "expected deferred Create on Antigravity");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_guide_opens_once_when_no_provider_passes_and_goes_when_a_chat_opens() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (claude, agy) = (ProviderId::Claude, ProviderId::Antigravity);
        let missing = || Err(ProviderError::NotInstalled);
        fail(&mut app, claude, ProviderError::NotInstalled);
        app.home.pending.insert(agy);
        app.offer_guide();
        assert!(app.guide.is_none(), "waits for every check");
        app.on_msg(UiMsg::Preflight(agy, missing()));
        assert_eq!(app.open_windows, vec![WindowKind::Guide]);
        assert!(app.view == View::Workspace);

        app.close_guide();
        assert!(app.view == View::Home && app.open_windows.is_empty());
        app.recheck_providers();
        assert_eq!(app.home.pending.len(), 2, "both show as checking");
        app.on_msg(UiMsg::Preflight(claude, missing()));
        app.on_msg(UiMsg::Preflight(agy, missing()));
        assert!(app.guide.is_none(), "a closed guide stays closed");

        app.open_guide();
        let id = SessionId::new();
        app.focus(WindowKind::Session(id));
        assert!(app.guide.is_none());
        assert_eq!(app.open_windows, vec![WindowKind::Session(id)]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Delivers the first `ImportDone`, then returns whether the empty-store check reported.
    fn import_done_reports_no_sessions(app: &mut App) -> bool {
        app.on_app_event(AppEvent {
            session_id: None,
            kind: AppEventKind::ImportDone {
                imported: 0,
                updated: 0,
                pending: 0,
            },
        });
        let deadline = Instant::now() + Duration::from_millis(500);
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            match app.events_rx.recv_timeout(left) {
                Ok(UiMsg::NoSessions) => return true,
                Ok(_) => {}
                Err(_) => break,
            }
        }
        false
    }

    #[test]
    fn the_guide_opens_after_the_first_import_when_no_session_exists() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, _cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        assert!(app.any_available());
        app.offer_guide();
        assert!(app.guide.is_none(), "waits for the first import");
        assert!(import_done_reports_no_sessions(&mut app));
        assert!(app.guide.is_none(), "the count alone opens nothing");
        app.on_msg(UiMsg::NoSessions);
        assert_eq!(app.open_windows, vec![WindowKind::Guide]);
        // Once per run: a later import does not look again.
        app.close_guide();
        assert!(!import_done_reports_no_sessions(&mut app));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_guide_stays_closed_when_any_session_is_stored() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, _cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let ws = WorkspaceId::new();
        app.writer
            .send(WriteOp::UpsertWorkspace(Workspace {
                id: ws,
                root_path: dir.clone(),
                display_name: "w".into(),
                last_opened_at: OffsetDateTime::now_utc(),
                is_open: false,
            }))
            .unwrap();
        stored(
            &app,
            ws,
            ProviderId::Claude,
            "opus",
            xade_core::Effort::High,
        );
        assert!(!import_done_reports_no_sessions(&mut app));
        assert!(app.guide.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn three_providers_filter_and_select_codex_independently() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        app.providers.push(Arc::new(StubProvider::codex()));
        let (claude, agy, codex) = (
            ProviderId::Claude,
            ProviderId::Antigravity,
            ProviderId::Codex,
        );
        assert_eq!(app.visible_providers(), vec![claude, agy, codex]);
        assert_eq!(app.selectable_providers(), vec![claude, agy, codex]);

        // Missing Antigravity still leaves Claude + Codex selectable.
        fail(&mut app, agy, ProviderError::NotInstalled);
        assert_eq!(app.visible_providers(), vec![claude, codex]);
        assert_eq!(app.selectable_providers(), vec![claude, codex]);

        // Picking Codex creates a Codex session with its own default model.
        let ws = WorkspaceId::new();
        app.home.workspaces = vec![Workspace {
            id: ws,
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        }];
        app.home.scope = Some(ws);
        app.writer
            .send(WriteOp::UpsertWorkspace(app.home.workspaces[0].clone()))
            .unwrap();
        app.home.provider_pick = Some(codex);
        let (p, model, _, _) = created(&rt, &mut app);
        assert_eq!(p, codex);
        assert_eq!(model, "gpt-6-luna");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn four_providers_hide_and_select_opencode_independently() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        app.providers.push(Arc::new(StubProvider::codex()));
        app.providers.push(Arc::new(StubProvider::opencode()));
        let (claude, agy, codex, opencode) = (
            ProviderId::Claude,
            ProviderId::Antigravity,
            ProviderId::Codex,
            ProviderId::OpenCode,
        );
        let all = vec![claude, agy, codex, opencode];
        assert_eq!(app.visible_providers(), all);
        assert_eq!(app.selectable_providers(), all);

        fail(&mut app, opencode, ProviderError::NotInstalled);
        assert_eq!(app.visible_providers(), vec![claude, agy, codex]);
        assert_eq!(app.selectable_providers(), vec![claude, agy, codex]);
        app.home.preflight.insert(opencode, Ok(()));

        let ws = WorkspaceId::new();
        app.home.workspaces = vec![Workspace {
            id: ws,
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        }];
        app.home.scope = Some(ws);
        app.writer
            .send(WriteOp::UpsertWorkspace(app.home.workspaces[0].clone()))
            .unwrap();
        app.home.provider_pick = Some(opencode);
        let (p, model, _, _) = created(&rt, &mut app);
        assert_eq!(p, opencode);
        assert_eq!(model, "opencode-go/glm-5.3-flash");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn six_providers_hide_and_select_independently() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        app.providers.push(Arc::new(StubProvider::codex()));
        app.providers.push(Arc::new(StubProvider::opencode()));
        app.providers.push(Arc::new(StubProvider::grok()));
        app.providers.push(Arc::new(StubProvider::copilot()));
        let (claude, agy, codex, opencode, grok, copilot) = (
            ProviderId::Claude,
            ProviderId::Antigravity,
            ProviderId::Codex,
            ProviderId::OpenCode,
            ProviderId::Grok,
            ProviderId::Copilot,
        );
        let all = vec![claude, agy, codex, opencode, grok, copilot];
        assert_eq!(app.visible_providers(), all);
        assert_eq!(app.selectable_providers(), all);

        fail(&mut app, grok, ProviderError::NotInstalled);
        let without_grok = vec![claude, agy, codex, opencode, copilot];
        assert_eq!(app.visible_providers(), without_grok);
        assert_eq!(app.selectable_providers(), without_grok);
        app.home.preflight.insert(grok, Ok(()));

        let ws = WorkspaceId::new();
        app.home.workspaces = vec![Workspace {
            id: ws,
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        }];
        app.home.scope = Some(ws);
        app.writer
            .send(WriteOp::UpsertWorkspace(app.home.workspaces[0].clone()))
            .unwrap();
        app.home.provider_pick = Some(grok);
        let (p, model, _, _) = created(&rt, &mut app);
        assert_eq!(p, grok);
        assert_eq!(model, "grok-4.7");
        app.home.provider_pick = Some(copilot);
        let (p, model, _, _) = created(&rt, &mut app);
        assert_eq!((p, model.as_str()), (copilot, "auto"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multi_events_only_scroll_to_end_on_user_prompts() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let now = OffsetDateTime::now_utc();
        let ws = WorkspaceId::new();
        let multi_id = MultiSessionId::new();
        let member_id = SessionId::new();
        let multi = xade_core::MultiSession {
            id: multi_id,
            workspace_id: ws,
            title: "t".into(),
            preview_snippet: String::new(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let mut member = crate::chat::composer::test_support::vm(String::new()).session;
        member.id = member_id;
        member.workspace_id = ws;
        member.multi_session_id = Some(multi_id);
        member.agent_handle = Some("opus-1".into());
        app.insert_multi_vm(multi, vec![(member, Vec::new())], Vec::new());

        // Broadcast on Team feed leaves `scroll_to_end` off.
        app.on_app_event(AppEvent {
            session_id: None,
            kind: AppEventKind::MultiTeamMessage {
                multi_id,
                message: xade_core::TeamMessage {
                    id: uuid::Uuid::new_v4(),
                    multi_session_id: multi_id,
                    seq: 1,
                    kind: TeamMessageKind::Broadcast {
                        sender_handle: "opus-1".into(),
                        sender_provider: ProviderId::Claude,
                    },
                    content_text: "status update".into(),
                    created_at: now,
                },
            },
        });
        assert!(!app.multi_sessions[&multi_id].scroll_to_end);

        // User prompt (To: All or `#handle:`) arms `scroll_to_end` on Team feed.
        for target in [None, Some("opus-1".to_string())] {
            app.multi_sessions.get_mut(&multi_id).unwrap().scroll_to_end = false;
            app.on_app_event(AppEvent {
                session_id: None,
                kind: AppEventKind::MultiTeamMessage {
                    multi_id,
                    message: xade_core::TeamMessage {
                        id: uuid::Uuid::new_v4(),
                        multi_session_id: multi_id,
                        seq: 2,
                        kind: TeamMessageKind::User { target },
                        content_text: "hi".into(),
                        created_at: now,
                    },
                },
            });
            assert!(app.multi_sessions[&multi_id].scroll_to_end);
        }

        // Model-to-model broadcast delivered to a member does not yank a scrolled-up member tab.
        let mut bcast = new_message(
            &app.sessions[&member_id],
            Role::User,
            "from peer".into(),
            None,
        );
        bcast.sender_handle = Some("sonnet-1".into());
        app.on_app_event(AppEvent {
            session_id: Some(member_id),
            kind: AppEventKind::MemberMessage(bcast),
        });
        assert!(!app.sessions[&member_id].scroll_to_end);

        // Human user prompt delivered to a member arms `scroll_to_end`.
        let user_msg = new_message(&app.sessions[&member_id], Role::User, "hi".into(), None);
        app.on_app_event(AppEvent {
            session_id: Some(member_id),
            kind: AppEventKind::MemberMessage(user_msg),
        });
        assert!(app.sessions[&member_id].scroll_to_end);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_status_shows_until_output_starts_and_never_outlives_the_turn() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let sid = SessionId::new();
        let mut session = crate::chat::composer::test_support::vm(String::new()).session;
        session.id = sid;
        let vm = app.build_session_vm(session, Vec::new(), SessionStatus::Streaming);
        app.sessions.insert(sid, vm);
        let text = |app: &App| app.sessions[&sid].status_text.clone();
        let status = |app: &mut App, t: &str| {
            app.on_provider_event(sid, ProviderEvent::Status(t.into()));
        };

        status(&mut app, "Reading prompt 8.2k / 9.6k tokens\u{2026}");
        assert_eq!(
            text(&app).as_deref(),
            Some("Reading prompt 8.2k / 9.6k tokens\u{2026}")
        );
        // The newest wins; an empty one clears.
        status(&mut app, "Loading Inkling\u{2026}");
        assert_eq!(text(&app).as_deref(), Some("Loading Inkling\u{2026}"));
        status(&mut app, "");
        assert_eq!(text(&app), None);

        // The first output of any kind ends it.
        let outputs = [
            ProviderEvent::TextDelta("hi".into()),
            ProviderEvent::ThinkingProgress {
                estimated_tokens: 5,
            },
            ProviderEvent::AssistantText { text: "hi".into() },
            ProviderEvent::ToolUse {
                tool_use_id: "t".into(),
                name: "read".into(),
                input_json: "{}".into(),
            },
            ProviderEvent::PermissionRequest {
                request_id: "r".into(),
                tool_use_id: "t".into(),
                tool_name: "bash".into(),
                input_json: "{}".into(),
            },
            ProviderEvent::Error("boom".into()),
            ProviderEvent::Exited { code: None },
        ];
        for ev in outputs {
            status(&mut app, "Reading prompt 1.0k / 2.0k tokens\u{2026}");
            assert!(text(&app).is_some());
            app.on_provider_event(sid, ev.clone());
            assert_eq!(text(&app), None, "{ev:?}");
        }
        // Thinking and a status are separate: the thinking estimate stays after a status clears.
        app.on_provider_event(
            sid,
            ProviderEvent::ThinkingProgress {
                estimated_tokens: 7,
            },
        );
        assert_eq!(app.sessions[&sid].thinking_tokens, Some(7));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn steering_keeps_in_flight_assistant_text_above_the_steered_prompt() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let sid = SessionId::new();
        let mut session = crate::chat::composer::test_support::vm(String::new()).session;
        session.id = sid;
        let vm = app.build_session_vm(session, Vec::new(), SessionStatus::Streaming);
        app.sessions.insert(sid, vm);

        // Assistant streams partial text.
        app.on_provider_event(sid, ProviderEvent::TextDelta("before steer".into()));
        assert_eq!(app.sessions[&sid].live_text, "before steer");

        // User steers while `live_text` is non-empty: assistant text moves above the steer.
        push_user_message(
            app.sessions.get_mut(&sid).unwrap(),
            "my steer".into(),
            Some(Delivery::Steered),
        );
        assert!(app.sessions[&sid].live_text.is_empty());
        assert_eq!(app.sessions[&sid].messages.len(), 2);
        assert_eq!(app.sessions[&sid].messages[0].role, Role::Assistant);
        assert_eq!(app.sessions[&sid].messages[0].content_text, "before steer");
        assert_eq!(app.sessions[&sid].messages[1].role, Role::User);
        assert_eq!(app.sessions[&sid].messages[1].content_text, "my steer");

        // Finalizing AssistantText (even with one trailing token) updates in place without duplicating.
        app.on_provider_event(
            sid,
            ProviderEvent::AssistantText {
                text: "before steer!".into(),
            },
        );
        assert_eq!(app.sessions[&sid].messages.len(), 2);
        assert_eq!(app.sessions[&sid].messages[0].content_text, "before steer!");

        // Subsequent reply to the steer appends below the steered user message.
        app.on_provider_event(sid, ProviderEvent::TextDelta("after steer".into()));
        app.on_provider_event(
            sid,
            ProviderEvent::AssistantText {
                text: "after steer".into(),
            },
        );
        let summary: Vec<(Role, &str)> = app.sessions[&sid]
            .messages
            .iter()
            .map(|m| (m.role, m.content_text.as_str()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (Role::Assistant, "before steer!"),
                (Role::User, "my steer"),
                (Role::Assistant, "after steer"),
            ]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reveal_file_expands_ancestors_shows_sidebar_and_collapse_clears() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let ws_root = dir.join("proj");
        let deep_dir = ws_root.join("src").join("nested");
        std::fs::create_dir_all(&deep_dir).unwrap();
        let deep_file = deep_dir.join("main.rs");
        std::fs::write(&deep_file, "fn main() {}").unwrap();

        app.home.workspaces.push(Workspace {
            id: WorkspaceId::new(),
            root_path: ws_root.clone(),
            display_name: "proj".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        });
        let eid = app
            .editors
            .create(Some(deep_file.clone()), "fn main() {}".into());
        app.open_windows.push(WindowKind::Editor(eid));
        app.focused = Some(WindowKind::Editor(eid));
        app.view = View::Workspace;
        app.sidebar_visible = false;

        assert!(app.action_enabled(Action::RevealInSidebar));
        assert!(!app.action_enabled(Action::CollapseTree));

        app.run_action(Action::RevealInSidebar);
        assert!(app.sidebar_visible, "reveal opens a hidden sidebar");
        assert!(app.tree.is_expanded(&ws_root));
        assert!(app.tree.is_expanded(&ws_root.join("src")));
        assert!(app.tree.is_expanded(&deep_dir));
        assert_eq!(app.tree.scroll_target(), Some(deep_file.as_path()));
        assert!(app.action_enabled(Action::CollapseTree));

        app.run_action(Action::CollapseTree);
        assert!(!app.tree.has_expanded());
        assert_eq!(app.tree.scroll_target(), None);
        assert!(!app.action_enabled(Action::CollapseTree));

        // Paths containing `..` are normalized before workspace containment checks.
        let sibling_dir = dir.join("other");
        std::fs::create_dir_all(&sibling_dir).unwrap();
        let escaped = ws_root.join("../other/out.rs");
        std::fs::write(&escaped, "").unwrap();
        app.reveal_file_in_sidebar(&escaped);
        assert!(
            !app.tree.has_expanded(),
            "escaped path must not expand proj"
        );
        assert!(app
            .warning_text()
            .is_some_and(|w| w.contains("not inside an open workspace")));

        let normalized_inside = ws_root.join("src/nested/../nested/main.rs");
        app.reveal_file_in_sidebar(&normalized_inside);
        assert!(app.tree.is_expanded(&ws_root));
        assert!(app.tree.is_expanded(&deep_dir));
        assert_eq!(app.tree.scroll_target(), Some(deep_file.as_path()));

        // `open_path` normalizes `..` so opening via a relative-style path focuses the existing
        // editor instead of opening a second window.
        let count_before = app.editors.map.len();
        app.open_path(ws_root.join("src/nested/../nested/main.rs"));
        assert_eq!(app.editors.map.len(), count_before);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn reveal_and_open_path_reanchor_dotdot_under_symlinked_workspace_root() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        let real_root = dir.join("real_proj");
        let deep_dir = real_root.join("src/nested");
        std::fs::create_dir_all(&deep_dir).unwrap();
        std::fs::write(deep_dir.join("main.rs"), "fn main() {}").unwrap();
        let link_root = dir.join("link_proj");
        std::os::unix::fs::symlink(&real_root, &link_root).unwrap();

        app.home.workspaces.push(Workspace {
            id: WorkspaceId::new(),
            root_path: link_root.clone(),
            display_name: "link_proj".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        });
        let linked_file = link_root.join("src/nested/main.rs");
        let _eid = app
            .editors
            .create(Some(linked_file.clone()), "fn main() {}".into());

        // Matches macOS `/var` -> `/private/var`: `..` canonicalizes to `real_proj`, and
        // re-anchoring brings the path back under `link_root`.
        let with_dotdot = link_root.join("src/nested/../nested/main.rs");
        app.reveal_file_in_sidebar(&with_dotdot);
        assert!(app.tree.is_expanded(&link_root));
        assert!(app.tree.is_expanded(&link_root.join("src/nested")));
        assert_eq!(app.tree.scroll_target(), Some(linked_file.as_path()));

        let count_before = app.editors.map.len();
        app.open_path(with_dotdot);
        assert_eq!(app.editors.map.len(), count_before);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn promoting_a_single_session_opens_the_multi_window_and_closes_the_single_window() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = two_provider_app(&rt);
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let ws = WorkspaceId::new();
        app.home.workspaces = vec![Workspace {
            id: ws,
            root_path: dir.clone(),
            display_name: "w".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        }];
        let mut src = new_session_row();
        src.workspace_id = ws;
        src.title = "My Solo Chat".into();
        let src_id = src.id;
        app.insert_vm(src.clone(), Vec::new());

        // Opening the promote modal pre-fills the source session's model plus a second provider.
        app.open_promote_multi(src_id);
        let modal = app.multi_create.as_ref().expect("promote modal opens");
        assert_eq!(modal.source_session, Some(src_id));
        assert_eq!(modal.title, "My Solo Chat");
        assert_eq!(modal.rows.len(), 2);
        assert_eq!(modal.rows[0].provider_id, ProviderId::Claude);
        assert_eq!(modal.rows[1].provider_id, ProviderId::Antigravity);

        // MultiPromoted opens the MultiSession window and closes the original single window.
        let mid = MultiSessionId::new();
        let now = OffsetDateTime::now_utc();
        let multi = xade_core::MultiSession {
            id: mid,
            workspace_id: ws,
            title: "My Solo Chat".into(),
            preview_snippet: "reply".into(),
            created_at: now,
            updated_at: now,
            team_id: None,
        };
        let mut m1 = new_session_row();
        m1.workspace_id = ws;
        m1.multi_session_id = Some(mid);
        m1.agent_handle = Some("opus-1".into());
        let mut m2 = new_session_row();
        m2.workspace_id = ws;
        m2.provider_id = ProviderId::Antigravity;
        m2.multi_session_id = Some(mid);
        m2.agent_handle = Some("neon-1".into());
        let tm = xade_core::TeamMessage {
            id: uuid::Uuid::new_v4(),
            multi_session_id: mid,
            seq: 1,
            kind: TeamMessageKind::User { target: None },
            content_text: "hello".into(),
            created_at: now,
        };
        app.on_app_event(AppEvent {
            session_id: None,
            kind: AppEventKind::MultiPromoted {
                source_session_id: src_id,
                multi,
                members: vec![(m1, Vec::new()), (m2, Vec::new())],
                team_messages: vec![tm],
            },
        });
        assert_eq!(app.open_windows, vec![WindowKind::MultiSession(mid)]);
        assert_eq!(app.focused, Some(WindowKind::MultiSession(mid)));
        assert!(app.view == View::Workspace);
        assert!(!app.sessions.contains_key(&src_id));
        assert!(matches!(
            cmds.try_recv(),
            Ok(ManagerCmd::Close { session_id }) if session_id == src_id
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_git_modal_messages_from_older_generations_are_dropped() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let (mut app, dir) = test_app(&rt);
        app.open_git_changes_in(dir.clone());
        let first_list = app.git_list_gen;
        app.refresh_git_changes();
        let second_list = app.git_list_gen;
        assert_ne!(first_list, second_list);

        // An older GitChanges result for the same dir is dropped.
        app.on_msg(UiMsg::GitChanges {
            generation: first_list,
            dir: dir.clone(),
            result: Ok(crate::workspace::git::changes::Changes {
                top: dir.clone(),
                prefix: String::new(),
                base: "HEAD".into(),
                base_label: None,
                files: vec![crate::workspace::git::changes::ChangedFile {
                    rel: "stale.rs".into(),
                    status: crate::workspace::git::changes::Status::Modified,
                    from: None,
                    scope: crate::workspace::git::changes::Scope::Uncommitted,
                    base_override: None,
                }],
            }),
        });
        assert!(matches!(
            app.git_modal.as_ref().unwrap().state,
            crate::workspace::git::modal::LoadState::Loading
        ));

        // The current generation lands and selects fresh.rs.
        app.on_msg(UiMsg::GitChanges {
            generation: second_list,
            dir: dir.clone(),
            result: Ok(crate::workspace::git::changes::Changes {
                top: dir.clone(),
                prefix: String::new(),
                base: "HEAD".into(),
                base_label: None,
                files: vec![crate::workspace::git::changes::ChangedFile {
                    rel: "fresh.rs".into(),
                    status: crate::workspace::git::changes::Status::Modified,
                    from: None,
                    scope: crate::workspace::git::changes::Scope::Uncommitted,
                    base_override: None,
                }],
            }),
        });
        let first_diff = app.git_diff_gen;
        app.select_git_file("fresh.rs".into());
        let second_diff = app.git_diff_gen;
        assert_ne!(first_diff, second_diff);

        // An older GitDiff for the same (dir, rel) is dropped; the current one applies.
        app.on_msg(UiMsg::GitDiff {
            generation: first_diff,
            dir: dir.clone(),
            rel: "fresh.rs".into(),
            result: Ok(DiffData::from_texts(
                &dir.join("fresh.rs"),
                "a\n",
                "stale\n",
            )),
        });
        assert!(app.git_modal.as_ref().unwrap().diff.is_none());

        app.on_msg(UiMsg::GitDiff {
            generation: second_diff,
            dir: dir.clone(),
            rel: "fresh.rs".into(),
            result: Ok(DiffData::from_texts(&dir.join("fresh.rs"), "a\n", "new\n")),
        });
        assert!(app.git_modal.as_ref().unwrap().diff.is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
