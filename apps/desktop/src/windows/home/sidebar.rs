//! The sidebar, the app menu and the origin filter.

use super::*;

pub fn sidebar(app: &mut App, ui: &mut egui::Ui) {
    let frame = egui::Frame::new()
        .fill(theme::bg_sidebar())
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .inner_margin(egui::Margin::same(12));
    egui::Panel::left("sidebar")
        .frame(frame)
        .default_size(SIDEBAR_DEFAULT)
        .size_range(SIDEBAR_MIN..=(ui.available_width() * 0.4).max(SIDEBAR_MIN))
        .resizable(true)
        .show(ui, |ui| {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                refresh_button(app, ui);
                // bottom_up: later items sit higher, so the workspace list below takes all
                // remaining height.
                ui.add_space(8.0);
                ui.separator();
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        heading(ui, "Workspaces");
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            sidebar_toggle(app, ui, icons::PREV, "Hide sidebar");
                            collapse_tree_button(app, ui);
                        });
                    });
                    let all = egui::Button::selectable(app.home.scope.is_none(), "All Workspaces")
                        .with_class(theme::ROW_CLASS);
                    if ui.add(all).clicked() {
                        set_scope(app, None);
                    }
                    let rows: Vec<(WorkspaceId, PathBuf, String, usize)> = app
                        .home
                        .workspaces
                        .iter()
                        .filter(|w| w.is_open)
                        .map(|w| {
                            let name = w.display_name.clone();
                            (w.id, w.root_path.clone(), name, app.live_count(w.id))
                        })
                        .collect();
                    // Only expanded folders are walked and off-screen rows are not painted, so
                    // uneven row heights rule out `show_rows`.
                    let mut actions = Vec::new();
                    let mut close = None;
                    let mut new_session = None;
                    let mut next_scope = None;
                    let mut scrolled = false;
                    let selected_file = focused_file(app);
                    egui::ScrollArea::vertical()
                        .id_salt("workspaces")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for (id, root, name, live) in &rows {
                                let chevron = if app.tree.is_expanded(root) {
                                    icons::EXPANDED
                                } else {
                                    icons::COLLAPSED
                                };
                                let name = if *live > 0 {
                                    format!("{name}  ({live})")
                                } else {
                                    name.clone()
                                };
                                let selected = app.home.scope == Some(*id);
                                let text = icons::with(chevron, &name);
                                let row = egui::Button::selectable(selected, text)
                                    .truncate()
                                    .with_class(theme::ROW_CLASS);
                                let resp = ui.add(row);
                                if resp.clicked() {
                                    next_scope = Some(*id);
                                    actions.push(TreeAction::Toggle(root.clone()));
                                }
                                resp.context_menu(|ui| {
                                    let can_start = app.new_provider().is_some();
                                    let new =
                                        ui.add_enabled(can_start, egui::Button::new("New Session"));
                                    if new.clicked() {
                                        new_session = Some(*id);
                                        ui.close();
                                    }
                                    if ui.button("View in explorer").clicked() {
                                        actions.push(TreeAction::Reveal(root.clone()));
                                        ui.close();
                                    }
                                    if ui.button("Git changes").clicked() {
                                        actions.push(TreeAction::GitChanges(root.clone()));
                                        ui.close();
                                    }
                                    if ui.button("Memory").clicked() {
                                        let place = crate::agents::memory::Place {
                                            workspace_id: *id,
                                            cwd: root.clone(),
                                            team: None,
                                        };
                                        app.open_memory(MemoryScope::Workspace, Some(place));
                                        ui.close();
                                    }
                                    if ui.button("Close workspace").clicked() {
                                        close = Some(*id);
                                        ui.close();
                                    }
                                });
                                let changed = match app.git.get(root) {
                                    Some(GitState::Repo { changed, .. }) => Some(changed),
                                    _ => None,
                                };
                                scrolled |= file_tree::show(
                                    ui,
                                    &app.tree,
                                    root,
                                    1,
                                    changed,
                                    selected_file.as_deref(),
                                    &mut actions,
                                );
                            }
                        });
                    if let Some(id) = next_scope {
                        set_scope(app, Some(id));
                    }
                    if scrolled {
                        app.tree.clear_scroll();
                    }
                    for action in actions {
                        app.tree_action(action);
                    }
                    if let Some(id) = close {
                        app.close_workspace(id);
                    }
                    if let Some(id) = new_session {
                        set_scope(app, Some(id));
                        app.new_session_in(id);
                    }
                });
            });
        });
}

