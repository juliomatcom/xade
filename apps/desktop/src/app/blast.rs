//! Blast Radius hosts: the in-session quick modal and the Git window's tab. The view
//! (`windows::blast_radius`) only draws; this owns the analysis tasks, drops stale results and
//! answers what the user asked for.

use tokio::task::JoinHandle;

use super::*;
use crate::windows::blast_radius::{self, BlastAction, BlastRadiusState, ShowOpts, SourceMode};
use crate::workspace::blast_radius::ai;
use crate::workspace::blast_radius::{BranchList, CompareSpec, TurnFileInput};
use crate::workspace::diff::modal as diff_modal;

/// Where an analysis result goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlastTarget {
    Modal,
    Window,
}

/// The running analysis of each target; a new one (or closing the host) aborts the old.
#[derive(Default)]
pub struct BlastTasks {
    modal: Option<JoinHandle<()>>,
    git: Option<JoinHandle<()>>,
    branches: Option<JoinHandle<()>>,
    /// The AI review of each target; dropping it makes the runtime stop the turn.
    ai_modal: Option<JoinHandle<()>>,
    ai_git: Option<JoinHandle<()>>,
    /// The branch listing asked for last; an older answer is dropped.
    branch_gen: u64,
}

impl BlastTasks {
    fn slot(&mut self, target: BlastTarget) -> &mut Option<JoinHandle<()>> {
        match target {
            BlastTarget::Modal => &mut self.modal,
            BlastTarget::Window => &mut self.git,
        }
    }

    fn replace(&mut self, target: BlastTarget, task: JoinHandle<()>) {
        if let Some(old) = self.slot(target).replace(task) {
            old.abort();
        }
    }

    pub(super) fn abort(&mut self, target: BlastTarget) {
        if let Some(old) = self.slot(target).take() {
            old.abort();
        }
        self.abort_ai(target);
    }

    fn ai_slot(&mut self, target: BlastTarget) -> &mut Option<JoinHandle<()>> {
        match target {
            BlastTarget::Modal => &mut self.ai_modal,
            BlastTarget::Window => &mut self.ai_git,
        }
    }

    fn abort_ai(&mut self, target: BlastTarget) {
        if let Some(old) = self.ai_slot(target).take() {
            old.abort();
        }
    }
}

/// The quick modal over one session or repo.
pub struct BlastRadiusModal {
    pub state: BlastRadiusState,
    /// The session's folder, or the repo the modal was opened from.
    pub dir: PathBuf,
    /// The session an `Ask in chat` goes to.
    pub session: Option<SessionId>,
    pub title: String,
    /// The files of one turn (paths relative to `dir`); empty analyzes the working tree.
    pub turn: Vec<TurnFileInput>,
    /// A diff opened full size over the modal.
    pub expanded: Option<(PathBuf, DiffData)>,
}

impl BlastRadiusModal {
    fn spec(&self) -> CompareSpec {
        if self.turn.is_empty() {
            CompareSpec::WorkingTree
        } else {
            CompareSpec::Turn {
                files: self.turn.clone(),
            }
        }
    }
}

impl App {
    /// Opens the quick modal over `dir`: the edits of one turn when `turn` has files, else the
    /// working tree. `session` receives an `Ask in chat`.
    pub fn open_blast_modal(
        &mut self,
        dir: PathBuf,
        session: Option<SessionId>,
        title: String,
        turn: Vec<TurnFileInput>,
    ) {
        let mut state = BlastRadiusState::default();
        state.mode = if turn.is_empty() {
            SourceMode::WorkingTree
        } else {
            SourceMode::Turn
        };
        let modal = BlastRadiusModal {
            state,
            dir,
            session,
            title,
            turn,
            expanded: None,
        };
        let (dir, spec) = (modal.dir.clone(), modal.spec());
        self.blast_modal = Some(modal);
        self.start_blast(BlastTarget::Modal, dir, spec);
    }

    /// Opens the quick modal for the session's folder, scoped to a turn's files when given.
    pub fn open_blast_for_session(&mut self, id: SessionId, turn: Vec<TurnFileInput>) {
        let Some(vm) = self.sessions.get(&id) else {
            return;
        };
        let (dir, title) = (vm.cwd.clone(), vm.session.title.clone());
        self.open_blast_modal(dir, Some(id), title, turn);
    }

    /// Opens the quick modal over a repo, from the git changes modal.
    pub fn open_blast_for_repo(&mut self, dir: PathBuf) {
        let session = self.review_target();
        let title = session
            .and_then(|id| self.sessions.get(&id))
            .map(|vm| vm.session.title.clone())
            .unwrap_or_default();
        self.git_modal = None;
        self.open_blast_modal(dir, session, title, Vec::new());
    }

