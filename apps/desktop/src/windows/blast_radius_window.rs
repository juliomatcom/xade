//! The Blast Radius window: the schematic of one repository's changes, with the repository picked
//! in its header. It holds no analysis of its own: `windows::blast_radius` draws, `app::blast`
//! runs it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use egui::RichText;
use xade_core::{ProviderId, Workspace, WorkspaceId};
use xade_runtime::GitState;

use crate::app::GitScan;
use crate::settings::theme;
use crate::ui::controls;
use crate::ui::search_select::{SearchOption, SearchSelect};
use crate::windows::blast_radius::{self, BlastAction, BlastRadiusState, ShowOpts, SourceMode};
use crate::windows::git::GitAction;
use crate::windows::header;
use crate::windows::session::ViewOut;
use crate::workspace::blast_radius::CompareSpec;
use crate::workspace::diff::model::DiffData;

/// What the window remembers between frames.
#[derive(Default)]
pub struct BlastWindowVm {
    pub blast: BlastRadiusState,
    /// The repo shown; the first one found while `None`.
    pub repo: Option<PathBuf>,
    /// Last sidebar workspace scope seen, so switching workspaces in the sidebar follows cleanly.
    last_scope: Option<WorkspaceId>,
    /// The working tree of `repo` was asked for since the repo last changed (or the window came
    /// back from a saved layout, which never analyzes on its own).
    pub started: bool,
    /// A diff the inspector opened full size over the window.
    pub expanded: Option<(PathBuf, DiffData)>,
}

impl BlastWindowVm {
    /// A window restored from the saved layout: blank until the user analyzes, so starting the
    /// app never runs git over a repository nobody asked about.
    pub fn restored() -> Self {
        Self {
            started: true,
            ..Self::default()
        }
    }

    /// Shows `repo`, starting from a blank view (the old analysis was another repo's). True when
    /// the repo changed, which is when the old analysis must be stopped.
    pub fn show_repo(&mut self, repo: PathBuf) -> bool {
        if self.repo.as_ref() == Some(&repo) {
            return false;
        }
        self.repo = Some(repo);
        self.blast.reset();
        self.started = false;
        self.expanded = None;
        true
    }
}

/// The app's state the window reads (the window's own state is taken out of `App` meanwhile).
pub struct BlastView<'a> {
    /// The session an `Ask in chat` goes to.
    pub chat_target_label: Option<String>,
    /// The providers an AI review can be asked of.
    pub ai_providers: Vec<(ProviderId, &'static str)>,
    pub workspaces: &'a [Workspace],
    pub scope: Option<WorkspaceId>,
    pub scans: &'a HashMap<WorkspaceId, GitScan>,
    pub git: &'a HashMap<PathBuf, GitState>,
}

pub fn show(ui: &mut egui::Ui, vm: &mut BlastWindowVm, view: &BlastView) -> ViewOut {
    let t = &crate::i18n::t().windows;
    let mut out = ViewOut::default();
    let mut action = None;
    // Follow sidebar workspace switches automatically, including the first time the window opens.
    let mut scope_switch = None;
    if view.scope != vm.last_scope {
        let had_prev = vm.last_scope.is_some();
        vm.last_scope = view.scope;
        if let Some(target) = scope_repo(view) {
            if had_prev {
                if vm.repo.as_ref() != Some(&target) {
                    scope_switch = Some(GitAction::BlastRepo(target));
                }
            } else if vm.repo.is_none() {
                vm.repo = Some(target);
            }
        }
    }
    // Ensure the selected workspace has been recursively scanned so nested repos and submodules
    // populate the Repository selector.
    let mut scan_action = None;
    let mut scanning_scope = false;
    if let Some(scope_id) = view.scope {
        match view.scans.get(&scope_id) {
            None => scan_action = Some(GitAction::Scan(scope_id)),
            Some(s) if s.discovery.is_none() && !s.scanning => {
                scan_action = Some(GitAction::Scan(scope_id));
            }
            Some(s) if s.discovery.is_none() && s.scanning => scanning_scope = true,
            _ => {}
        }
    }
    let repos = repo_choices(view);
    // Once a recursive scan finishes for a multi-repo workspace whose root isn't itself a repo,
    // snap onto the first discovered repo inside it.
    if scope_switch.is_none()
        && !repos.is_empty()
        && vm.repo.as_ref().is_some_and(|cur| !repos.contains(cur))
    {
        scope_switch = Some(GitAction::BlastRepo(repos[0].clone()));
    }
    let scope_root = view
        .scope
        .and_then(|id| view.workspaces.iter().find(|w| w.id == id))
        .map(|w| w.root_path.as_path());
    header::header(ui, &|ui| controls::header_badge(ui, t.bw_badge), |ui| {
        ui.add(egui::Label::new(RichText::new(t.blast_tab_radius).strong()).truncate());
        if scanning_scope {
            crate::ui::spinner(ui, 12.0);
            ui.label(
                RichText::new(t.gw_scanning)
                    .small()
                    .color(theme::text_muted()),
            );
        } else if let Some(repo) = vm
            .repo
            .clone()
            .filter(|r| repos.contains(r))
            .or_else(|| repos.first().cloned())
        {
            action = repo_picker(ui, &repos, &repo, scope_root);
        }
    });
    // One action goes out per frame; the first reading of the working tree waits its turn, or
    // it would be marked started and dropped.
    let busy = scan_action.is_some() || scope_switch.is_some() || action.is_some();
    let body = body(ui, vm, view, &repos, busy);
    out.git = scan_action.or(scope_switch).or(action).or(body);
    out
}

