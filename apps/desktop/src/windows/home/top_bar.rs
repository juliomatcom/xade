//! The top bar: view toggle, search, scope and provider dropdowns.

use super::*;

/// Fallback room for the centered toggle plus the right-hand buttons, used until both have been
/// measured (translations widen them).
const TOP_BAR_RESERVED: f32 = 214.0 + 180.0;

/// The search field shrinks into the space left of the toggle and right-hand buttons, measured
/// the previous frame so longer translations never push them over it. A third narrower than the
/// room left, so the field stays short and the bar breathes.
pub(super) fn search_width(available: f32, reserved: Option<f32>) -> f32 {
    (available - reserved.unwrap_or(TOP_BAR_RESERVED)).clamp(60.0, 320.0) * 2.0 / 3.0
}

/// The Home / Workspace toggle and Remote Relay, boxed and centered in the top bar so they read as
/// one control.
pub(super) fn view_toggle(app: &mut App, ui: &mut egui::Ui, area: egui::Rect) {
    let t = &crate::i18n::t().windows;
    let id = egui::Id::unique("view_toggle_width");
    let width = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(190.0);
    // The gap between the clusters as of the previous frame; centered on the bar when it
    // fits there, else on the gap.
    let (lo, hi) = ui
        .data(|d| d.get_temp::<(f32, f32)>(egui::Id::unique("top_bar_gap")))
        .map_or((area.left(), area.right()), |(l, r)| (l + 12.0, r - 12.0));
    let half = width / 2.0;
    let x = if lo + half <= hi - half {
        area.center().x.clamp(lo + half, hi - half)
    } else {
        (lo + hi) / 2.0
    };
    let rect = egui::Rect::from_center_size(
        egui::pos2(x, area.center().y),
        egui::vec2(width, area.height()),
    );
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    let used = egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, theme::border_strong()))
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(&mut child, |ui| {
            let to_home = ui
                .selectable_label(app.view == View::Home, icons::with(icons::HOME, t.top_home))
                .on_hover_text((t.top_toggle_tip)(&keymap::shortcut_text(
                    Action::ToggleView,
                )))
                .clicked();
            let to_ws = ui
                .selectable_label(
                    app.view == View::Workspace,
                    icons::with(icons::WORKSPACE, t.top_workspace),
                )
                .clicked();
            if to_home {
                app.view = View::Home;
                app.refresh_cards();
            } else if to_ws && !app.layout.is_empty() {
                app.view = View::Workspace;
            }
            // Lit while a phone is being paired or connected.
            let sharing = app.remote.phase().is_sharing();
            let resp = ui
                .add(
                    egui::Button::selectable(sharing, "")
                        .min_size(egui::vec2(28.0, ui.spacing().interact_size.y)),
                )
                .on_hover_text(t.top_remote_relay_tip);
            resp.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::Button, true, sharing, icons::REMOTE_RELAY)
            });
            let color = if sharing {
                ui.visuals().selection.stroke.color
            } else {
                ui.visuals().text_color()
            };
            let galley = ui.painter().layout_no_wrap(
                icons::REMOTE_RELAY.to_string(),
                egui::TextStyle::Button.resolve(ui.style()),
                color,
            );
            let pos = resp.rect.center() - galley.mesh_bounds.center().to_vec2();
            ui.painter().galley(pos, galley, color);
            if resp.clicked() {
                app.remote.open = true;
            }
        })
        .response
        .rect
        .width();
    ui.data_mut(|d| d.insert_temp(id, used));
}

