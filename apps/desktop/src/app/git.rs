//! Git status and the git changes dialog.

use super::*;

impl App {
    /// At most one run per directory; a request during a run triggers one more afterwards.
    pub(super) fn refresh_git(&mut self, dir: PathBuf) {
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