/// The repository selector, or its name when the workspace holds just one. Returns the pick.
fn repo_picker(
    ui: &mut egui::Ui,
    repos: &[PathBuf],
    current: &Path,
    scope_root: Option<&Path>,
) -> Option<GitAction> {
    let t = &crate::i18n::t().windows;
    if repos.len() < 2 {
        ui.label(
            RichText::new(repo_display(current, scope_root))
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
                repo_display(r, scope_root),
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
        id: ui.make_persistent_id("blast_repo"),
        placeholder: t.blast_repo,
        search_hint: t.blast_repo,
        empty_text: t.blast_no_repo,
        hover_text: Some(t.blast_repo),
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
        .map(|r| GitAction::BlastRepo(r.clone()))
}

/// Default repo for the currently selected sidebar workspace (its first discovered repo, else its
/// folder path).
fn scope_repo(view: &BlastView) -> Option<PathBuf> {
    let id = view.scope?;
    if let Some(first) = view
        .scans
        .get(&id)
        .and_then(|s| s.discovery.as_ref())
        .and_then(|d| d.repos.first())
    {
        return Some(first.path.clone());
    }
    view.workspaces
        .iter()
        .find(|w| w.id == id)
        .map(|w| w.root_path.clone())
}

/// The repos the window can show: repos inside the currently selected sidebar workspace
/// (including nested repos and submodules), falling back to all workspaces only when none is
/// selected.
fn repo_choices(view: &BlastView) -> Vec<PathBuf> {
    if let Some(scope_id) = view.scope {
        let mut repos: Vec<PathBuf> = view
            .scans
            .get(&scope_id)
            .and_then(|s| s.discovery.as_ref())
            .map(|d| d.repos.iter().map(|r| r.path.clone()).collect())
            .unwrap_or_default();
        if repos.is_empty() {
            if let Some(ws) = view.workspaces.iter().find(|w| w.id == scope_id) {
                repos.push(ws.root_path.clone());
            }
        }
        repos.sort();
        repos.dedup();
        return repos;
    }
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
    for ws in view.workspaces {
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

/// A repo as the selector words it: relative to the workspace root when nested inside it, else
/// its last two folders.
fn repo_display(path: &Path, scope_root: Option<&Path>) -> String {
    if let Some(root) = scope_root {
        if let Ok(rel) = path.strip_prefix(root) {
            if !rel.as_os_str().is_empty() {
                return rel.display().to_string();
            }
        }
    }
    let parts: Vec<_> = path
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// The schematic for the selected repository.
fn body(
    ui: &mut egui::Ui,
    vm: &mut BlastWindowVm,
    view: &BlastView,
    repos: &[PathBuf],
    busy: bool,
) -> Option<GitAction> {
    let t = &crate::i18n::t().windows;
    let Some(repo) = vm.repo.clone().or_else(|| repos.first().cloned()) else {
        ui.add_space(12.0);
        ui.label(RichText::new(t.blast_no_repo).color(theme::text_muted()));
        return None;
    };
    vm.repo.get_or_insert_with(|| repo.clone());
    let mut action = None;
    if let Some((path, diff)) = vm.expanded.as_ref() {
        let rel = path
            .strip_prefix(&repo)
            .unwrap_or(path)
            .display()
            .to_string();
        let id = egui::Id::unique("blast_window_diff");
        match crate::workspace::diff::modal::show(ui.ctx(), id, diff, &rel, false, &[]) {
            crate::workspace::diff::modal::ModalAction::Close => vm.expanded = None,
            crate::workspace::diff::modal::ModalAction::OpenInXade => {
                let path = path.clone();
                vm.expanded = None;
                action = Some(GitAction::Blast(
                    repo.clone(),
                    BlastAction::OpenEditor { path, line: 1 },
                ));
            }
            _ => {}
        }
    }
    // The working tree is read once the window is first shown; refs and PRs wait for Analyze.
    if busy && !vm.started {
        ui.ctx().request_repaint();
    } else if action.is_none() && !vm.started && vm.blast.mode == SourceMode::WorkingTree {
        vm.started = true;
        action = Some(GitAction::Blast(
            repo.clone(),
            BlastAction::Analyze(CompareSpec::WorkingTree),
        ));
    }
    let opts = ShowOpts {
        show_source_picker: true,
        ai_providers: view.ai_providers.clone(),
        chat_target_label: view.chat_target_label.clone(),
        esc_closes: false,
    };
    // The window sits behind a modal diff: leave the keys to it.
    let shown = if vm.expanded.is_some() {
        None
    } else {
        blast_radius::show(ui, &mut vm.blast, &opts)
    };
    action.or_else(|| shown.map(|a| GitAction::Blast(repo, a)))
}
