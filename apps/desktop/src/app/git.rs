//! Git status and the git changes dialog.

use super::*;
use xade_runtime::git::find_repo_root;

/// Where the repo around a folder stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RepoEntry {
    /// Being looked up off the UI thread.
    Pending,
    /// The repo root, or `None` when no repo lies between the folder and its workspace root.
    Resolved(Option<PathBuf>),
}

/// Git reports changed files under the real path of the repo; the tree draws the path the
/// workspace was added with, which may reach the same folder through a symlink.
fn rebase_changed(changed: &HashSet<PathBuf>, real: &Path, shown: &Path) -> HashSet<PathBuf> {
    changed
        .iter()
        .map(|p| match p.strip_prefix(real) {
            Ok(rel) => shown.join(rel),
            Err(_) => p.clone(),
        })
        .collect()
}

impl App {
    /// At most one run per directory; a request during a run triggers one more afterwards.
    pub(super) fn refresh_git(&mut self, dir: PathBuf) {
        if !self.git_inflight.insert(dir.clone()) {
            self.git_stale.insert(dir);
            return;
        }
        let bridge = self.bridge.clone();
        self.rt.spawn(async move {
            let mut state = git_status(&dir).await;
            if let GitState::Repo { changed, .. } = &mut state {
                let d = dir.clone();
                let real = tokio::task::spawn_blocking(move || std::fs::canonicalize(d)).await;
                if let Ok(Ok(real)) = real {
                    if real != dir && !changed.is_empty() {
                        *changed = rebase_changed(changed, &real, &dir);
                    }
                }
            }
            bridge.send(UiMsg::App(Box::new(AppEvent {
                session_id: None,
                kind: AppEventKind::Git { dir, state },
            })));
        });
    }

    /// The open (or selected) workspace around `dir`; the deepest when they nest. Nothing is
    /// looked up for a folder outside every workspace.
    pub(super) fn workspace_of(&self, dir: &Path) -> Option<(WorkspaceId, PathBuf)> {
        self.home
            .workspaces
            .iter()
            .filter(|w| w.is_open || self.home.scope == Some(w.id))
            .filter(|w| dir.starts_with(&w.root_path))
            .max_by_key(|w| w.root_path.components().count())
            .map(|w| (w.id, w.root_path.clone()))
    }

    /// Looks for the repo around `dir` (never above `workspace`'s root) off the UI thread;
    /// `session` follows the answer. A folder not looked up before is `Pending` meanwhile.
    pub(super) fn resolve_repo(
        &mut self,
        dir: PathBuf,
        workspace: Option<(WorkspaceId, PathBuf)>,
        session: Option<SessionId>,
    ) {
        let Some((id, root)) = workspace.or_else(|| self.workspace_of(&dir)) else {
            return;
        };
        self.repo_cache
            .entry(dir.clone())
            .or_insert(RepoEntry::Pending);
        self.spawn_repo_lookup(dir, false, id, root, session);
    }

    /// Like `resolve_repo` for a path an agent's tool named: a folder (a search) is looked up
    /// itself, a file by the folder it is in.
    pub(super) fn resolve_touched(
        &mut self,
        path: PathBuf,
        workspace: (WorkspaceId, PathBuf),
        session: SessionId,
    ) {
        self.spawn_repo_lookup(path, true, workspace.0, workspace.1, Some(session));
    }

