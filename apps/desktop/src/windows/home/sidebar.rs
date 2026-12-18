//! The sidebar, the app menu and the origin filter.

use super::*;

pub fn sidebar(app: &mut App, ui: &mut egui::Ui) {
    let t = &crate::i18n::t().windows;
    let frame = panel_frame(12);
    egui::Panel::left("sidebar")
        .frame(frame)
        .show_separator_line(false)
        .default_size(SIDEBAR_DEFAULT)
        .size_range(SIDEBAR_MIN..=(ui.available_width() * 0.4).max(SIDEBAR_MIN))
        .resizable(true)
        .show(ui, |ui| {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                refresh_button(app, ui);
                // bottom_up: later items sit higher, so the workspace list below takes all
                // remaining height.
                ui.add_space(8.0);
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    // Actions on their own row, the hide arrow at the far end.
                    actions_row(app, ui);
                    heading(ui, t.sidebar_workspaces);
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
                    let mut new_multi = None;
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
                                    // As wide as the tree's rows, its name on the left.
                                    .right_text("")
                                    .min_size(egui::vec2(ui.available_width(), 0.0))
                                    .with_class(theme::ROW_CLASS);
                                let resp = ui.add(row);
                                if resp.clicked() {
                                    next_scope = Some(*id);
                                    actions.push(TreeAction::Toggle(root.clone()));
                                }
                                resp.context_menu(|ui| {
                                    let can_start = app.new_provider().is_some();
                                    let new = ui.add_enabled(
                                        can_start,
                                        egui::Button::new(icons::with(
                                            icons::NEW_SESSION,
                                            t.top_new_session,
                                        ))
                                        .shortcut_text(keymap::shortcut_text(Action::NewSession)),
                                    );
                                    if new.clicked() {
                                        new_session = Some(*id);
                                        ui.close();
                                    }
                                    let multi = ui.add_enabled(
                                        !app.selectable_providers().is_empty(),
                                        egui::Button::new(icons::with(
                                            icons::MULTI,
                                            t.menu_new_multi_session,
                                        ))
                                        .shortcut_text(
                                            keymap::shortcut_text(Action::NewMultiSession),
                                        ),
                                    );
                                    if multi.clicked() {
                                        new_multi = Some(*id);
                                        ui.close();
                                    }
                                    let tree = &crate::i18n::t().workspace;
                                    if ui
                                        .button(icons::with(
                                            icons::TERMINAL,
                                            tree.tree_open_terminal,
                                        ))
                                        .clicked()
                                    {
                                        actions.push(TreeAction::OpenTerminal(root.clone()));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui
                                        .button(icons::with(icons::NEW_FILE, tree.tree_new_file))
                                        .clicked()
                                    {
                                        actions.push(TreeAction::NewFile(root.clone()));
                                        ui.close();
                                    }
                                    if ui
                                        .button(icons::with(icons::ADD_DIR, tree.tree_new_folder))
                                        .clicked()
                                    {
                                        actions.push(TreeAction::NewFolder(root.clone()));
                                        ui.close();
                                    }
                                    if ui
                                        .button(icons::with(icons::PASTE, tree.tree_paste))
                                        .clicked()
                                    {
                                        actions.push(TreeAction::Paste(root.clone()));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui
                                        .button(icons::with(
                                            icons::FOLDER_OPEN,
                                            t.sidebar_view_in_explorer,
                                        ))
                                        .clicked()
                                    {
                                        actions.push(TreeAction::Reveal(root.clone()));
                                        ui.close();
                                    }
                                    if ui
                                        .button(icons::with(
                                            icons::DIFF_REVIEW,
                                            t.sidebar_git_changes,
                                        ))
                                        .clicked()
                                    {
                                        actions.push(TreeAction::GitChanges(root.clone()));
                                        ui.close();
                                    }
                                    if ui
                                        .button(icons::with(icons::MEMORY, t.sidebar_memory))
                                        .clicked()
                                    {
                                        let place = crate::agents::memory::Place {
                                            workspace_id: *id,
                                            cwd: root.clone(),
                                            team: None,
                                        };
                                        app.open_memory(MemoryScope::Workspace, Some(place));
                                        ui.close();
                                    }
                                    ui.separator();
                                    if ui
                                        .button(icons::with(
                                            icons::CLOSE,
                                            t.sidebar_close_workspace,
                                        ))
                                        .clicked()
                                    {
                                        close = Some(*id);
                                        ui.close();
                                    }
                                });
                                let changed = app.git_changed.get(root);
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
                    // The dialog builds itself from the selected workspace, so scope moves first.
                    if let Some(id) = new_multi {
                        set_scope(app, Some(id));
                        app.open_multi_create();
                    }
                });
            });
        });
}

