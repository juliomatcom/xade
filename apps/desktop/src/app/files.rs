//! Open files, editors, the file tree, attachments and memory windows.

use super::*;

impl App {
    /// The window a memory change came from, and where it works.
    pub(super) fn memory_window(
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
                    crate::i18n::t().app.err_open_memory,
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
                    crate::i18n::t().app.err_open_instructions,
                    e.to_string(),
                ))),
            });
    }

    /// After the user saved a memory file, the cards ask what the files hold now.
    pub(super) fn refresh_memory(&self, saved: &Path) {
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

    pub(super) fn on_canvas_opened(&mut self, done: canvas::Done) {
        if let Some(hash) = done.hash {
            self.media.canvases.finished(hash, done.result.is_ok());
        }
        if let Err(e) = done.result {
            self.report(ErrorReport::new(crate::i18n::t().app.err_open_browser, e));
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
    pub(super) fn expand_dir(&mut self, path: &std::path::Path) {
        if self.tree.expand(path) {
            self.read_tree_dir(path.to_path_buf());
        }
    }

    pub(super) fn read_tree_dir(&self, path: PathBuf) {
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let result = file_tree::read_listing(&path);
            bridge.send(UiMsg::DirListed { path, result });
        });
    }

    /// Resolves `path` (handling `.`/`..` and symlinked workspace roots such as macOS `/var` →
    /// `/private/var`) against the deepest containing open workspace, returning `(root, target)`
    /// anchored under that workspace's `root_path` so file-tree keys and editor paths match.
    pub(super) fn resolve_in_open_workspace(&self, path: &Path) -> Option<(PathBuf, PathBuf)> {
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
            self.warn(crate::i18n::t().app.warn_not_in_workspace);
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
    pub(super) fn refresh_tree(&mut self) {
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
                    let report =
                        ErrorReport::new(crate::i18n::t().app.err_list_files, e.to_string());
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
    pub(super) fn open_file_picker(&mut self) {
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
                    let report =
                        ErrorReport::new(crate::i18n::t().app.err_list_files, e.to_string());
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
                    message: (crate::i18n::t().app.err_save_image)(&e.to_string()),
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

    pub(super) fn on_file_opened(
        &mut self,
        path: PathBuf,
        content: Result<Box<editor::Loaded>, String>,
    ) {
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
                    self.report(ErrorReport::new(crate::i18n::t().app.err_open_file, e));
                }
            }
        }
    }

    pub(super) fn on_image_reloaded(
        &mut self,
        id: EditorId,
        result: Result<egui::ColorImage, String>,
    ) {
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

    pub(super) fn on_saved(&mut self, id: EditorId, revision: u64, outcome: SaveOutcome) {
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
            SaveOutcome::Failed(e) => {
                self.report(ErrorReport::new(crate::i18n::t().app.err_save_file, e))
            }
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

    pub(super) fn close_editor(&mut self, id: EditorId) {
        self.editors.map.remove(&id);
        if self.editors.pending_close == Some(id) {
            self.editors.pending_close = None;
        }
        self.drop_window(WindowKind::Editor(id));
    }

    /// Draws the "Save changes?" modal while an editor waits to close.
    pub(super) fn editor_modal(&mut self, ctx: &egui::Context) {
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

    pub(super) fn resolve_close(&mut self, id: EditorId, choice: CloseChoice) {
        self.editors.pending_close = None;
        match choice {
            CloseChoice::Save => self.save_editor(id, false, true),
            CloseChoice::DontSave => self.close_editor(id),
            CloseChoice::Cancel => {}
        }
    }

    /// Compares open files with disk every `DISK_POLL`, or at once when `force`. The stats and
    /// reads run off the UI thread and come back as `UiMsg::EditorsChecked`.
    pub(super) fn check_editors(&mut self, ctx: &egui::Context, force: bool) {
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
    pub(super) fn on_editors_checked(
        &mut self,
        changed: Vec<(EditorId, SystemTime, editor::DiskChange)>,
    ) {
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
}