/// The button that collapses every expanded folder in the sidebar file tree.
pub(super) fn collapse_tree_button(app: &mut App, ui: &mut egui::Ui) {
    let enabled = app.tree.has_expanded();
    let tip = format!(
        "Collapse file tree ({})",
        keymap::shortcut_text(Action::CollapseTree)
    );
    let resp = ui
        .add_enabled(enabled, egui::Button::new(icons::COLLAPSE_TREE).small())
        .on_hover_text(&tip)
        .on_disabled_hover_text(&tip);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Collapse file tree")
    });
    if resp.clicked() {
        app.collapse_file_tree();
    }
}

/// The focused window's file, as the sidebar tree spells it: the one row it marks. Other open
/// files and any file while Home is shown stay unmarked.
pub(super) fn focused_file(app: &App) -> Option<PathBuf> {
    if app.view != View::Workspace {
        return None;
    }
    let WindowKind::Editor(id) = app.focused? else {
        return None;
    };
    let path = app.editors.map.get(&id)?.path.as_deref()?;
    Some(file_tree::normalize_lexical(path))
}

/// The arrow that hides the sidebar, or shows it again from the collapsed strip.
pub(super) fn sidebar_toggle(app: &mut App, ui: &mut egui::Ui, arrow: &str, tip: &str) {
    let tip = format!("{tip} ({})", keymap::shortcut_text(Action::ToggleSidebar));
    if ui
        .add(egui::Button::new(arrow).small())
        .on_hover_text(tip)
        .clicked()
    {
        app.sidebar_visible = !app.sidebar_visible;
    }
}

/// The thin strip left of the central area while the sidebar is hidden, holding the arrow
/// that brings it back.
pub fn sidebar_collapsed(app: &mut App, ui: &mut egui::Ui) {
    let frame = egui::Frame::new()
        .fill(theme::bg_sidebar())
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .inner_margin(egui::Margin::same(8));
    egui::Panel::left("sidebar_collapsed")
        .frame(frame)
        .resizable(false)
        .exact_size(44.0)
        .show(ui, |ui| {
            sidebar_toggle(app, ui, icons::NEXT, "Show sidebar")
        });
}

/// Forces a refresh of every provider's sessions; shows progress while it runs.
pub(super) fn refresh_button(app: &mut App, ui: &mut egui::Ui) {
    let busy = app.home.importing;
    let label = if busy {
        "Refreshing\u{2026}"
    } else {
        "Refresh sessions"
    };
    let btn = egui::Button::new(icons::with(icons::RETRY, label)).truncate();
    let resp = ui
        .add_enabled_ui(!busy, |ui| ui.add_sized([ui.available_width(), 28.0], btn))
        .inner
        .on_hover_text("Re-read the sessions of every provider now");
    if resp.clicked() {
        app.refresh_sessions();
    }
}