    pub fn close_blast_modal(&mut self) {
        self.blast_modal = None;
        self.blast.abort(BlastTarget::Modal);
    }

    /// Runs `spec` over `dir` for `target`; the answer arrives as `UiMsg::BlastRadiusResult`.
    pub fn start_blast(&mut self, target: BlastTarget, dir: PathBuf, spec: CompareSpec) {
        let started = match target {
            BlastTarget::Modal => self
                .blast_modal
                .as_mut()
                .map(|m| (m.state.start(), m.state.filter.clone())),
            BlastTarget::Window => self
                .blast_window
                .as_mut()
                .map(|w| (w.blast.start(), w.blast.filter.clone())),
        };
        let Some((gen, filter)) = started else {
            return;
        };
        // The old task goes first: its git processes die with it.
        self.blast.abort(target);
        let bridge = self.bridge.clone();
        let task = self.rt.spawn(async move {
            let result = match crate::workspace::blast_radius::analyze(&dir, spec).await {
                Ok(graph) => {
                    let built = tokio::task::spawn_blocking(move || {
                        let fp = ai::graph_fingerprint(&graph);
                        let layout =
                            crate::workspace::blast_radius::layout::compute_layout(&graph, &filter);
                        (graph, layout, filter, fp)
                    })
                    .await;
                    match built {
                        Ok(ready) => Ok(ready),
                        Err(e) => Err(crate::workspace::blast_radius::BlastError::Failed(
                            e.to_string(),
                        )),
                    }
                }
                Err(e) => Err(e),
            };
            bridge.send(UiMsg::BlastRadiusResult {
                target,
                gen,
                result,
            });
        });
        self.blast.replace(target, task);
    }

    /// Lists the branches of `dir` for the Git tab's source picker.
    pub fn refresh_blast_branches(&mut self, dir: PathBuf, fetch: bool) {
        self.blast.branch_gen = self.blast.branch_gen.wrapping_add(1);
        let gen = self.blast.branch_gen;
        if let Some(old) = self.blast.branches.take() {
            old.abort();
        }
        let bridge = self.bridge.clone();
        self.blast.branches = Some(self.rt.spawn(async move {
            let branches = crate::workspace::blast_radius::list_branches(&dir, fetch)
                .await
                .unwrap_or_default();
            bridge.send(UiMsg::BlastBranches { gen, branches });
        }));
    }

    pub(super) fn on_blast_result(
        &mut self,
        target: BlastTarget,
        gen: u64,
        result: Result<
            (
                crate::workspace::blast_radius::BlastGraph,
                crate::workspace::blast_radius::layout::SchematicLayout,
                crate::workspace::blast_radius::layout::FilterState,
                u64,
            ),
            crate::workspace::blast_radius::BlastError,
        >,
    ) {
        match target {
            BlastTarget::Modal => {
                if let Some(m) = self.blast_modal.as_mut() {
                    m.state.finish_ready(gen, result);
                }
            }
            BlastTarget::Window => {
                if let Some(w) = self.blast_window.as_mut() {
                    w.blast.finish_ready(gen, result);
                }
            }
        }
    }

    pub(crate) fn blast_state_ref(&self, target: BlastTarget) -> Option<&BlastRadiusState> {
        match target {
            BlastTarget::Modal => self.blast_modal.as_ref().map(|m| &m.state),
            BlastTarget::Window => self.blast_window.as_ref().map(|w| &w.blast),
        }
    }

    fn blast_state(&mut self, target: BlastTarget) -> Option<&mut BlastRadiusState> {
        match target {
            BlastTarget::Modal => self.blast_modal.as_mut().map(|m| &mut m.state),
            BlastTarget::Window => self.blast_window.as_mut().map(|w| &mut w.blast),
        }
    }