/// Side of the icon buttons.
const ICON_BUTTON: f32 = 26.0;

/// A square icon button of the sidebar actions row. Painted by hand so the glyph's ink, not its
/// advance box, is centered (carets and arrows sit off-center in their font box).
fn icon_button(ui: &mut egui::Ui, glyph: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::Vec2::splat(ICON_BUTTON), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let enabled = ui.is_enabled();
        // A flat ghost button: a soft fill on hover, a firmer one while pressed (never the
        // accent fill other buttons use), and an accent outline for keyboard focus.
        if enabled && (resp.is_pointer_button_down_on() || resp.hovered() || resp.has_focus()) {
            let fill = if resp.is_pointer_button_down_on() {
                theme::bg_selected()
            } else {
                theme::bg_hover()
            };
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(theme::BUTTON_RADIUS), fill);
        }
        if enabled && resp.has_focus() {
            ui.painter().rect_stroke(
                rect,
                egui::CornerRadius::same(theme::BUTTON_RADIUS),
                egui::Stroke::new(1.0, theme::accent()),
                egui::StrokeKind::Inside,
            );
        }
        let color = if enabled {
            theme::text()
        } else {
            theme::text_muted().gamma_multiply(0.65)
        };
        crate::ui::controls::paint_centered_glyph(
            ui,
            rect,
            glyph,
            crate::settings::config::DEFAULT_FONT_SIZE,
            color,
        );
    }
    resp
}

/// The row above the workspaces: add folder and collapse tree at the start, the hide arrow at
/// the far end. Returns the three buttons' rects, in that order.
pub(super) fn actions_row(app: &mut App, ui: &mut egui::Ui) -> [egui::Rect; 3] {
    let t = &crate::i18n::t().windows;
    ui.horizontal(|ui| {
        let add = add_folder_button(app, ui).rect;
        let collapse = collapse_tree_button(app, ui).rect;
        let hide = ui
            .with_layout(Layout::right_to_left(Align::Center), |ui| {
                sidebar_toggle(app, ui, icons::PREV, t.sidebar_hide).rect
            })
            .inner;
        [add, collapse, hide]
    })
    .inner
}

/// The header button that adds a folder as a workspace, like the menu's Add directory.
pub(super) fn add_folder_button(app: &mut App, ui: &mut egui::Ui) -> egui::Response {
    let t = &crate::i18n::t().windows;
    let resp = icon_button(ui, icons::ADD_DIR).on_hover_text(t.menu_add_directory);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t.menu_add_directory));
    if resp.clicked() {
        app.add_directory();
    }
    resp
}

/// The button that collapses every expanded folder in the sidebar file tree.
pub(super) fn collapse_tree_button(app: &mut App, ui: &mut egui::Ui) -> egui::Response {
    let t = &crate::i18n::t().windows;
    let enabled = app.tree.has_expanded();
    let tip = (t.sidebar_collapse_tree_tip)(&keymap::shortcut_text(Action::CollapseTree));
    let resp = ui
        .add_enabled_ui(enabled, |ui| icon_button(ui, icons::COLLAPSE_TREE))
        .inner
        .on_hover_text(&tip)
        .on_disabled_hover_text(&tip);
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, enabled, t.sidebar_collapse_tree)
    });
    if resp.clicked() {
        app.collapse_file_tree();
    }
    resp
}

/// The focused window's file, as the sidebar tree spells it: the one row it marks. Other open
/// files and any file while Home is shown stay unmarked.
pub(super) fn focused_file(app: &App) -> Option<PathBuf> {
    if app.view != View::Workspace {
        return None;
    }
    let WindowKind::Editor(id) = app.focused()? else {
        return None;
    };
    let path = app.editors.map.get(&id)?.path.as_deref()?;
    Some(file_tree::normalize_lexical(path))
}

