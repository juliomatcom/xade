//! The Changes Review window: one repository's changes, with the repository picked in its header. It
//! holds no analysis of its own: `windows::changes_review` draws, `app::changes_review` runs it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::RichText;
use xade_core::{ProviderId, Workspace, WorkspaceId};
use xade_runtime::GitState;

use crate::app::GitScan;
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::search_select::{SearchOption, SearchSelect};
use crate::windows::changes_review::{
    self, AiJob, ChangesReviewState, Opts, SourceMode, ViewAction,
};
use crate::windows::header;
use crate::windows::session::ViewOut;
use crate::workspace::changes_review::source::LineComment;
use crate::workspace::changes_review::CompareSpec;

/// Which Changes Review window: any number can be open, each with its own review.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ChangesReviewId(pub u64);

/// What the window asked the app for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrAction {
    /// Walk this workspace for repos.
    Scan(WorkspaceId),
    /// Show this repo.
    UseRepo(PathBuf),
    /// Review `repo`'s changes.
    Analyze { repo: PathBuf, spec: CompareSpec },
    /// List the branches of `repo`, fetching them first when asked.
    RefreshBranches { repo: PathBuf, fetch: bool },
    /// Load the diff of this file (repo-relative path) of the review on screen.
    LoadDiff(String),
    /// Open this file (repo-relative path) of the review on screen in the editor.
    OpenEditor { path: String, line: Option<usize> },
    /// Ask which model `provider` runs `job` on, then run it.
    PickAi { job: AiJob, provider: ProviderId },
    /// Run `job` on the model the window used last.
    RunAi(AiJob),
    /// Stop every AI call.
    CancelAi,
    /// Put this in the message box of the review's chat, without sending it.
    AskInChat(String),
    /// Send the user's confirmed approval to the PR at this link.
    ApprovePr(String),
    /// Post this comment, as written in the popup, on a line of the PR on screen.
    PostComment(LineComment),
}

/// What the window remembers between frames.
#[derive(Default)]
pub struct ChangesReviewWindowVm {
    pub review: ChangesReviewState,
    /// The repo shown. `None` only until the window picks its first one (the sidebar workspace's);
    /// after that only the user changes it, whatever the sidebar does.
    pub repo: Option<PathBuf>,
    /// The working tree of `repo` was asked for since the repo last changed (or the window came
    /// back from a saved layout, which never analyzes on its own).
    pub started: bool,
    /// Restored from a saved layout and nothing asked yet: moving onto another repo (a scan
    /// settling on one) must not start the working tree either. The first Analyze ends it.
    idle: bool,
}

impl ChangesReviewWindowVm {
    /// A window restored from the saved layout: blank until the user analyzes, so starting the
    /// app never runs git over a repository nobody asked about.
    pub fn restored() -> Self {
        Self {
            started: true,
            idle: true,
            ..Self::default()
        }
    }

    /// The tab's title: the window's name, and its repo's folder once it has one, so several
    /// windows can be told apart.
    pub fn title(&self) -> String {
        let name = crate::i18n::t().windows.pr_title;
        match self
            .repo
            .as_ref()
            .and_then(|r| r.file_name())
            .map(|n| n.to_string_lossy())
        {
            Some(repo) => format!("{name} \u{b7} {repo}"),
            None => name.to_string(),
        }
    }

    /// Shows `repo`, starting from a blank view (the old analysis was another repo's). True when
    /// the repo changed, which is when the old analysis must be stopped.
    pub fn show_repo(&mut self, repo: PathBuf) -> bool {
        if self.repo.as_ref() == Some(&repo) {
            return false;
        }
        self.repo = Some(repo);
        self.review.reset();
        self.started = self.idle;
        true
    }
}

/// The app's state the window reads (the window's own state is taken out of `App` meanwhile).
pub struct ChangesReviewView<'a> {
    pub workspaces: &'a [Workspace],
    pub scope: Option<WorkspaceId>,
    pub scans: &'a HashMap<WorkspaceId, GitScan>,
    pub git: &'a HashMap<PathBuf, GitState>,
    /// Whether this window has the keyboard.
    pub focused: bool,
    /// The providers an AI review can be asked of.
    pub ai_providers: &'a [(ProviderId, &'static str)],
    /// The title of the chat an `Ask in chat` goes to.
    pub chat_target: Option<&'a str>,
}