pub fn top_bar(app: &mut App, ui: &mut egui::Ui) {
    let t = &crate::i18n::t().windows;
    let frame = egui::Frame::new()
        .fill(theme::bg_app())
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .inner_margin(egui::Margin::symmetric(12, 8));
    egui::Panel::top("top_bar").frame(frame).show(ui, |ui| {
        let area = ui.max_rect();
        view_toggle(app, ui, area);
        let reserved = ui.data(|d| {
            let toggle = d.get_temp::<f32>(egui::Id::unique("view_toggle_width"))?;
            let buttons = d.get_temp::<f32>(egui::Id::unique("top_bar_buttons_width"))?;
            Some(toggle + buttons + 48.0)
        });
        ui.horizontal(|ui| {
            app_menu(app, ui);
            scope_dropdown(app, ui);
            session_controls(app, ui);
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut app.home.search)
                        .hint_text(t.top_search_hint)
                        .desired_width(search_width(ui.available_width(), reserved)),
                )
                .on_hover_text((t.top_search_tip)(&keymap::shortcut_text(
                    Action::SearchSessions,
                )));
            if std::mem::take(&mut app.home.focus_search) {
                resp.request_focus();
            }
            // The results are in Home.
            if resp.clicked() || resp.changed() {
                app.view = View::Home;
            }
            if resp.changed() {
                app.home.search_changed_at = Some(Instant::now());
            }
            let left_end = ui.min_rect().right();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                settings_button(app, ui);
                if ui
                    .button(icons::SHORTCUTS)
                    .on_hover_text((t.top_shortcuts_tip)(&keymap::shortcut_text(
                        Action::Shortcuts,
                    )))
                    .clicked()
                {
                    app.keymaps_open = true;
                }
                let can_tile = app.view == View::Workspace && !app.layout.is_empty();
                if ui
                    .add_enabled(
                        can_tile,
                        egui::Button::new(icons::with(icons::TILE, t.top_tile)),
                    )
                    .on_hover_text((t.top_tile_tip)(&keymap::shortcut_text(Action::Retile)))
                    .clicked()
                {
                    app.retile();
                }
                let buttons = ui.min_rect().width();
                ui.data_mut(|d| d.insert_temp(egui::Id::unique("top_bar_buttons_width"), buttons));
                // The meters give way when the centered toggle would not fit beside them.
                let toggle = ui
                    .data(|d| d.get_temp::<f32>(egui::Id::unique("view_toggle_width")))
                    .unwrap_or(190.0);
                let room = ui.min_rect().left() - left_end;
                // Every available CLI provider gets a group, even one that reports no quota.
                // Local AI runs on this machine, so it has no quota to chart.
                let shown: Vec<(ProviderId, Vec<QuotaGroup>)> = app
                    .selectable_providers()
                    .into_iter()
                    .filter(|p| *p != ProviderId::Local)
                    .map(|p| (p, quota_groups(app, p)))
                    .collect();
                let widths: Vec<f32> = shown
                    .iter()
                    .map(|(_, g)| quota_slot_width(g.len()))
                    .collect();
                let fit = quota_groups_that_fit(room, toggle, &widths);
                // Right to left: the last provider is drawn first, so the first ends up leftmost.
                for (p, groups) in shown.iter().take(fit).rev() {
                    quota_group(ui, *p, app.provider_name(*p), groups);
                    ui.add_space(8.0);
                }
                let right_start = ui.min_rect().left();
                ui.data_mut(|d| {
                    d.insert_temp(egui::Id::unique("top_bar_gap"), (left_end, right_start))
                });
            });
        });
    });
}

/// The gear at the top right: click opens `settings.json`, right-click offers the defaults.
pub(super) fn settings_button(app: &mut App, ui: &mut egui::Ui) {
    let t = &crate::i18n::t().windows;
    let gear = ui
        .button(icons::SETTINGS)
        .on_hover_text((t.top_settings_tip)(&keymap::shortcut_text(
            Action::OpenSettings,
        )));
    if gear.clicked() {
        app.open_settings();
    }
    gear.context_menu(|ui| {
        if ui
            .button(t.top_restore_settings)
            .on_hover_text(t.top_restore_settings_tip)
            .clicked()
        {
            app.restore_default_settings();
            ui.close();
        }
    });
}

pub(super) fn scope_dropdown(app: &mut App, ui: &mut egui::Ui) {
    let t = &crate::i18n::t().windows;
    let current = app
        .home
        .scope
        .map(|id| app.workspace_name(id))
        .unwrap_or_else(|| t.top_all_workspaces.into());
    let mut picked = None;
    egui::ComboBox::from_id_salt("scope")
        .selected_text(current)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(app.home.scope.is_none(), t.top_all_workspaces)
                .clicked()
            {
                picked = Some(None);
            }
            for w in app.home.workspaces.iter().filter(|w| w.is_open) {
                let sel = app.home.scope == Some(w.id);
                if ui.selectable_label(sel, &w.display_name).clicked() {
                    picked = Some(Some(w.id));
                }
            }
        });
    if let Some(scope) = picked {
        set_scope(app, scope);
    }
}

pub(super) fn set_scope(app: &mut App, scope: Option<WorkspaceId>) {
    if app.home.scope != scope {
        app.home.scope = scope;
        app.home.page = 0;
        app.refresh_cards();
    }
}

/// The accessible name of an icon-only button, which would otherwise be its glyph.
fn named(button: &egui::Response, enabled: bool, name: &str) {
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
}