/// The arrow that hides the sidebar, or shows it again from the collapsed strip.
pub(super) fn sidebar_toggle(
    app: &mut App,
    ui: &mut egui::Ui,
    arrow: &str,
    tip: &str,
) -> egui::Response {
    let tip = format!("{tip} ({})", keymap::shortcut_text(Action::ToggleSidebar));
    let resp = icon_button(ui, arrow).on_hover_text(&tip);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &tip));
    if resp.clicked() {
        app.sidebar_visible = !app.sidebar_visible;
    }
    resp
}

/// The sidebar's rounded panel, inset from the window's edge on the canvas. The outer margin is
/// not painted by the panel: the canvas painted under every panel shows through it.
fn panel_frame(inner: i8) -> egui::Frame {
    egui::Frame::new()
        .fill(theme::bg_sidebar())
        .corner_radius(theme::PANE_RADIUS)
        .inner_margin(egui::Margin::same(inner))
        .outer_margin(egui::Margin {
            left: 12,
            right: 0,
            top: 4,
            bottom: 10,
        })
}

/// The thin strip left of the central area while the sidebar is hidden, holding the arrow
/// that brings it back.
pub fn sidebar_collapsed(app: &mut App, ui: &mut egui::Ui) {
    let frame = panel_frame(9);
    egui::Panel::left("sidebar_collapsed")
        .frame(frame)
        .show_separator_line(false)
        .resizable(false)
        .exact_size(44.0)
        .show(ui, |ui| {
            sidebar_toggle(app, ui, icons::NEXT, crate::i18n::t().windows.sidebar_show);
        });
}

/// Forces a refresh of every provider's sessions; shows progress while it runs.
pub(super) fn refresh_button(app: &mut App, ui: &mut egui::Ui) {
    let t = &crate::i18n::t().windows;
    let busy = app.home.importing;
    let label = if busy {
        t.sidebar_refreshing
    } else {
        t.sidebar_refresh
    };
    let btn = egui::Button::new(icons::with(icons::RETRY, label)).truncate();
    let resp = ui
        .add_enabled_ui(!busy, |ui| ui.add_sized([ui.available_width(), 28.0], btn))
        .inner
        .on_hover_text(t.sidebar_refresh_tip);
    if resp.clicked() {
        app.refresh_sessions();
    }
}