pub fn show(
    ui: &mut egui::Ui,
    vm: &mut ChangesReviewWindowVm,
    view: &ChangesReviewView,
    md: &mut egui_commonmark::CommonMarkCache,
) -> ViewOut {
    let t = &crate::i18n::t().windows;
    let mut out = ViewOut::default();
    let mut action = None;
    // Every workspace of the sidebar is scanned (one per frame) so the picker lists all their
    // repos. The window never moves to another repo by itself: the sidebar's workspace only names
    // the first one.
    let scan_action = view
        .workspaces
        .iter()
        .filter(|w| listed(view, w))
        .find(|w| match view.scans.get(&w.id) {
            None => true,
            Some(s) => s.discovery.is_none() && !s.scanning,
        })
        .map(|w| PrAction::Scan(w.id));
    let scanning = scan_action.is_some() || view.scans.values().any(|s| s.scanning);
    let mut repos = repo_choices(view);
    if vm.repo.is_none() && !scanning {
        vm.repo = first_repo(view, &repos);
    }
    if let Some(cur) = &vm.repo {
        if !repos.contains(cur) {
            repos.push(cur.clone());
            repos.sort();
        }
    }
    header::header(ui, &|ui| controls::header_badge(ui, t.pr_badge), |ui| {
        ui.add(egui::Label::new(RichText::new(t.pr_title).strong()).truncate());
        if scanning {
            crate::ui::spinner(ui, 12.0);
            ui.label(
                RichText::new(t.gw_scanning)
                    .small()
                    .color(theme::text_muted()),
            );
        }
        if let Some(repo) = vm.repo.clone() {
            action = repo_picker(ui, &repos, &repo, view.workspaces);
        }
    });
    // One action goes out per frame; the first reading of the working tree waits its turn, or
    // it would be marked started and dropped.
    let busy = scan_action.is_some() || action.is_some();
    let body = body(ui, vm, scanning, busy, view, md);
    out.changes_review = scan_action.or(action).or(body);
    out
}

/// Whether the window offers the repos of `w`: it is listed in the sidebar, or is the one selected.
fn listed(view: &ChangesReviewView, w: &Workspace) -> bool {
    w.is_open || view.scope == Some(w.id)
}

/// Where a window with no repo yet starts: the sidebar workspace's first repo (else its folder),
/// else the first repo of all.
fn first_repo(view: &ChangesReviewView, repos: &[PathBuf]) -> Option<PathBuf> {
    let ws = view
        .scope
        .and_then(|id| view.workspaces.iter().find(|w| w.id == id));
    if let Some(ws) = ws {
        return Some(
            view.scans
                .get(&ws.id)
                .and_then(|s| s.discovery.as_ref())
                .and_then(|d| d.repos.first())
                .map_or_else(|| ws.root_path.clone(), |r| r.path.clone()),
        );
    }
    repos.first().cloned()
}

/// The repository selector, or its name when the workspace holds just one. Returns the pick.
fn repo_picker(
    ui: &mut egui::Ui,
    repos: &[PathBuf],
    current: &Path,
    workspaces: &[Workspace],
) -> Option<PrAction> {
    let t = &crate::i18n::t().windows;
    if repos.len() < 2 {
        ui.label(
            RichText::new(repo_display(current, workspaces))
                .small()
                .monospace()
                .color(theme::text_muted()),
        );
        return None;
    }
    let labels: Vec<(String, String)> = repos
        .iter()
        .map(|r| {
            (
                r.to_string_lossy().into_owned(),
                repo_display(r, workspaces),
            )
        })
        .collect();
    let options: Vec<SearchOption<'_>> = labels
        .iter()
        .map(|(id, label)| SearchOption {
            id: id.as_str(),
            label: label.as_str(),
            tooltip: None,
        })
        .collect();
    let mut chosen = current.to_string_lossy().into_owned();
    let changed = SearchSelect {
        id: ui.make_persistent_id("pr_repo"),
        placeholder: t.pr_repo,
        search_hint: t.pr_repo,
        empty_text: t.pr_no_repo,
        hover_text: Some(t.pr_repo),
        width: 140.0,
        max_width: Some(260.0),
        popup_width: 340.0,
        allow_custom: false,
        monospace: true,
        icon: None,
    }
    .show_options(ui, &options, &mut chosen, |_| false);
    if !changed {
        return None;
    }
    repos
        .iter()
        .find(|r| r.to_string_lossy() == chosen)
        .map(|r| PrAction::UseRepo(r.clone()))
}