/// The top-left menu: every app action (its shortcut beside it), the theme, settings and the
/// help dialogs.
pub(super) fn app_menu(app: &mut App, ui: &mut egui::Ui) {
    ui.menu_button(icons::MENU, |ui| {
        if ui
            .button(icons::with(icons::ADD_DIR, "Add Directory"))
            .clicked()
        {
            app.add_directory();
        }
        ui.menu_button(icons::with(icons::NEW_SESSION, "Sessions"), |ui| {
            action_item(app, ui, "New Session", Action::NewSession);
            action_item(app, ui, "New Multi-Session", Action::NewMultiSession);
            action_item(app, ui, "Open Session", Action::OpenPicker);
            action_item(app, ui, "Search Sessions", Action::SearchSessions);
            if ui.button("Refresh Sessions").clicked() {
                app.refresh_sessions();
            }
            ui.separator();
            action_item(app, ui, "Stop Turn", Action::Stop);
            action_item(app, ui, "Toggle Auto Mode", Action::ToggleAuto);
        });
        ui.menu_button(icons::with(icons::FILE, "Files"), |ui| {
            action_item(app, ui, "New File", Action::NewFile);
            action_item(app, ui, "Open File", Action::OpenFile);
            action_item(app, ui, "Open File by Name", Action::QuickOpen);
            action_item(app, ui, "Reveal in Sidebar", Action::RevealInSidebar);
            action_item(app, ui, "Collapse File Tree", Action::CollapseTree);
            ui.separator();
            action_item(app, ui, "Save", Action::Save);
            action_item(app, ui, "Save As", Action::SaveAs);
        });
        ui.menu_button(icons::with(icons::WORKSPACE, "View"), |ui| {
            action_item(app, ui, "Home / Workspace", Action::ToggleView);
            action_item(app, ui, "Toggle Sidebar", Action::ToggleSidebar);
            action_item(app, ui, "Find in Window", Action::Find);
            let git = ui.add_enabled(app.active_dir().is_some(), egui::Button::new("Git Changes"));
            if git.clicked() {
                app.open_git_changes();
                ui.close();
            }
            ui.separator();
            action_item(app, ui, "Re-tile Windows", Action::Retile);
            action_item(app, ui, "Maximize / Restore", Action::Maximize);
            action_item(app, ui, "Next Window", Action::NextWindow);
            action_item(app, ui, "Previous Window", Action::PrevWindow);
            action_item(app, ui, "Close Window", Action::CloseWindow);
        });
        ui.menu_button(icons::with(icons::MEMORY, "Memory"), |ui| {
            if ui.button("Global memory").clicked() {
                app.open_memory(MemoryScope::Global, None);
                ui.close();
            }
            let workspace = app.memory_workspace();
            let button = egui::Button::new("Workspace memory");
            let response = ui.add_enabled(workspace.is_some(), button);
            if response.clicked() {
                app.open_memory(MemoryScope::Workspace, workspace);
                ui.close();
            }
            response.on_disabled_hover_text("Select a workspace in the sidebar first.");
            let team = app.focused_team();
            let button = egui::Button::new("Team memory");
            let response = ui.add_enabled(team.is_some(), button);
            if response.clicked() {
                app.open_teams(team, Tab::Memory);
                ui.close();
            }
            response.on_disabled_hover_text("Focus a saved team's Multi-Session first.");
        });
        if ui
            .button(icons::with(icons::MULTI, "Teams\u{2026}"))
            .clicked()
        {
            app.open_teams(app.focused_team(), Tab::Members);
            ui.close();
        }
        let local_btn = match provider_icon(ui.ctx(), ProviderId::Local) {
            Some(icon) => egui::Button::image_and_text(icon, "Local models\u{2026}"),
            None => egui::Button::new("Local models\u{2026}"),
        };
        if ui
            .add(local_btn)
            .on_hover_text("Run models and coding agents locally on this machine")
            .clicked()
        {
            app.open_local_models = true;
            ui.close();
        }
        ui.menu_button(icons::with(icons::THEME, "Theme"), |ui| {
            for mode in theme::Mode::ALL {
                if ui
                    .radio(app.config.theme_mode == mode, mode.label())
                    .clicked()
                {
                    app.set_theme_mode(mode);
                    ui.close();
                }
            }
        });
        let t = &crate::i18n::t().settings;
        ui.menu_button(t.language, |ui| {
            let choices = std::iter::once((None, t.language_auto))
                .chain(crate::i18n::Locale::ALL.map(|l| (Some(l), l.label())));
            for (language, label) in choices {
                if ui.radio(app.config.language == language, label).clicked() {
                    app.set_language(language);
                    ui.close();
                }
            }
        });
        ui.separator();
        action_item(
            app,
            ui,
            &icons::with(icons::SETTINGS, "Settings"),
            Action::OpenSettings,
        );
        if ui
            .button(icons::with(icons::RETRY, "Restore Default Settings"))
            .on_hover_text("The current file is kept as settings.json.bak")
            .clicked()
        {
            app.restore_default_settings();
        }
        if ui
            .button(icons::with(icons::FILE, "Export Backup\u{2026}"))
            .on_hover_text("Save your sessions, settings, teams and memory to one file")
            .clicked()
        {
            app.export_backup();
            ui.close();
        }
        if ui
            .button(icons::with(icons::OPEN_SESSION, "Import Backup\u{2026}"))
            .on_hover_text(
                "Restore settings and add sessions from a backup file; existing sessions are kept",
            )
            .clicked()
        {
            app.import_backup();
            ui.close();
        }
        action_item(
            app,
            ui,
            &icons::with(icons::SHORTCUTS, "Shortcuts"),
            Action::Shortcuts,
        );
        ui.separator();
        if ui.button(icons::with(icons::STATUS, "Status")).clicked() {
            app.status_open = true;
        }
        if ui
            .button(icons::with(icons::GUIDE, "Setup guide"))
            .clicked()
        {
            app.open_guide();
        }
        if ui.button(icons::with(icons::HELP, "Help")).clicked() {
            app.help_open = true;
        }
        if ui
            .button(icons::with(icons::WHATS_NEW, "What's new"))
            .clicked()
        {
            app.whats_new.open = true;
        }
        if ui.button(icons::with(icons::ABOUT, "About Xade")).clicked() {
            app.about_open = true;
        }
        ui.separator();
        if ui.button(icons::with(icons::EXIT, "Exit")).clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    })
    .response
    .on_hover_text("Menu");
}