/// The top-left menu: every app action (its shortcut beside it), the theme, settings and the
/// help dialogs.
pub(super) fn app_menu(app: &mut App, ui: &mut egui::Ui) {
    let w = &crate::i18n::t().windows;
    let resp =
        super::top_bar::ghost_icon(ui, icons::MENU, icons::MENU, false).on_hover_text(w.menu_tip);
    egui::Popup::menu(&resp).show(|ui| {
        if ui
            .button(icons::with(icons::ADD_DIR, w.menu_add_directory))
            .clicked()
        {
            app.add_directory();
        }
        ui.menu_button(icons::with(icons::NEW_SESSION, w.menu_sessions), |ui| {
            action_item(app, ui, w.menu_new_session, Action::NewSession);
            if ui
                .add_enabled(
                    app.action_enabled(Action::NewSession),
                    egui::Button::new(w.menu_new_session_window),
                )
                .clicked()
            {
                app.request_new_window(None);
                app.run_action(Action::NewSession);
            }
            action_item(app, ui, w.menu_new_multi_session, Action::NewMultiSession);
            action_item(app, ui, w.menu_new_terminal, Action::NewTerminal);
            action_item(app, ui, w.menu_open_session, Action::OpenPicker);
            action_item(app, ui, w.menu_search_sessions, Action::SearchSessions);
            if ui.button(w.menu_refresh_sessions).clicked() {
                app.refresh_sessions();
            }
            ui.separator();
            action_item(app, ui, w.menu_stop_turn, Action::Stop);
            action_item(app, ui, w.menu_toggle_auto, Action::ToggleAuto);
            action_item(app, ui, w.menu_toggle_voice, Action::ToggleVoice);
            ui.separator();
            focused_session_items(app, ui);
        });
        ui.menu_button(icons::with(icons::FILE, w.menu_files), |ui| {
            action_item(app, ui, w.menu_new_file, Action::NewFile);
            action_item(app, ui, w.menu_open_file, Action::OpenFile);
            action_item(app, ui, w.menu_open_file_by_name, Action::QuickOpen);
            action_item(app, ui, w.menu_reveal_in_sidebar, Action::RevealInSidebar);
            action_item(app, ui, w.menu_collapse_file_tree, Action::CollapseTree);
            ui.separator();
            action_item(app, ui, w.menu_save, Action::Save);
            action_item(app, ui, w.menu_save_as, Action::SaveAs);
        });
        if ui
            .button(icons::with(icons::GIT_BRANCH, w.menu_git))
            .clicked()
        {
            app.open_git_window();
            ui.close();
        }
        if ui
            .button(icons::with(icons::CHANGES_REVIEW, w.menu_changes_review))
            .clicked()
        {
            app.open_changes_review();
            ui.close();
        }
        ui.menu_button(icons::with(icons::WORKSPACE, w.menu_view), |ui| {
            action_item(app, ui, w.menu_home_workspace, Action::ToggleView);
            action_item(app, ui, w.menu_toggle_sidebar, Action::ToggleSidebar);
            action_item(app, ui, w.menu_find_in_window, Action::Find);
            let git = ui.add_enabled(
                app.active_dir().is_some(),
                egui::Button::new(w.menu_git_changes),
            );
            if git.clicked() {
                app.open_git_changes();
                ui.close();
            }
            ui.separator();
            action_item(app, ui, w.menu_retile, Action::Retile);
            action_item(app, ui, w.menu_maximize_restore, Action::Maximize);
            action_item(app, ui, w.menu_next_window, Action::NextWindow);
            action_item(app, ui, w.menu_prev_window, Action::PrevWindow);
            action_item(app, ui, w.menu_close_window, Action::CloseWindow);
        });
        ui.menu_button(icons::with(icons::MEMORY, w.sidebar_memory), |ui| {
            if ui.button(w.menu_global_memory).clicked() {
                app.open_memory(MemoryScope::Global, None);
                ui.close();
            }
            let workspace = app.memory_workspace();
            let button = egui::Button::new(w.menu_workspace_memory);
            let response = ui.add_enabled(workspace.is_some(), button);
            if response.clicked() {
                app.open_memory(MemoryScope::Workspace, workspace);
                ui.close();
            }
            response.on_disabled_hover_text(w.menu_workspace_memory_tip);
            let team = app.focused_team();
            let button = egui::Button::new(w.menu_team_memory);
            let response = ui.add_enabled(team.is_some(), button);
            if response.clicked() {
                app.open_teams(team, Tab::Memory);
                ui.close();
            }
            response.on_disabled_hover_text(w.menu_team_memory_tip);
        });
        if ui.button(icons::with(icons::MULTI, w.menu_teams)).clicked() {
            app.open_teams(app.focused_team(), Tab::Members);
            ui.close();
        }
        let schedules = crate::i18n::t().schedules.menu_item;
        if ui.button(icons::with(icons::SCHEDULE, schedules)).clicked() {
            app.open_schedules_modal();
            ui.close();
        }
        let local_btn = match provider_icon(ui.ctx(), ProviderId::Local) {
            Some(icon) => egui::Button::image_and_text(icon, w.menu_local_models),
            None => egui::Button::new(w.menu_local_models),
        };
        if ui
            .add(local_btn)
            .on_hover_text(w.menu_local_models_tip)
            .clicked()
        {
            app.open_local_models = true;
            ui.close();
        }
        ui.menu_button(icons::with(icons::THEME, w.menu_theme), |ui| {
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
            &icons::with(icons::SETTINGS, w.menu_settings),
            Action::OpenSettings,
        );
        if ui.button(icons::with(icons::MIC, w.menu_voice)).clicked() {
            app.open_voice_setup();
            ui.close();
        }
        if ui
            .button(icons::with(icons::RETRY, w.menu_restore_settings))
            .on_hover_text(w.top_restore_settings_tip)
            .clicked()
        {
            app.restore_default_settings();
        }
        if ui
            .button(icons::with(icons::FILE, w.menu_export_backup))
            .on_hover_text(w.menu_export_backup_tip)
            .clicked()
        {
            app.export_backup();
            ui.close();
        }
        if ui
            .button(icons::with(icons::FOLDER_OPEN, w.menu_import_backup))
            .on_hover_text(w.menu_import_backup_tip)
            .clicked()
        {
            app.import_backup();
            ui.close();
        }
        action_item(
            app,
            ui,
            &icons::with(icons::SHORTCUTS, w.menu_shortcuts),
            Action::Shortcuts,
        );
        ui.separator();
        if ui
            .button(icons::with(icons::USAGE, crate::i18n::t().usage.title))
            .clicked()
        {
            app.open_usage();
            ui.close();
        }
        if ui
            .button(icons::with(icons::STATUS, w.menu_status))
            .clicked()
        {
            app.status_open = true;
        }
        if ui
            .button(icons::with(icons::DATABASE, w.menu_database))
            .clicked()
        {
            app.open_database();
            ui.close();
        }
        if ui
            .button(icons::with(icons::GUIDE, w.menu_setup_guide))
            .clicked()
        {
            app.open_guide();
        }
        if ui.button(icons::with(icons::HELP, w.menu_help)).clicked() {
            app.help_open = true;
        }
        if ui
            .button(icons::with(icons::WHATS_NEW, w.menu_whats_new))
            .clicked()
        {
            app.whats_new.open = true;
        }
        if ui
            .button(icons::with(icons::REMOTE_RELAY, w.menu_remote_relay))
            .on_hover_text(w.top_remote_relay_tip)
            .clicked()
        {
            app.remote.open = true;
        }
        if ui
            .button(icons::with(icons::SUPPORT, w.menu_support))
            .clicked()
        {
            app.support_open = true;
        }
        if ui.button(icons::with(icons::ABOUT, w.menu_about)).clicked() {
            app.about_open = true;
        }
        ui.separator();
        if ui.button(icons::with(icons::EXIT, w.menu_exit)).clicked() {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }
    });
}

/// A menu row for `action`: its shortcut on the right, greyed out while it would do nothing.
pub(super) fn action_item(app: &mut App, ui: &mut egui::Ui, label: &str, action: Action) {
    let button = egui::Button::new(label).shortcut_text(keymap::shortcut_text(action));
    if ui.add_enabled(app.action_enabled(action), button).clicked() {
        app.run_action(action);
    }
}

/// Fork and Continue as Multi-Session for the focused session; both are disabled, with the
/// reason as a tip, when no session is focused or it cannot do either now.
fn focused_session_items(app: &mut App, ui: &mut egui::Ui) {
    let w = &crate::i18n::t().windows;
    let targets = app.selectable_providers();
    let focused = app.focused_session();
    let vm = focused.and_then(|id| app.sessions.get(&id));
    let fork_why = vm.and_then(|vm| crate::windows::session::fork_blocker(vm, &targets));
    let multi_why = vm.and_then(|vm| crate::windows::session::multi_blocker(vm, &targets));
    let has_session = vm.is_some();
    let mut fork = None;
    let resp = ui
        .add_enabled_ui(has_session && fork_why.is_none(), |ui| {
            ui.menu_button(icons::with(icons::FORK, w.menu_fork_session), |ui| {
                fork = crate::windows::session::fork_targets_menu(ui, &app.providers, &targets);
            })
            .response
        })
        .inner;
    if let Some(tip) = fork_why {
        resp.on_disabled_hover_text(tip);
    }
    let promote = ui.add_enabled(
        has_session && multi_why.is_none(),
        egui::Button::new(icons::with(icons::MULTI, w.menu_promote_multi)),
    );
    let promote_clicked = promote.clicked();
    if let Some(tip) = multi_why {
        promote.on_disabled_hover_text(tip);
    }
    if let (Some(id), Some(target)) = (focused, fork) {
        app.fork_session(id, target);
    }
    if let (Some(id), true) = (focused, promote_clicked) {
        app.open_promote_multi(id);
        ui.close();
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
    let t = &crate::i18n::t().windows;
    let mut picked = None;
    ui.horizontal(|ui| {
        for (label, value) in [
            (t.sidebar_origin_all, None),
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