    fn spawn_repo_lookup(
        &self,
        path: PathBuf,
        may_be_file: bool,
        id: WorkspaceId,
        root: PathBuf,
        session: Option<SessionId>,
    ) {
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let dir = match path.parent() {
                Some(parent) if may_be_file && !path.is_dir() => parent.to_path_buf(),
                _ => path,
            };
            let repo = find_repo_root(&dir, &root);
            bridge.send(UiMsg::RepoResolved {
                dir,
                workspace_id: Some(id),
                repo,
                session,
            });
        });
    }

    /// A lookup finished: remember it, point the workspace (and the session that edited there)
    /// at the repo, and load its status.
    pub(super) fn on_repo_resolved(
        &mut self,
        dir: PathBuf,
        workspace_id: Option<WorkspaceId>,
        repo: Option<PathBuf>,
        session: Option<SessionId>,
    ) {
        let entry = RepoEntry::Resolved(repo.clone());
        let known = self.repo_cache.insert(dir, entry.clone()) == Some(entry);
        if let Some(r) = &repo {
            self.repo_cache
                .insert(r.clone(), RepoEntry::Resolved(Some(r.clone())));
            if let Some(id) = workspace_id {
                self.workspace_repo.insert(id, r.clone());
            }
        }
        // A loose file outside any repo leaves the session where it was.
        if let (Some(r), Some(vm)) = (&repo, session.and_then(|id| self.sessions.get_mut(&id))) {
            vm.active_repo = Some(r.clone());
            let multi = vm.session.multi_session_id;
            if let Some(m) = multi.and_then(|id| self.multi_sessions.get_mut(&id)) {
                m.active_repo = Some(r.clone());
            }
        }
        if let Some(r) = repo {
            if !known || session.is_some() || !self.git.contains_key(&r) {
                self.refresh_git(r);
            }
        }
        self.sync_active_git();
    }

    /// Loads the status of the folder the status bar describes, once it changed and its repo is
    /// known (asking git about a folder before that would flash "not a repo").
    pub(super) fn sync_active_git(&mut self) {
        let Some(dir) = self.settled_active_dir() else {
            return;
        };
        if self.git_dir.as_ref() != Some(&dir) {
            self.git_dir = Some(dir.clone());
            self.git_checked = Instant::now();
            self.refresh_git(dir);
        }
    }

    /// `repo` is the root a cached lookup, a workspace or a session points at.
    fn repo_in_use(&self, repo: &Path) -> bool {
        self.repo_cache
            .values()
            .any(|e| matches!(e, RepoEntry::Resolved(Some(r)) if r == repo))
            || self.workspace_repo.values().any(|r| r == repo)
            || self
                .sessions
                .values()
                .any(|vm| vm.active_repo.as_deref() == Some(repo))
    }

    /// A status failed with "not a repo": that may be a timeout, so the `.git` is checked
    /// before anything that points at the repo is dropped.
    pub(super) fn check_repo_gone(&mut self, dir: &Path) {
        if !self.repo_in_use(dir) {
            return;
        }
        let (dir, bridge) = (dir.to_path_buf(), self.bridge.clone());
        self.rt.spawn_blocking(move || {
            let exists = dir.join(".git").exists();
            bridge.send(UiMsg::RepoCheckGone { dir, exists });
        });
    }

    pub(super) fn on_repo_check(&mut self, dir: &Path, exists: bool) {
        if exists {
            return;
        }
        self.repo_cache
            .retain(|k, e| k != dir && !matches!(e, RepoEntry::Resolved(Some(r)) if r == dir));
        self.workspace_repo.retain(|_, r| r != dir);
        for vm in self.sessions.values_mut() {
            if vm.active_repo.as_deref() == Some(dir) {
                vm.active_repo = None;
            }
        }
        for vm in self.multi_sessions.values_mut() {
            if vm.active_repo.as_deref() == Some(dir) {
                vm.active_repo = None;
            }
        }
        self.git_dir = None;
        self.rebuild_git_changed();
    }

    /// Per open workspace, the changed paths of every cached repo in it, and the folders from
    /// each dirty nested repo up to the workspace root, so the tree can colour them. Rebuilt
    /// when a status arrives, not per frame.
    pub(super) fn rebuild_git_changed(&mut self) {
        let mut merged = HashMap::new();
        for w in self.home.workspaces.iter().filter(|w| w.is_open) {
            let root = &w.root_path;
            let mut set = HashSet::new();
            for (repo, state) in &self.git {
                let GitState::Repo { changed, .. } = state else {
                    continue;
                };
                if changed.is_empty() || !repo.starts_with(root) {
                    continue;
                }
                set.extend(changed.iter().cloned());
                set.extend(
                    repo.ancestors()
                        .take_while(|a| *a != root.as_path())
                        .map(Path::to_path_buf),
                );
            }
            if !set.is_empty() {
                merged.insert(root.clone(), set);
            }
        }
        self.git_changed = merged;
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

    pub(super) fn on_git_changes(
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_paths_follow_the_symlinked_form_of_the_workspace() {
        let changed: HashSet<PathBuf> = ["/real/ws/a.rs", "/real/ws/src", "/real"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let got = rebase_changed(&changed, Path::new("/real/ws"), Path::new("/link/ws"));
        let want: HashSet<PathBuf> = ["/link/ws/a.rs", "/link/ws/src", "/real"]
            .into_iter()
            .map(PathBuf::from)
            .collect();
        assert_eq!(got, want);
    }
}