    /// Asks `provider` for an AI review of the graph `target` shows, on the model and effort the
    /// user picked. The answer arrives as `UiMsg::BlastAiResult`; closing the host, a new analysis
    /// or Cancel drops the task, which stops the turn.
    pub fn start_blast_ai(
        &mut self,
        target: BlastTarget,
        provider: ProviderId,
        model_id: String,
        effort: Effort,
    ) {
        let Some(state) = self.blast_state(target) else {
            return;
        };
        let Some((gen, graph_fp)) = state.start_ai() else {
            return;
        };
        state.ai.reviewer = Some((provider, model_id.clone()));
        let Some(graph) = state.graph.clone() else {
            return;
        };
        self.blast.abort_ai(target);
        let (bridge, cmd_tx) = (self.bridge.clone(), self.cmd_tx.clone());
        let (model_id, effort) = (Some(model_id), Some(effort));
        let task = self.rt.spawn(async move {
            // The analyzed folder, not the repo root: a workspace in a monorepo subfolder must not
            // let the reviewer read the rest of it.
            let cwd = graph.analyzed_dir.clone();
            let built = tokio::task::spawn_blocking(move || ai::build_prompt(&graph)).await;
            let result = match built {
                Ok((prompt, _)) => {
                    let (reply, answer) = tokio::sync::oneshot::channel();
                    // Dropping `answer` (the task is aborted) is what stops the turn.
                    let (_keep_open, cancel) = tokio::sync::watch::channel(false);
                    let sent = cmd_tx.send(ManagerCmd::AskReadOnly {
                        provider,
                        model_id,
                        effort,
                        cwd,
                        prompt,
                        cancel,
                        reply,
                    });
                    match sent {
                        Ok(()) => answer
                            .await
                            .unwrap_or_else(|_| Err("The review stopped unexpectedly.".into())),
                        Err(_) => Err("The app is shutting down.".into()),
                    }
                }
                Err(e) => Err(e.to_string()),
            };
            bridge.send(UiMsg::BlastAiResult {
                target,
                gen,
                graph_fp,
                result,
            });
        });
        *self.blast.ai_slot(target) = Some(task);
    }

    /// Drops the AI task of a host that is no longer waiting for it (Cancel, a source change).
    pub(super) fn reap_blast_ai(&mut self) {
        for target in [BlastTarget::Modal, BlastTarget::Window] {
            let waiting = self.blast_state(target).is_some_and(|s| s.ai.running);
            if !waiting {
                self.blast.abort_ai(target);
            }
        }
    }

    pub(super) fn on_blast_ai_result(
        &mut self,
        target: BlastTarget,
        gen: u64,
        graph_fp: u64,
        result: Result<xade_runtime::ExtractOutput, String>,
    ) {
        let Some(state) = self.blast_state(target) else {
            return;
        };
        let parsed = result.and_then(|out| {
            let graph = state.graph.as_ref().ok_or("There is nothing to review.")?;
            let mut overlay = ai::parse(&out.text, &ai::assign_ids(graph), graph)?;
            let u = &out.usage;
            let tokens = u
                .input_tokens
                .saturating_add(u.output_tokens)
                .saturating_add(u.cache_read_tokens);
            overlay.tokens = (tokens > 0).then_some(tokens);
            Ok(overlay)
        });
        state.finish_ai(gen, graph_fp, parsed);
    }

    pub(super) fn on_blast_branches(&mut self, gen: u64, branches: BranchList) {
        if gen != self.blast.branch_gen {
            return;
        }
        if let Some(w) = self.blast_window.as_mut() {
            let BranchList {
                branches,
                default_base,
                current,
            } = branches;
            w.blast.branches = branches;
            if w.blast.base_ref.is_empty() {
                if let Some(base) = default_base {
                    w.blast.base_ref = base;
                }
            }
            if w.blast.head_ref.is_empty() {
                if let Some(head) = current {
                    w.blast.head_ref = head;
                }
            }
        }
    }

    /// Puts `prompt` in the message box of `session` (after what is there) and focuses it.
    /// Never sends.
    fn ask_in_chat(&mut self, session: SessionId, prompt: &str) -> bool {
        if let Some((&mid, multi)) = self
            .multi_sessions
            .iter_mut()
            .find(|(_, m)| m.member_ids.contains(&session))
        {
            append_prompt(&mut multi.input, prompt);
            multi.focus_input = true;
            self.focus(WindowKind::MultiSession(mid));
            return true;
        }
        let Some(vm) = self.sessions.get_mut(&session) else {
            return false;
        };
        append_prompt(&mut vm.input, prompt);
        vm.focus_input = true;
        self.focus(WindowKind::Session(session));
        true
    }

    /// What the quick modal asked for. `ExpandDiff` stays inside the modal.
    fn run_modal_action(&mut self, action: BlastAction) {
        match action {
            BlastAction::Analyze(spec) => {
                if let Some(dir) = self.blast_modal.as_ref().map(|m| m.dir.clone()) {
                    self.start_blast(BlastTarget::Modal, dir, spec);
                }
            }
            // The quick modal has no source picker.
            BlastAction::RefreshBranches { .. } => {}
            BlastAction::PickAi(provider) => self.open_blast_ai_modal(BlastTarget::Modal, provider),
            BlastAction::OpenEditor { path, line } => {
                self.close_blast_modal();
                self.open_path_at(path, Some(line));
            }
            BlastAction::ExpandDiff { path, diff } => {
                if let Some(m) = self.blast_modal.as_mut() {
                    m.expanded = Some((path, diff));
                }
            }
            BlastAction::AskInChat { prompt } => {
                let session = self.blast_modal.as_ref().and_then(|m| m.session);
                if let Some(id) = session {
                    if self.ask_in_chat(id, &prompt) {
                        self.close_blast_modal();
                    }
                }
            }
            BlastAction::Close => self.close_blast_modal(),
        }
    }