/// A menu row for `action`: its shortcut on the right, greyed out while it would do nothing.
pub(super) fn action_item(app: &mut App, ui: &mut egui::Ui, label: &str, action: Action) {
    let button = egui::Button::new(label).shortcut_text(keymap::shortcut_text(action));
    if ui.add_enabled(app.action_enabled(action), button).clicked() {
        app.run_action(action);
    }
}

pub(crate) fn origin_label(o: SessionOrigin) -> &'static str {
    match o {
        SessionOrigin::Xade => "Xade",
        SessionOrigin::ClaudeCode => "Claude Code",
        SessionOrigin::Codex => "Codex",
    }
}

/// Small outlined tag naming where a session was created.
pub fn origin_badge(ui: &mut egui::Ui, origin: SessionOrigin) {
    let color = match origin {
        SessionOrigin::Xade => theme::accent(),
        SessionOrigin::ClaudeCode => theme::claude(),
        SessionOrigin::Codex => theme::text_muted(),
    };
    crate::ui::controls::badge(ui, origin_label(origin), color);
}

pub(super) fn origin_filter(app: &mut App, ui: &mut egui::Ui) {
    let mut picked = None;
    ui.horizontal(|ui| {
        for (label, value) in [
            ("All", None),
            ("Xade", Some(SessionOrigin::Xade)),
            ("Claude Code", Some(SessionOrigin::ClaudeCode)),
            ("Codex", Some(SessionOrigin::Codex)),
        ] {
            if ui
                .selectable_label(app.home.origin == value, label)
                .clicked()
            {
                picked = Some(value);
            }
        }
    });
    if let Some(origin) = picked.filter(|o| *o != app.home.origin) {
        app.home.origin = origin;
        app.home.page = 0;
        app.refresh_cards();
    }
}