/// The repos the window can show: every repo the scans found in every workspace (nested repos and
/// submodules included), and the folder of a workspace nothing was found in.
fn repo_choices(view: &ChangesReviewView) -> Vec<PathBuf> {
    let mut repos: Vec<PathBuf> = view
        .scans
        .values()
        .filter_map(|s| s.discovery.as_ref())
        .flat_map(|d| d.repos.iter().map(|r| r.path.clone()))
        .chain(
            view.git
                .iter()
                .filter(|(_, state)| matches!(state, GitState::Repo { .. }))
                .map(|(path, _)| path.clone()),
        )
        .collect();
    for ws in view.workspaces.iter().filter(|w| listed(view, w)) {
        let has_scanned = view
            .scans
            .get(&ws.id)
            .and_then(|s| s.discovery.as_ref())
            .is_some_and(|d| !d.repos.is_empty());
        if !has_scanned {
            repos.push(ws.root_path.clone());
        }
    }
    repos.sort();
    repos.dedup();
    repos
}

/// A repo as the selector words it: its workspace's name and the path inside it, else its last
/// two folders.
fn repo_display(path: &Path, workspaces: &[Workspace]) -> String {
    let inside = workspaces
        .iter()
        .filter_map(|w| path.strip_prefix(&w.root_path).ok().map(|rel| (w, rel)))
        .max_by_key(|(w, _)| w.root_path.components().count());
    if let Some((w, rel)) = inside {
        return if rel.as_os_str().is_empty() {
            w.display_name.clone()
        } else {
            format!("{}/{}", w.display_name, rel.display())
        };
    }
    let parts: Vec<_> = path
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// The review of the selected repository.
fn body(
    ui: &mut egui::Ui,
    vm: &mut ChangesReviewWindowVm,
    scanning: bool,
    busy: bool,
    view: &ChangesReviewView,
    md: &mut egui_commonmark::CommonMarkCache,
) -> Option<PrAction> {
    let t = &crate::i18n::t().windows;
    let Some(repo) = vm.repo.clone() else {
        ui.add_space(12.0);
        let text = if scanning {
            t.gw_scanning
        } else {
            t.pr_no_repo
        };
        ui.label(RichText::new(text).color(theme::text_muted()));
        return None;
    };
    let mut action = None;
    // The working tree is read once the window is first shown; refs and PRs wait for Analyze.
    if busy && !vm.started {
        ui.ctx().request_repaint();
    } else if !vm.started && vm.review.mode == SourceMode::WorkingTree {
        vm.started = true;
        action = Some(PrAction::Analyze {
            repo: repo.clone(),
            spec: CompareSpec::WorkingTree,
        });
    }
    let opts = Opts {
        ai_providers: view.ai_providers,
        chat_target: view.chat_target,
    };
    let shown =
        changes_review::show(ui, &mut vm.review, view.focused, &opts, md).map(|a| match a {
            ViewAction::Analyze(spec) => {
                vm.idle = false;
                PrAction::Analyze {
                    repo: repo.clone(),
                    spec,
                }
            }
            ViewAction::RefreshBranches { fetch } => PrAction::RefreshBranches { repo, fetch },
            ViewAction::LoadDiff(path) => PrAction::LoadDiff(path),
            ViewAction::OpenEditor { path, line } => PrAction::OpenEditor { path, line },
            ViewAction::PickAi { job, provider } => PrAction::PickAi { job, provider },
            ViewAction::RunAi(job) => PrAction::RunAi(job),
            ViewAction::CancelAi => PrAction::CancelAi,
            ViewAction::AskInChat(prompt) => PrAction::AskInChat(prompt),
            ViewAction::ApprovePr(url) => PrAction::ApprovePr(url),
            ViewAction::PostComment(c) => PrAction::PostComment(c),
        });
    action.or(shown)
}
