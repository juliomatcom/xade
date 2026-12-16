//! Workspace windows, folders, focus and quitting.

use super::*;

impl App {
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
    pub(super) fn open_folder(&self, root_path: PathBuf) {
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
                let report =
                    ErrorReport::new(crate::i18n::t().app.err_close_workspace, e.to_string());
                return bridge.send(UiMsg::Report(report));
            }
            xade_runtime::flush(&writer).await;
            // Taken after the flush, right before the read, so generation order matches snapshot order.
            let generation = gen_counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
            match reader.list_workspaces().await {
                Ok(ws) => bridge.send(UiMsg::Workspaces(generation, ws)),
                Err(e) => read_failed(&bridge, crate::i18n::t().app.err_read_workspaces, &e),
            }
        });
    }

    pub fn window_exists(&self, kind: WindowKind) -> bool {
        match kind {
            WindowKind::Session(id) => self.sessions.contains_key(&id),
            WindowKind::MultiSession(id) => self.multi_sessions.contains_key(&id),
            WindowKind::Editor(id) => self.editors.map.contains_key(&id),
            WindowKind::Terminal(id) => self.terminals.contains(id),
            WindowKind::Guide => self.guide.is_some(),
            WindowKind::Database => self.database.is_some(),
        }
    }

    pub(super) fn add_window(&mut self, kind: WindowKind) {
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
    pub(super) fn restore_windows(&mut self, file: PathBuf) {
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
    pub(super) fn save_windows(&mut self) {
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
                // A shell cannot be brought back.
                WindowKind::Terminal(_) | WindowKind::Guide | WindowKind::Database => None,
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
        self.request_composer_focus(kind);
    }

    pub(crate) fn request_composer_focus(&mut self, kind: WindowKind) {
        match kind {
            WindowKind::Session(id) => {
                if let Some(vm) = self.sessions.get_mut(&id) {
                    if vm.renaming.is_none() {
                        vm.focus_input = true;
                    }
                }
            }
            WindowKind::MultiSession(id) => {
                if let Some(mvm) = self.multi_sessions.get_mut(&id) {
                    if mvm.renaming.is_none() {
                        mvm.focus_input = true;
                    }
                }
            }
            _ => {}
        }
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

    /// Opens a terminal window in `target_dir`; its shell starts off the UI thread.
    pub fn open_terminal(&mut self) {
        let shell = self.config.terminal_shell.clone();
        let cwd = self.target_dir();
        let vm = TerminalVm::new(shell.as_deref(), cwd.clone());
        let shared = vm.shared.clone();
        let id = self.terminals.insert(vm);
        self.focus(WindowKind::Terminal(id));
        let bridge = self.bridge.clone();
        self.rt.spawn_blocking(move || {
            let result = pty::spawn(shell.as_deref(), &cwd, shared, bridge.ctx.clone());
            bridge.send(UiMsg::TerminalReady { id, result });
        });
    }

    /// Closes a terminal window, ending its shell.
    pub fn close_terminal(&mut self, id: TerminalId) {
        self.terminals.remove(id);
        self.drop_window(WindowKind::Terminal(id));
    }

    /// The shell's process id and the visible screen of every terminal window, for the e2e
    /// tests: a terminal is painted, so it has no labels to read.
    pub fn terminal_screens(&self) -> Vec<(Option<u32>, String)> {
        self.terminals.screens()
    }

    pub fn close_session(&mut self, id: SessionId) {
        let _ = self.cmd_tx.send(ManagerCmd::Close { session_id: id });
        self.drop_session(id);
    }

    pub(super) fn drop_session(&mut self, id: SessionId) {
        self.sessions.remove(&id);
        self.computer.forget(id);
        self.drop_window(WindowKind::Session(id));
    }

    pub(super) fn drop_window(&mut self, kind: WindowKind) {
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
                Some(WindowKind::Terminal(id)) => {
                    if let Some(vm) = self.terminals.get(id) {
                        return Some(vm.cwd.clone());
                    }
                }
                Some(WindowKind::Guide | WindowKind::Database) | None => {}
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

    /// Cancels a window close: busy sessions are asked about first, and every close waits for
    /// the sessions to end.
    pub(super) fn guard_close(&mut self, ctx: &egui::Context) {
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
    pub(super) fn begin_exit(&mut self, ctx: &egui::Context) {
        self.quit = Some(Quit::default());
        xade_core::proc::signal_shutdown();
        self.terminals.close_all();
        self.shutdown_voice();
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
    pub(super) fn close_after_quit(&mut self, ctx: &egui::Context) {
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
    pub(super) fn loading_overlay(&mut self, ctx: &egui::Context) {
        let frame = ctx.cumulative_frame_nr();
        if let Some(quit) = self.quit.as_mut() {
            loading::show(ctx, crate::i18n::t().app.loading_saving);
            quit.shown.get_or_insert(frame);
        } else if let Some(pending) = self.pending_theme.as_mut() {
            loading::show(ctx, crate::i18n::t().app.loading_theme);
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
}