    /// What the Blast Radius window asked for, for the repo it shows.
    pub(super) fn run_blast_window_action(&mut self, repo: PathBuf, action: BlastAction) {
        match action {
            BlastAction::Analyze(spec) => {
                self.start_blast(BlastTarget::Window, repo, spec);
            }
            BlastAction::RefreshBranches { fetch } => {
                self.refresh_blast_branches(repo, fetch);
            }
            BlastAction::PickAi(provider) => {
                self.open_blast_ai_modal(BlastTarget::Window, provider)
            }
            BlastAction::OpenEditor { path, line } => self.open_path_at(path, Some(line)),
            BlastAction::ExpandDiff { path, diff } => {
                if let Some(w) = self.blast_window.as_mut() {
                    w.expanded = Some((path, diff));
                }
            }
            BlastAction::AskInChat { prompt } => {
                if let Some(id) = self.review_target() {
                    self.ask_in_chat(id, &prompt);
                }
            }
            BlastAction::Close => {}
        }
    }

    /// The chat an `Ask in chat` from the Git tab goes to: its title, when there is one.
    pub fn blast_chat_label(&self) -> Option<String> {
        let id = self.review_target()?;
        let vm = self.sessions.get(&id)?;
        Some(session_label(&vm.session.title))
    }
}

fn append_prompt(buf: &mut String, prompt: &str) {
    if !buf.trim().is_empty() {
        if !buf.ends_with('\n') {
            buf.push('\n');
        }
        buf.push('\n');
    } else {
        buf.clear();
    }
    buf.push_str(prompt);
}

fn session_label(title: &str) -> String {
    if title.is_empty() {
        crate::i18n::t().windows.session_untitled.to_string()
    } else {
        title.to_string()
    }
}

/// Draws the quick modal while `app.blast_modal` is set.
pub fn show(app: &mut App, ctx: &egui::Context) {
    let Some(mut m) = app.blast_modal.take() else {
        return;
    };
    // A full-size diff replaces the modal until it is closed, so only one modal reads Esc.
    if let Some((path, diff)) = m.expanded.as_ref() {
        let rel = path
            .strip_prefix(&m.dir)
            .unwrap_or(path)
            .display()
            .to_string();
        let id = egui::Id::unique("blast_radius_diff");
        match diff_modal::show(ctx, id, diff, &rel, false, &[]) {
            diff_modal::ModalAction::Close => m.expanded = None,
            diff_modal::ModalAction::OpenInXade => {
                let path = path.clone();
                app.blast.abort(BlastTarget::Modal);
                app.open_path(path);
                return;
            }
            _ => {}
        }
        app.blast_modal = Some(m);
        return;
    }
    let t = &crate::i18n::t().windows;
    let size = (ctx.content_rect().size() * 0.9).min(egui::vec2(1360.0, 820.0))
        - egui::Vec2::splat(2.0 * f32::from(crate::ui::MODAL_MARGIN));
    let opts = ShowOpts {
        show_source_picker: false,
        chat_target_label: m
            .session
            .and_then(|id| app.sessions.get(&id))
            .map(|vm| session_label(&vm.session.title)),
        esc_closes: true,
        ai_providers: app.review_targets(),
    };
    let mut action = None;
    let mut close = false;
    let resp = crate::ui::modal(ctx, egui::Id::unique("blast_radius_modal")).show(ctx, |ui| {
        ui.set_min_size(size);
        ui.set_max_size(size);
        ui.horizontal(|ui| {
            ui.label(crate::settings::theme::title(t.blast_title, 16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .button(crate::ui::icons::with(
                        crate::ui::icons::CLOSE,
                        t.blast_close,
                    ))
                    .clicked()
                {
                    close = true;
                }
            });
        });
        ui.separator();
        action = blast_radius::show(ui, &mut m.state, &opts);
    });
    app.blast_modal = Some(m);
    if let Some(a) = action {
        app.run_modal_action(a);
    } else if close || resp.should_close() {
        app.close_blast_modal();
    }
}