/// Open session, New Session and (when 2+ providers are available) the provider picker, grouped
/// in one container on the left of the top bar.
pub(super) fn session_controls(app: &mut App, ui: &mut egui::Ui) {
    let t = &crate::i18n::t().windows;
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, theme::border_strong()))
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(icons::OPEN_SESSION)
                    .on_hover_text((t.top_open_session_tip)(&keymap::shortcut_text(
                        Action::OpenPicker,
                    )))
                    .clicked()
                {
                    app.run_action(Action::OpenPicker);
                }
                let enabled = app.home.scope.is_some() && app.new_provider().is_some();
                let new = ui
                    .add_enabled(
                        enabled,
                        controls::primary_button(icons::with(icons::NEW_SESSION, t.top_session)),
                    )
                    .on_disabled_hover_text(t.top_select_workspace)
                    .on_hover_text((t.top_new_session_tip)(&keymap::shortcut_text(
                        Action::NewSession,
                    )));
                named(&new, enabled, t.top_new_session);
                if new.clicked() {
                    app.new_session();
                }
                let terminal = ui
                    .button(icons::TERMINAL)
                    .on_hover_text((t.top_new_terminal_tip)(&keymap::shortcut_text(
                        Action::NewTerminal,
                    )));
                named(&terminal, true, t.top_new_terminal);
                if terminal.clicked() {
                    app.open_terminal();
                }
                let disabled_tip = if app.home.scope.is_none() {
                    t.top_select_workspace
                } else {
                    t.top_no_provider
                };
                let multi_btn = ui
                    .add_enabled(enabled, egui::Button::new(icons::MULTI))
                    .on_disabled_hover_text(disabled_tip)
                    .on_hover_text((t.top_new_multi_tip)(&keymap::shortcut_text(
                        Action::NewMultiSession,
                    )));
                named(&multi_btn, enabled, t.top_multi);
                if multi_btn.clicked() {
                    app.open_multi_create();
                }
                provider_dropdown(app, ui);
            });
        });
}

/// A provider's CLI symbol sized for a text row, tinted like everywhere else.
pub(crate) fn provider_icon(ctx: &egui::Context, id: ProviderId) -> Option<egui::Image<'static>> {
    let tex = crate::chat::conversation::cli_symbol(ctx, id)?;
    let size = egui::vec2(PROVIDER_ICON_SIZE, PROVIDER_ICON_SIZE);
    Some(
        egui::Image::new((tex.id(), size))
            .tint(crate::chat::conversation::symbol_tint(id))
            .fit_to_exact_size(size),
    )
}

pub(super) const PROVIDER_ICON_SIZE: f32 = 14.0;

/// Picks the provider of new sessions; hidden unless two or more providers are available
/// (including the Local setup entry when Local is not ready yet).
pub(super) fn provider_dropdown(app: &mut App, ui: &mut egui::Ui) {
    let ids = app.selectable_providers();
    let local_setup = app.local.is_some() && !ids.contains(&ProviderId::Local);
    let Some(current) = app
        .new_provider()
        .filter(|_| ids.len() + usize::from(local_setup) > 1)
    else {
        return;
    };
    let mut picked = None;
    let mut open_local = false;
    let current_name = app.provider_name(current);
    let label = format!("{current_name} {}", icons::EXPANDED);
    let trigger = match provider_icon(ui.ctx(), current) {
        Some(icon) => egui::Button::new((icon, label)),
        None => egui::Button::new(label),
    };
    let (btn, _) = egui::containers::menu::MenuButton::from_button(trigger).ui(ui, |ui| {
        for id in ids {
            let name = app.provider_name(id);
            let row = match provider_icon(ui.ctx(), id) {
                Some(icon) => egui::Button::selectable(id == current, (icon, name)),
                None => egui::Button::selectable(id == current, name),
            };
            if ui.add(row).clicked() {
                picked = Some(id);
                ui.close();
            }
        }
        if local_setup {
            let name = app.provider_name(ProviderId::Local);
            let row = match provider_icon(ui.ctx(), ProviderId::Local) {
                Some(icon) => egui::Button::selectable(false, (icon, name)),
                None => egui::Button::selectable(false, name),
            };
            if ui.add(row).clicked() {
                open_local = true;
                ui.close();
            }
        }
    });
    btn.widget_info(|| {
        let mut info = egui::WidgetInfo::labeled(egui::Role::ComboBox, true, "");
        info.current_text_value = Some(current_name.to_owned());
        info
    });
    if picked.is_some() {
        app.home.provider_pick = picked;
    }
    if open_local {
        app.open_local_models_modal();
    }
}

/// Label colour of a provider on cards; only Claude has a theme colour of its own.
pub(super) fn provider_color(id: ProviderId) -> egui::Color32 {
    match id {
        ProviderId::Claude => theme::claude(),
        ProviderId::Antigravity
        | ProviderId::Codex
        | ProviderId::OpenCode
        | ProviderId::Grok
        | ProviderId::Copilot
        | ProviderId::Local => theme::text_muted(),
    }
}
