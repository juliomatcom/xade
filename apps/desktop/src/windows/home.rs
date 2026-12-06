//! Home view and the shell panels it shares with the workspace view (top bar, sidebar).

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::class::HasClasses as _;
use egui::{Align, Layout, RichText};
use egui_commonmark::CommonMarkCache;
use time::OffsetDateTime;
use xade_core::{
    MemoryScope, ProviderError, ProviderId, QuotaGroup, QuotaKind, QuotaWindow, SessionOrigin,
    SessionStatus, Workspace, WorkspaceId,
};
use xade_runtime::git::GitState;
use xade_store::SessionCard;

use crate::agents::running;
use crate::agents::teams::modal::Tab;
use crate::app::{App, View};
use crate::chat::rich::markdown::markdown;
use crate::icons;
use crate::settings::keymap::{self, Action};
use crate::settings::theme;
use crate::windows::header;
use crate::workspace::file_tree::{self, TreeAction};
use crate::workspace::WindowKind;

/// The home grid is `GRID` x `GRID` tiles per page.
const GRID: usize = 3;
pub const PAGE_SIZE: u32 = (GRID * GRID) as u32;
pub const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
const CARD_GAP: f32 = 12.0;
const CARD_PAD: f32 = 12.0;
const ROW_GAP: f32 = 4.0;
const SIDEBAR_DEFAULT: f32 = 220.0;
const SIDEBAR_MIN: f32 = 160.0;

#[derive(Default)]
pub struct HomeState {
    pub workspaces: Vec<Workspace>,
    /// `None` is "All Workspaces".
    pub scope: Option<WorkspaceId>,
    pub search: String,
    pub search_changed_at: Option<Instant>,
    /// Focus the top-bar search input on the next frame (set by `Action::SearchSessions`).
    pub focus_search: bool,
    /// Zero-based.
    pub page: u32,
    pub cards: Vec<SessionCard>,
    pub total: u64,
    /// Bumped per query; stale results are dropped.
    pub generation: u64,
    /// Each provider's preflight; a provider with no entry (and not pending) counts as available.
    pub preflight: HashMap<ProviderId, Result<(), ProviderError>>,
    /// Providers whose startup preflight still runs in the background.
    pub pending: std::collections::HashSet<ProviderId>,
    /// The provider chosen in the top bar for new sessions; memory only.
    pub provider_pick: Option<ProviderId>,
    /// Provider of the latest Xade session, the default for new ones.
    pub last_provider: Option<ProviderId>,
    /// `None` lists every origin.
    pub origin: Option<SessionOrigin>,
    pub importing: bool,
}

/// Room the view toggle and right-hand cluster (buttons, quota meters) take; the top-bar test
/// fails if they outgrow it.
const TOP_BAR_RESERVED: f32 = 214.0 + 180.0;

/// The search field shrinks with the space left of `TOP_BAR_RESERVED`.
fn search_width(available: f32) -> f32 {
    (available - TOP_BAR_RESERVED).clamp(160.0, 320.0)
}

/// The Home / Workspace toggle, boxed and centered in the top bar so the two read as one control.
fn view_toggle(app: &mut App, ui: &mut egui::Ui, area: egui::Rect) {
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
                .selectable_label(app.view == View::Home, icons::with(icons::HOME, "Home"))
                .on_hover_text(format!(
                    "Home / Workspace ({})",
                    keymap::shortcut_text(Action::ToggleView)
                ))
                .clicked();
            let to_ws = ui
                .selectable_label(
                    app.view == View::Workspace,
                    icons::with(icons::WORKSPACE, "Workspace"),
                )
                .clicked();
            if to_home {
                app.view = View::Home;
                app.refresh_cards();
            } else if to_ws && !app.open_windows.is_empty() {
                app.view = View::Workspace;
            }
        })
        .response
        .rect
        .width();
    ui.data_mut(|d| d.insert_temp(id, used));
}

pub fn top_bar(app: &mut App, ui: &mut egui::Ui) {
    let frame = egui::Frame::new()
        .fill(theme::bg_app())
        .stroke(egui::Stroke::new(1.0, theme::border()))
        .inner_margin(egui::Margin::symmetric(12, 8));
    egui::Panel::top("top_bar").frame(frame).show(ui, |ui| {
        let area = ui.max_rect();
        view_toggle(app, ui, area);
        ui.horizontal(|ui| {
            app_menu(app, ui);
            scope_dropdown(app, ui);
            session_controls(app, ui);
            let resp = ui
                .add(
                    egui::TextEdit::singleline(&mut app.home.search)
                        .hint_text("Fuzzy search sessions")
                        .desired_width(search_width(ui.available_width())),
                )
                .on_hover_text(format!(
                    "Fuzzy search sessions ({})",
                    keymap::shortcut_text(Action::SearchSessions)
                ));
            if std::mem::take(&mut app.home.focus_search) {
                resp.request_focus();
            }
            if resp.changed() {
                app.home.search_changed_at = Some(Instant::now());
            }
            let left_end = ui.min_rect().right();
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                settings_button(app, ui);
                if ui
                    .button(icons::SHORTCUTS)
                    .on_hover_text(format!(
                        "Keyboard shortcuts ({})",
                        keymap::shortcut_text(Action::Shortcuts)
                    ))
                    .clicked()
                {
                    app.keymaps_open = true;
                }
                let can_tile = app.view == View::Workspace && !app.open_windows.is_empty();
                if ui
                    .add_enabled(
                        can_tile,
                        egui::Button::new(icons::with(icons::TILE, "Tile")),
                    )
                    .on_hover_text(format!(
                        "Re-tile windows into a grid ({})",
                        keymap::shortcut_text(Action::Retile)
                    ))
                    .clicked()
                {
                    app.tiling.retile();
                }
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
fn settings_button(app: &mut App, ui: &mut egui::Ui) {
    let gear = ui.button(icons::SETTINGS).on_hover_text(format!(
        "Settings ({}). Right-click to restore the defaults.",
        keymap::shortcut_text(Action::OpenSettings)
    ));
    if gear.clicked() {
        app.open_settings();
    }
    gear.context_menu(|ui| {
        if ui
            .button("Restore default settings")
            .on_hover_text("The current file is kept as settings.json.bak")
            .clicked()
        {
            app.restore_default_settings();
            ui.close();
        }
    });
}

fn scope_dropdown(app: &mut App, ui: &mut egui::Ui) {
    let current = app
        .home
        .scope
        .map(|id| app.workspace_name(id))
        .unwrap_or_else(|| "All Workspaces".into());
    let mut picked = None;
    egui::ComboBox::from_id_salt("scope")
        .selected_text(current)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(app.home.scope.is_none(), "All Workspaces")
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

fn set_scope(app: &mut App, scope: Option<WorkspaceId>) {
    if app.home.scope != scope {
        app.home.scope = scope;
        app.home.page = 0;
        app.refresh_cards();
    }
}

/// Open session, New Session and (when 2+ providers are available) the provider picker, grouped
/// in one container on the left of the top bar.
fn session_controls(app: &mut App, ui: &mut egui::Ui) {
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, theme::border_strong()))
        .inner_margin(egui::Margin::symmetric(4, 2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                if ui
                    .button(icons::OPEN_SESSION)
                    .on_hover_text(format!(
                        "Open session ({})",
                        keymap::shortcut_text(Action::OpenPicker)
                    ))
                    .clicked()
                {
                    app.run_action(Action::OpenPicker);
                }
                let enabled = app.home.scope.is_some() && app.new_provider().is_some();
                let new = ui
                    .add_enabled(
                        enabled,
                        header::primary_button(icons::with(icons::NEW_SESSION, "New Session")),
                    )
                    .on_disabled_hover_text("Select a workspace in the sidebar first")
                    .on_hover_text(format!(
                        "New session ({})",
                        keymap::shortcut_text(Action::NewSession)
                    ));
                if new.clicked() {
                    app.new_session();
                }
                let disabled_tip = if app.home.scope.is_none() {
                    "Select a workspace in the sidebar first"
                } else {
                    "No provider is available"
                };
                let multi_btn = ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(icons::with(icons::MULTI, "Multi")),
                    )
                    .on_disabled_hover_text(disabled_tip)
                    .on_hover_text(format!(
                        "New multi-session ({})",
                        keymap::shortcut_text(Action::NewMultiSession)
                    ));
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

const PROVIDER_ICON_SIZE: f32 = 14.0;

/// Picks the provider of new sessions; hidden unless two or more providers are available
/// (including the Local setup entry when Local is not ready yet).
fn provider_dropdown(app: &mut App, ui: &mut egui::Ui) {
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
    if let Some(icon) = provider_icon(ui.ctx(), current) {
        ui.add(icon);
    }
    egui::ComboBox::from_id_salt("provider")
        .selected_text(app.provider_name(current))
        .show_ui(ui, |ui| {
            for id in ids {
                let name = app.provider_name(id);
                let row = match provider_icon(ui.ctx(), id) {
                    Some(icon) => egui::Button::selectable(id == current, (icon, name)),
                    None => egui::Button::selectable(id == current, name),
                };
                if ui.add(row).clicked() {
                    picked = Some(id);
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
                }
            }
        });
    if picked.is_some() {
        app.home.provider_pick = picked;
    }
    if open_local {
        app.open_local_models_modal();
    }
}

/// Label colour of a provider on cards; only Claude has a theme colour of its own.
fn provider_color(id: ProviderId) -> egui::Color32 {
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

/// A provider's glyph is its symbol and one pair of bars per model group; with several groups the
/// pairs are narrower so the glyph stays small. Gaps: symbol to bars, between pairs, after it.
const QUOTA_SYMBOL: f32 = 16.0;
const QUOTA_PAIR_GAP: f32 = 4.0;
const QUOTA_SLOT_GAP: f32 = 8.0;

fn quota_pair_width(pairs: usize) -> f32 {
    if pairs <= 1 {
        48.0
    } else {
        28.0
    }
}

/// The glyph's own width for `groups` model groups (an empty one still draws a pair).
fn quota_glyph_width(groups: usize) -> f32 {
    let n = groups.max(1);
    QUOTA_SYMBOL + 8.0 + n as f32 * quota_pair_width(n) + (n - 1) as f32 * QUOTA_PAIR_GAP
}

/// The glyph plus the gap after it.
fn quota_slot_width(groups: usize) -> f32 {
    quota_glyph_width(groups) + QUOTA_SLOT_GAP
}

/// How many glyphs, in order, fit in `room` once the centered toggle has its space.
fn quota_groups_that_fit(room: f32, toggle: f32, widths: &[f32]) -> usize {
    let mut free = room - toggle - 24.0;
    let mut n = 0;
    for w in widths {
        if free < *w {
            break;
        }
        free -= w;
        n += 1;
    }
    n
}

/// Everything known about one provider's quota: the windows its events reported (one unnamed
/// group) and the named groups it answered on request.
fn quota_groups(app: &App, provider: ProviderId) -> Vec<QuotaGroup> {
    let mut out = Vec::new();
    let events: Vec<QuotaWindow> = app
        .quota
        .iter()
        .filter(|(p, _)| *p == provider)
        .map(|(_, w)| w.clone())
        .collect();
    if !events.is_empty() {
        out.push(QuotaGroup {
            name: String::new(),
            windows: events,
        });
    }
    out.extend(
        app.provider_quota
            .get(&provider)
            .cloned()
            .unwrap_or_default(),
    );
    out
}

/// External web dashboard for providers whose CLI does not report quota windows.
fn quota_url(provider: ProviderId) -> Option<&'static str> {
    match provider {
        ProviderId::OpenCode => Some("https://opencode.ai/console"),
        ProviderId::Claude
        | ProviderId::Antigravity
        | ProviderId::Codex
        | ProviderId::Grok
        | ProviderId::Copilot
        | ProviderId::Local => None,
    }
}

/// A provider's quota as a glyph: its symbol, then per model group a 5 px bar for the session
/// window over a hairline for the weekly one; the numbers are in the tooltip, in the same order.
/// For providers that only show quota on a web dashboard (OpenCode), the bars stay for visual
/// consistency with an external-link label over them, and clicking opens the dashboard.
fn quota_group(ui: &mut egui::Ui, provider: ProviderId, name: &str, groups: &[QuotaGroup]) {
    let now = OffsetDateTime::now_utc();
    let height = ui.available_height();
    let url = groups.is_empty().then(|| quota_url(provider)).flatten();
    let sense = if url.is_some() {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, mut resp) =
        ui.allocate_exact_size(egui::vec2(quota_glyph_width(groups.len()), height), sense);
    if url.is_some() {
        resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
    let painter = ui.painter();
    let mid = rect.center().y;
    if let Some(tex) = crate::chat::conversation::company_symbol(ui.ctx(), provider) {
        let r = egui::Rect::from_center_size(
            egui::pos2(rect.left() + QUOTA_SYMBOL / 2.0, mid),
            egui::vec2(QUOTA_SYMBOL, QUOTA_SYMBOL),
        );
        painter.image(
            tex.id(),
            r,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            crate::chat::conversation::company_symbol_tint(provider),
        );
    }
    let pairs = groups.len().max(1);
    let width = quota_pair_width(pairs);
    let bars_left = rect.left() + QUOTA_SYMBOL + 8.0;
    for i in 0..pairs {
        let left = bars_left + i as f32 * (width + QUOTA_PAIR_GAP);
        let bar = |y: f32, h: f32, kind: QuotaKind| {
            let fraction = groups
                .get(i)
                .and_then(|g| g.windows.iter().find(|q| q.kind == kind))
                .map_or(0.0, |q| (quota_pct(q, now) / 100.0).clamp(0.0, 1.0));
            let track =
                egui::Rect::from_min_size(egui::pos2(left, y - h / 2.0), egui::vec2(width, h));
            painter.rect_filled(track, 0.0, theme::border());
            let mut fill = track;
            fill.set_width(track.width() * fraction);
            painter.rect_filled(fill, 0.0, theme::usage_color(fraction));
        };
        bar(mid - 4.0, 5.0, QuotaKind::FiveHour);
        bar(mid + 3.0, 2.0, QuotaKind::SevenDay);
    }
    if let Some(url) = url {
        let color = if resp.hovered() {
            theme::accent()
        } else {
            theme::text_muted()
        };
        painter.text(
            egui::pos2(bars_left + width / 2.0, mid - 1.0),
            egui::Align2::CENTER_CENTER,
            format!("web {}", icons::EXTERNAL_LINK),
            egui::FontId::proportional(10.0),
            color,
        );
        if resp.clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(url));
        }
    }
    resp.on_hover_ui(|ui| {
        ui.label(RichText::new(name).strong());
        if groups.is_empty() {
            if let Some(url) = url {
                ui.label("Usage quota is not reported by the CLI.");
                let host = url.strip_prefix("https://").unwrap_or(url);
                ui.label(
                    RichText::new(format!("Click to open {host} {}", icons::EXTERNAL_LINK))
                        .color(theme::accent()),
                );
            } else {
                ui.label("No usage data yet.");
            }
        }
        for g in groups {
            if !g.name.is_empty() {
                ui.label(RichText::new(&g.name).color(theme::text_muted()));
            }
            for kind in [QuotaKind::FiveHour, QuotaKind::SevenDay] {
                let label = match kind {
                    QuotaKind::FiveHour => "5h session",
                    QuotaKind::SevenDay => "Weekly",
                };
                ui.label(match g.windows.iter().find(|q| q.kind == kind) {
                    Some(q) => {
                        let used = format!("{label}: {:.0}% used", quota_pct(q, now));
                        match reset_text(q, now) {
                            Some(r) => format!("{used} \u{b7} {}", r.to_lowercase()),
                            None => used,
                        }
                    }
                    None => format!("{label}: no data"),
                });
            }
        }
    });
}

/// A window whose reset time has passed holds no usage any more.
fn quota_pct(q: &QuotaWindow, now: OffsetDateTime) -> f32 {
    if q.resets_at.is_some_and(|at| at <= now) {
        0.0
    } else {
        q.utilization_pct
    }
}

/// Nothing once the window has ended: no session has started a new one, so there is no reset to
/// count down to.
fn reset_text(q: &QuotaWindow, now: OffsetDateTime) -> Option<String> {
    let at = q.resets_at.filter(|at| *at > now)?;
    Some(format!(
        "Resets in {}",
        duration_text((at - now).whole_seconds())
    ))
}

fn duration_text(secs: i64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    match (d, h) {
        (0, 0) => format!("{m}m"),
        (0, _) => format!("{h}h {m}m"),
        _ => format!("{d}d {h}h"),
    }
}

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
fn collapse_tree_button(app: &mut App, ui: &mut egui::Ui) {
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
fn focused_file(app: &App) -> Option<PathBuf> {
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
fn sidebar_toggle(app: &mut App, ui: &mut egui::Ui, arrow: &str, tip: &str) {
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
fn refresh_button(app: &mut App, ui: &mut egui::Ui) {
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
fn app_menu(app: &mut App, ui: &mut egui::Ui) {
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
fn action_item(app: &mut App, ui: &mut egui::Ui, label: &str, action: Action) {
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
    crate::windows::header::badge(ui, origin_label(origin), color);
}

fn origin_filter(app: &mut App, ui: &mut egui::Ui) {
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

fn heading(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).small().color(theme::text_muted()));
}

pub fn grid(app: &mut App, ui: &mut egui::Ui) {
    // Only once every startup check has reported and no provider is usable: using a single
    // provider is valid, and the Status modal lists the rest. One banner per installed provider
    // that failed, each with its own Retry; if none is installed, a single provider-neutral note.
    let none_usable = !app.any_available() && app.home.pending.is_empty();
    let failing: Vec<_> = if none_usable {
        app.visible_providers()
            .into_iter()
            .filter_map(|id| Some((id, app.unavailable_text(id)?)))
            .collect()
    } else {
        vec![]
    };
    if none_usable && failing.is_empty() {
        egui::Frame::new()
            .fill(theme::bg_raised())
            .stroke(egui::Stroke::new(1.0, theme::danger()))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.label(
                    RichText::new(
                        "No coding agent CLI is installed. Set up any supported CLI to get started.",
                    )
                    .color(theme::danger()),
                );
                if ui.button(icons::with(icons::RETRY, "Retry")).clicked() {
                    app.recheck_providers();
                }
            });
        ui.add_space(12.0);
    }
    for (id, text) in failing {
        egui::Frame::new()
            .fill(theme::bg_raised())
            .stroke(egui::Stroke::new(1.0, theme::danger()))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.label(RichText::new(text).color(theme::danger()));
                if ui.button(icons::with(icons::RETRY, "Retry")).clicked() {
                    app.retry_preflight(id);
                }
            });
        ui.add_space(12.0);
    }
    if none_usable {
        if ui
            .button(icons::with(icons::GUIDE, "Setup guide"))
            .clicked()
        {
            app.open_guide();
        }
        ui.add_space(12.0);
    }
    origin_filter(app, ui);
    let pages = app.home.total.div_ceil(u64::from(PAGE_SIZE)).max(1);
    egui::Panel::bottom("pager")
        .frame(egui::Frame::new())
        .show_separator_line(false)
        .show(ui, |ui| {
            // Centered by the width the row took last frame, since a row cannot be centered blind.
            let width_id = egui::Id::unique("pager_width");
            let width = ui.data(|d| d.get_temp::<f32>(width_id)).unwrap_or(0.0);
            ui.horizontal(|ui| {
                ui.add_space(((ui.available_width() - width) / 2.0).max(0.0));
                let start = ui.cursor().left();
                let page = app.home.page;
                let mut next_page = None;
                if ui
                    .add_enabled(
                        page > 0,
                        egui::Button::new(icons::with(icons::PREV, "Prev")),
                    )
                    .clicked()
                {
                    next_page = Some(page.saturating_sub(1));
                }
                ui.label(
                    RichText::new(format!("Page {} of {}", page + 1, pages))
                        .color(theme::text_muted()),
                );
                if ui
                    .add_enabled(
                        u64::from(page) + 1 < pages,
                        egui::Button::new(icons::with(icons::NEXT, "Next")),
                    )
                    .clicked()
                {
                    next_page = Some(page + 1);
                }
                if let Some(p) = next_page {
                    app.home.page = p;
                    app.refresh_cards();
                }
                // The cursor sits one item gap past the last widget.
                let used = ui.cursor().left() - start - ui.spacing().item_spacing.x;
                ui.data_mut(|d| d.insert_temp(width_id, used));
            });
        });
    ui.add_space(CARD_GAP);
    let area = ui.available_rect_before_wrap();
    let mut open: Option<SessionCard> = None;
    let mut delete: Option<SessionCard> = None;
    if app.home.cards.is_empty() {
        let msg = if !app.home.search.trim().is_empty() {
            "No sessions match your search."
        } else if !app.home.workspaces.iter().any(|w| w.is_open) {
            "Add a directory to get started."
        } else {
            "No sessions yet. Select a workspace and start a new session."
        };
        ui.scope_builder(egui::UiBuilder::new().max_rect(area), |ui| {
            ui.label(RichText::new(msg).color(theme::text_muted()));
        });
    }
    for (card, rect) in app.home.cards.iter().zip(tile_rects(area)) {
        let mut excerpt = None;
        match card_ui(app, ui, card, rect, &mut excerpt) {
            Some(CardClick::Open) => open = Some(card.clone()),
            Some(CardClick::Delete) => delete = Some(card.clone()),
            None => {}
        }
        if let Some(r) = excerpt {
            card_excerpt(ui, &mut app.md_cache, card, r);
        }
    }
    if let Some(card) = delete {
        app.request_delete(&card);
    }
    if let Some(card) = open {
        // Cmd+click keeps Home and just adds the window.
        if ui.input(|i| i.modifiers.command) {
            app.request_open(&card, true);
        } else {
            app.request_open(&card, false);
        }
    }
}

/// The 3x3 tile rects (row-major) that exactly fill `area` with `CARD_GAP` between them.
fn tile_rects(area: egui::Rect) -> impl Iterator<Item = egui::Rect> {
    let n = GRID as f32;
    let w = ((area.width() - CARD_GAP * (n - 1.0)) / n).max(0.0);
    let h = ((area.height() - CARD_GAP * (n - 1.0)) / n).max(0.0);
    (0..GRID * GRID).map(move |i| {
        let (col, row) = ((i % GRID) as f32, (i / GRID) as f32);
        let min = area.min + egui::vec2(col * (w + CARD_GAP), row * (h + CARD_GAP));
        egui::Rect::from_min_size(min, egui::vec2(w, h))
    })
}

/// Wrapped text of at most `max_rows` rows, ellipsized, never wider than `width`.
fn clipped_text(
    painter: &egui::Painter,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    width: f32,
    max_rows: usize,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple(text.to_owned(), font, color, width);
    job.wrap.max_rows = max_rows;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    painter.layout_job(job)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardClick {
    Open,
    Delete,
}

/// Side of the trash button in a card's bottom-right corner.
const TRASH_SIZE: f32 = 22.0;
/// Side of each CLI icon in a card's top-right corner, and gap between icons.
const CLI_ICON_SIZE: f32 = 16.0;
const CLI_ICON_GAP: f32 = 4.0;

/// Unique CLI providers in use by `card`, in roster order for multi-sessions.
fn card_cli_providers(card: &SessionCard) -> Vec<ProviderId> {
    if card.multi_id().is_some() && !card.members.is_empty() {
        let mut out = Vec::new();
        for m in &card.members {
            if !out.contains(&m.provider_id) {
                out.push(m.provider_id);
            }
        }
        out
    } else {
        vec![card.provider_id]
    }
}

/// The text a card previews.
fn excerpt_of(card: &SessionCard) -> &str {
    card.excerpt.as_deref().unwrap_or(&card.preview_snippet)
}

/// Draws one card inside `rect`, clipped to it; returns what was clicked. The room left for the
/// excerpt goes to `excerpt`, for `card_excerpt` to fill: drawing it needs the app's markdown
/// cache, which the shared `&App` here keeps out of reach.
fn card_ui(
    app: &App,
    ui: &mut egui::Ui,
    card: &SessionCard,
    rect: egui::Rect,
    excerpt: &mut Option<egui::Rect>,
) -> Option<CardClick> {
    let card_uuid = card.target.uuid();
    let resp = ui
        .interact(
            rect,
            ui.make_persistent_id(("card", card_uuid)),
            egui::Sense::click(),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if resp.hovered() {
        theme::bg_hover()
    } else {
        theme::bg_raised()
    };
    ui.painter().rect(
        rect,
        0,
        fill,
        egui::Stroke::new(1.0, theme::border()),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(CARD_PAD);
    let open = || resp.clicked().then_some(CardClick::Open);
    if inner.width() <= 0.0 || inner.height() <= 0.0 {
        return open();
    }
    let running = app.running_for(card);
    if let Some(r) = running {
        let dot = egui::Rect::from_center_size(
            egui::pos2(
                rect.right() - CARD_PAD / 2.0 - 1.0,
                rect.top() + CARD_PAD / 2.0 + 1.0,
            ),
            egui::Vec2::splat(CARD_PAD),
        );
        ui.interact(
            dot,
            ui.make_persistent_id(("run_dot", card_uuid)),
            egui::Sense::hover(),
        )
        .on_hover_text(running::tooltip(r));
        running::paint_dot(ui, dot.center(), 4.0, r.state);
    }
    let status = match card.target {
        xade_store::CardTarget::Session(id) => app
            .sessions
            .get(&id)
            .map_or(SessionStatus::Closed, |vm| vm.status.clone()),
        xade_store::CardTarget::Multi(mid) => app
            .multi_sessions
            .get(&mid)
            .map_or(SessionStatus::Closed, |vm| {
                vm.aggregate_status(&app.sessions)
            }),
    };
    let title = if card.title.is_empty() {
        if card.multi_id().is_some() {
            "New Multi-Session"
        } else {
            "New session"
        }
    } else {
        &card.title
    };
    let painter = ui.painter().with_clip_rect(inner);
    let small = egui::TextStyle::Small.resolve(ui.style());
    let line_h = painter
        .layout_no_wrap("Ag".into(), small.clone(), theme::text_muted())
        .size()
        .y;

    // Top-down: title (+ top-right CLI icons), badge row, excerpt; time/status pinned to bottom.
    let cli_providers = card_cli_providers(card);
    let icons_w = if cli_providers.is_empty() {
        0.0
    } else {
        cli_providers.len() as f32 * CLI_ICON_SIZE
            + cli_providers.len().saturating_sub(1) as f32 * CLI_ICON_GAP
            + 6.0
    };
    let title_w = (inner.width() - icons_w).max(20.0);
    let title = clipped_text(
        &painter,
        title,
        egui::TextStyle::Body.resolve(ui.style()),
        ui.visuals().strong_text_color(),
        title_w,
        2,
    );
    let mut y = inner.top();
    painter.galley(egui::pos2(inner.left(), y), title.clone(), theme::text());
    let mut icon_right = inner.right();
    for &pid in cli_providers.iter().rev() {
        let icon_rect = egui::Rect::from_min_size(
            egui::pos2(icon_right - CLI_ICON_SIZE, inner.top()),
            egui::vec2(CLI_ICON_SIZE, CLI_ICON_SIZE),
        );
        if let Some(tex) = crate::chat::conversation::cli_symbol(ui.ctx(), pid) {
            egui::Image::new(&tex)
                .tint(crate::chat::conversation::symbol_tint(pid))
                .paint_at(ui, icon_rect);
        }
        icon_right -= CLI_ICON_SIZE + CLI_ICON_GAP;
    }
    y += title.size().y.max(CLI_ICON_SIZE) + ROW_GAP;

    let badge_h = line_h + 4.0;
    // Only Xade-origin sessions can be deleted; the button sits in the bottom-right corner.
    let can_delete = card.origin == SessionOrigin::Xade;
    let trash_w = if can_delete { TRASH_SIZE + 4.0 } else { 0.0 };
    let bottom = egui::Rect::from_min_max(
        egui::pos2(inner.left(), (inner.bottom() - line_h).max(inner.top())),
        egui::pos2((inner.right() - trash_w).max(inner.left()), inner.bottom()),
    );
    let badges = egui::Rect::from_min_size(
        egui::pos2(inner.left(), y),
        egui::vec2(inner.width(), badge_h),
    );
    y += badge_h + ROW_GAP;
    let rows = ((bottom.top() - ROW_GAP - y) / line_h).floor();
    if rows >= 1.0 && !excerpt_of(card).trim().is_empty() {
        *excerpt = Some(egui::Rect::from_min_size(
            egui::pos2(inner.left(), y),
            egui::vec2(inner.width(), rows * line_h),
        ));
    }

    let row = |ui: &mut egui::Ui, r: egui::Rect, content: &mut dyn FnMut(&mut egui::Ui)| {
        if r.top() >= inner.bottom() {
            return;
        }
        ui.scope_builder(
            egui::UiBuilder::new()
                .max_rect(r)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.shrink_clip_rect(inner);
                ui.style_mut().interaction.selectable_labels = false;
                content(ui);
            },
        );
    };
    row(ui, badges, &mut |ui| {
        if card.multi_id().is_some() {
            egui::Frame::new()
                .fill(theme::bg_app())
                .stroke(egui::Stroke::new(1.0, theme::accent()))
                .corner_radius(crate::windows::header::BADGE_RADIUS)
                .inner_margin(egui::Margin::symmetric(5, 1))
                .show(ui, |ui| {
                    ui.label(RichText::new("Multi").small().color(theme::accent()));
                });
            if let Some(team) = card.team_id.and_then(|id| app.saved_team(id)) {
                let mut label: String = team.name.chars().take(18).collect();
                if label.len() < team.name.len() {
                    label.push('\u{2026}');
                }
                crate::windows::header::badge(ui, &label, theme::accent());
            }
            ui.label(
                RichText::new(app.workspace_name(card.workspace_id))
                    .small()
                    .color(theme::text_muted()),
            );
            let handles = card
                .members
                .iter()
                .map(|m| format!("#{}", m.handle))
                .collect::<Vec<_>>()
                .join(" \u{00B7} ");
            if !handles.is_empty() {
                ui.add(
                    egui::Label::new(RichText::new(handles).small().color(theme::text()))
                        .truncate(),
                );
            }
        } else {
            origin_badge(ui, card.origin);
            ui.label(
                RichText::new(app.provider_name(card.provider_id))
                    .small()
                    .color(provider_color(card.provider_id)),
            );
            ui.add(
                egui::Label::new(
                    RichText::new(app.workspace_name(card.workspace_id))
                        .small()
                        .color(theme::text_muted()),
                )
                .truncate(),
            );
        }
    });
    row(ui, bottom, &mut |ui| {
        ui.label(
            RichText::new(relative_time(card.updated_at))
                .small()
                .color(theme::text_muted()),
        );
        if running.is_none() && card.multi_id().is_none() {
            ui.label(running::cache_text(card.updated_at));
        }
        let (text, color) = status_badge(&status);
        ui.label(RichText::new(text).small().color(color));
    });
    if can_delete {
        let trash = egui::Rect::from_min_size(
            egui::pos2(
                inner.right() - TRASH_SIZE,
                inner.bottom() - TRASH_SIZE + 4.0,
            ),
            egui::Vec2::splat(TRASH_SIZE),
        );
        // Added after the card so it takes the click before the tile's open handler.
        let tr = ui.interact(
            trash,
            ui.make_persistent_id(("trash", card_uuid)),
            egui::Sense::click(),
        );
        let (color, tip) = match running {
            Some(r) => (
                theme::text_muted().gamma_multiply(0.4),
                format!("Running in {} \u{2014} close it there first", r.location),
            ),
            None if tr.hovered() => (theme::danger(), "Delete forever".to_string()),
            None => (theme::text_muted(), "Delete forever".to_string()),
        };
        ui.painter().text(
            trash.center(),
            egui::Align2::CENTER_CENTER,
            icons::TRASH,
            egui::FontId::proportional(14.0),
            color,
        );
        let tr = tr.on_hover_text(tip);
        if tr.clicked() {
            return running.is_none().then_some(CardClick::Delete);
        }
    }
    open()
}

/// Draws a card's markdown preview inside `r`.
fn card_excerpt(ui: &mut egui::Ui, cache: &mut CommonMarkCache, card: &SessionCard, r: egui::Rect) {
    // Disabled, so the preview never takes a click or hover from the card; the text is put back
    // to full opacity.
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        ui.shrink_clip_rect(r);
        ui.disable();
        ui.set_opacity(1.0);
        ui.style_mut().override_text_style = Some(egui::TextStyle::Small);
        ui.visuals_mut().override_text_color = Some(theme::text_muted());
        markdown(ui, cache, ("card_md", card.target.uuid()), excerpt_of(card));
    });
}

fn status_badge(s: &SessionStatus) -> (&'static str, egui::Color32) {
    match s {
        SessionStatus::Closed => ("Closed", theme::text_muted()),
        SessionStatus::Starting => ("Starting", theme::text_muted()),
        SessionStatus::Idle => ("Idle", theme::ok()),
        SessionStatus::Streaming => ("Streaming", theme::accent()),
        SessionStatus::NeedsApproval => ("Needs approval", theme::warn()),
        SessionStatus::Error(_) => ("Error", theme::danger()),
    }
}

pub fn relative_time(t: OffsetDateTime) -> String {
    let secs = (OffsetDateTime::now_utc() - t).whole_seconds().max(0);
    match secs {
        0..=59 => "just now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::app::StubProvider;

    fn window(pct: f32, resets_in_secs: Option<i64>, now: OffsetDateTime) -> QuotaWindow {
        QuotaWindow {
            kind: QuotaKind::FiveHour,
            utilization_pct: pct,
            resets_at: resets_in_secs.map(|s| now + time::Duration::seconds(s)),
        }
    }

    #[test]
    fn past_reset_shows_zero_and_no_reset_text() {
        let now = OffsetDateTime::now_utc();
        let past = window(80.0, Some(-60), now);
        assert_eq!(quota_pct(&past, now), 0.0);
        assert_eq!(reset_text(&past, now), None);
        let future = window(80.0, Some(5400), now);
        assert_eq!(quota_pct(&future, now), 80.0);
        assert_eq!(
            reset_text(&future, now).as_deref(),
            Some("Resets in 1h 30m")
        );
        assert_eq!(reset_text(&window(10.0, None, now), now), None);
    }

    #[test]
    fn quota_groups_give_way_to_the_toggle_and_cap_at_the_providers() {
        let one = quota_slot_width(1);
        assert_eq!(quota_groups_that_fit(200.0, 190.0, &[one, one]), 0);
        assert_eq!(
            quota_groups_that_fit(190.0 + 24.0 + one, 190.0, &[one, one]),
            1
        );
        assert_eq!(quota_groups_that_fit(2000.0, 190.0, &[one, one]), 2);
        assert_eq!(quota_groups_that_fit(2000.0, 190.0, &[]), 0);
        // Wider glyphs (several model groups) take their own room.
        let two = quota_slot_width(2);
        assert!(two > one && two < 2.0 * one);
        assert_eq!(
            quota_groups_that_fit(190.0 + 24.0 + two, 190.0, &[two, one]),
            1
        );
    }

    #[test]
    fn a_providers_quota_joins_its_events_and_its_answered_groups() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let now = OffsetDateTime::now_utc();
        app.quota = vec![(ProviderId::Claude, window(10.0, None, now))];
        let group = QuotaGroup {
            name: "Gemini".into(),
            windows: vec![window(30.0, None, now)],
        };
        app.on_msg(crate::app::UiMsg::ProviderQuota(
            ProviderId::Antigravity,
            Ok(vec![group.clone()]),
        ));
        assert_eq!(quota_groups(&app, ProviderId::Claude).len(), 1);
        assert_eq!(quota_groups(&app, ProviderId::Claude)[0].name, "");
        assert_eq!(quota_groups(&app, ProviderId::Antigravity), vec![group]);
        // A failed ask keeps what was shown.
        app.on_msg(crate::app::UiMsg::ProviderQuota(
            ProviderId::Antigravity,
            Err(xade_core::ProviderError::NotLoggedIn),
        ));
        assert_eq!(quota_groups(&app, ProviderId::Antigravity).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `(text rects, frame rects)` the top bar draws at window width `width`.
    fn top_bar_rects(width: f32, two: bool) -> (Vec<egui::Rect>, Vec<egui::Rect>) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-ui-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        if two {
            app.providers
                .push(std::sync::Arc::new(StubProvider::antigravity()));
        }
        let now = OffsetDateTime::now_utc();
        app.quota = vec![
            (ProviderId::Claude, window(80.0, Some(5400), now)),
            (
                ProviderId::Claude,
                QuotaWindow {
                    kind: QuotaKind::SevenDay,
                    ..window(20.0, Some(90_000), now)
                },
            ),
        ];
        if two {
            // Two model groups: the widest glyph the top bar draws.
            let group = |name: &str| QuotaGroup {
                name: name.into(),
                windows: vec![window(30.0, Some(5400), now)],
            };
            app.provider_quota.insert(
                ProviderId::Antigravity,
                vec![group("Gemini Models"), group("Claude and GPT models")],
            );
        }
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(width, 760.0),
            )),
            ..Default::default()
        };
        // The second pass settles sizes that depend on the first.
        ctx.run_ui(input(), |ui| top_bar(&mut app, ui))
            .textures_delta
            .clear();
        let mut out = ctx.run_ui(input(), |ui| top_bar(&mut app, ui));
        out.textures_delta.clear();
        let _ = std::fs::remove_dir_all(&dir);
        let (mut texts, mut frames) = (Vec::new(), Vec::new());
        fn collect(
            shape: &egui::Shape,
            width: f32,
            t: &mut Vec<egui::Rect>,
            f: &mut Vec<egui::Rect>,
        ) {
            match shape {
                egui::Shape::Text(s) => t.push(s.galley.rect.translate(s.pos.to_vec2())),
                // The bar's own background spans the window; widget frames never do.
                egui::Shape::Rect(r) if r.rect.width() < width * 0.9 => f.push(r.rect),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, width, t, f)),
                _ => {}
            }
        }
        for c in &out.shapes {
            collect(&c.shape, width, &mut texts, &mut frames);
        }
        (texts, frames)
    }

    fn assert_no_overlaps(width: f32, two: bool) {
        let (texts, frames) = top_bar_rects(width, two);
        assert!(texts.len() > 8, "top bar drew {} texts", texts.len());
        for (i, a) in texts.iter().enumerate() {
            assert!(a.max.x <= width, "text {a:?} leaves the window at {width}");
            for b in &texts[i + 1..] {
                let o = a.intersect(*b);
                assert!(
                    o.width() < 0.5 || o.height() < 0.5,
                    "text overlap {a:?} / {b:?} at width {width}"
                );
            }
        }
        // Frames may nest (a bar inside its track) but never partly cover one another.
        for (i, a) in frames.iter().enumerate() {
            for b in &frames[i + 1..] {
                let o = a.intersect(*b);
                let nested = a.contains_rect(*b) || b.contains_rect(*a);
                assert!(
                    nested || o.width() < 0.5 || o.height() < 0.5,
                    "frame overlap {a:?} / {b:?} at width {width}"
                );
            }
        }
    }

    #[test]
    fn top_bar_has_no_overlaps_from_min_window_width_up() {
        for width in [crate::MIN_WINDOW_SIZE[0], 1400.0, 1600.0, 2000.0, 3000.0] {
            assert_no_overlaps(width, false);
            assert_no_overlaps(width, true);
        }
    }

    #[test]
    fn opencode_quota_glyph_links_to_console_and_opens_on_click() {
        assert_eq!(
            quota_url(ProviderId::OpenCode),
            Some("https://opencode.ai/console")
        );
        assert_eq!(quota_url(ProviderId::Claude), None);

        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let draw = |input: egui::RawInput| {
            let mut out = ctx.run_ui(input, |ui| {
                ui.set_height(24.0);
                quota_group(ui, ProviderId::OpenCode, "OpenCode", &[]);
            });
            out.textures_delta.clear();
            out
        };
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(200.0, 40.0));
        // Settle layout, then click the middle of the glyph.
        draw(egui::RawInput {
            screen_rect: Some(screen),
            ..Default::default()
        });
        let click = egui::pos2(30.0, 12.0);
        let press = |pressed: bool| egui::Event::PointerButton {
            pos: click,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(click), press(true)],
            ..Default::default()
        });
        let out = draw(egui::RawInput {
            screen_rect: Some(screen),
            events: vec![egui::Event::PointerMoved(click), press(false)],
            ..Default::default()
        });
        let opened = out.platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::OpenUrl(u) => Some(u.url.as_str()),
            _ => None,
        });
        assert_eq!(opened, Some("https://opencode.ai/console"));
    }

    #[test]
    fn session_controls_group_open_new_and_provider_on_the_left() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, true);
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 760.0),
            )),
            ..Default::default()
        };
        ctx.run_ui(input(), |ui| top_bar(&mut app, ui))
            .textures_delta
            .clear();
        let mut out = ctx.run_ui(input(), |ui| top_bar(&mut app, ui));
        out.textures_delta.clear();
        let (mut texts, mut frames) = (Vec::new(), Vec::new());
        fn walk(shape: &egui::Shape, t: &mut Vec<(String, egui::Rect)>, f: &mut Vec<egui::Rect>) {
            match shape {
                egui::Shape::Text(s) => t.push((
                    s.galley.text().to_string(),
                    s.galley.rect.translate(s.pos.to_vec2()),
                )),
                egui::Shape::Rect(r) if r.rect.width() < 1600.0 * 0.9 => f.push(r.rect),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, t, f)),
                _ => {}
            }
        }
        out.shapes
            .iter()
            .for_each(|c| walk(&c.shape, &mut texts, &mut frames));
        let find = |needle: &str| {
            texts
                .iter()
                .find(|(t, _)| t.contains(needle))
                .map(|(_, r)| *r)
                .unwrap_or_else(|| panic!("missing {needle:?} in {texts:?}"))
        };
        let open = find(icons::OPEN_SESSION);
        let new = find("New Session");
        let provider = find("Claude");
        let search = find("Fuzzy search sessions");
        let home = find("Home");
        assert!(open.right() < new.left(), "{open:?} vs {new:?}");
        assert!(new.right() < provider.left(), "{new:?} vs {provider:?}");
        assert!(
            provider.right() < search.left(),
            "{provider:?} vs {search:?}"
        );
        assert!(search.right() < home.left(), "{search:?} vs {home:?}");
        assert!(
            frames.iter().any(|f| f.contains_rect(open)
                && f.contains_rect(new)
                && f.contains_rect(provider)),
            "no single container encloses Open, New Session and Provider: {frames:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_sessions_shortcut_switches_to_home_and_focuses_search() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, false);
        app.view = View::Workspace;
        app.run_action(Action::SearchSessions);
        assert!(app.view == View::Home);
        assert!(app.home.focus_search);
        let frame = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1600.0, 760.0),
            )),
            events,
            ..Default::default()
        };
        ctx.run_ui(frame(Vec::new()), |ui| top_bar(&mut app, ui))
            .textures_delta
            .clear();
        assert!(!app.home.focus_search);
        ctx.run_ui(frame(vec![egui::Event::Text("abc".into())]), |ui| {
            top_bar(&mut app, ui)
        })
        .textures_delta
        .clear();
        assert_eq!(app.home.search, "abc");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn test_card(provider_session_id: Option<&str>, age_secs: i64) -> SessionCard {
        SessionCard {
            target: xade_store::CardTarget::Session(xade_core::SessionId::new()),
            workspace_id: xade_core::WorkspaceId::new(),
            title: "t".into(),
            preview_snippet: String::new(),
            excerpt: None,
            origin: SessionOrigin::default(),
            updated_at: OffsetDateTime::now_utc() - time::Duration::seconds(age_secs),
            model_id: String::new(),
            provider_session_id: provider_session_id.map(Into::into),
            provider_id: ProviderId::Claude,
            members: Vec::new(),
            team_id: None,
        }
    }

    /// Draws `card` the way `grid` does: the card, then its excerpt.
    fn draw_card(
        app: &App,
        cache: &mut CommonMarkCache,
        ui: &mut egui::Ui,
        card: &SessionCard,
        rect: egui::Rect,
    ) -> Option<CardClick> {
        let mut excerpt = None;
        let click = card_ui(app, ui, card, rect, &mut excerpt);
        if let Some(r) = excerpt {
            card_excerpt(ui, cache, card, r);
        }
        click
    }

    /// `(texts, circle count)` drawn for `card` by a headless frame.
    fn render_card(app: &App, ctx: &egui::Context, card: &SessionCard) -> (Vec<String>, usize) {
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            ..Default::default()
        };
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(300.0, 180.0));
        let mut cache = CommonMarkCache::default();
        let mut out = ctx.run_ui(input(), |ui| {
            draw_card(app, &mut cache, ui, card, rect);
        });
        out.textures_delta.clear();
        let (mut texts, mut circles) = (Vec::new(), 0);
        fn walk(s: &egui::Shape, t: &mut Vec<String>, c: &mut usize) {
            match s {
                egui::Shape::Text(x) => t.push(x.galley.text().to_string()),
                egui::Shape::Circle(_) => *c += 1,
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, t, c)),
                _ => {}
            }
        }
        for c in &out.shapes {
            walk(&c.shape, &mut texts, &mut circles);
        }
        (texts, circles)
    }

    #[test]
    fn card_preview_renders_markdown() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-card-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let mut card = test_card(None, 60);
        card.preview_snippet = "Some **bold** and `code`\n\n- item one".into();
        // The second frame lays out what the first only measured.
        render_card(&app, &ctx, &card);
        let (texts, _) = render_card(&app, &ctx, &card);
        let _ = std::fs::remove_dir_all(&dir);
        let all = texts.join("|");
        assert!(all.contains("bold") && all.contains("item one"), "{all}");
        assert!(
            !all.contains("**") && !all.contains('`'),
            "raw markdown: {all}"
        );
    }

    #[test]
    fn card_shows_cache_label_or_running_dot() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-card-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let idle = test_card(Some("p-idle"), 10 * 60);
        let busy = test_card(Some("p-busy"), 10 * 60);
        let plain = test_card(Some("p-none"), 10 * 60);
        let old = test_card(None, 2 * 3600);
        for (id, state) in [
            ("p-idle", xade_core::RunState::Idle),
            ("p-busy", xade_core::RunState::Busy),
        ] {
            app.running.insert(
                id.into(),
                xade_core::RunningSession {
                    provider_session_id: id.into(),
                    state,
                    location: "VS Code".into(),
                    pid: 1,
                },
            );
        }
        let has = |t: &[String], s: &str| t.iter().any(|x| x.contains(s));

        let (texts, circles) = render_card(&app, &ctx, &plain);
        assert!(has(&texts, "Cache \u{b7} 50m left"), "{texts:?}");
        assert_eq!(circles, 0);
        let (texts, circles) = render_card(&app, &ctx, &old);
        assert!(has(&texts, "Expired") && circles == 0, "{texts:?}");
        for card in [&idle, &busy] {
            let (texts, circles) = render_card(&app, &ctx, card);
            assert_eq!(circles, 1);
            assert!(!has(&texts, "Cache"), "{texts:?}");
        }
        assert_eq!(
            running::tooltip(&app.running["p-busy"]),
            "Running in VS Code \u{b7} busy"
        );

        // Confirm before opening a session running elsewhere; open directly otherwise.
        app.request_open(&plain, false);
        assert!(app.pending_open.is_none());
        app.request_open(&idle, true);
        let p = app.pending_open.take().unwrap();
        assert_eq!(
            (p.id, p.location.as_str(), p.background),
            (idle.session_id().unwrap(), "VS Code", true)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Runs headless frames over one card with `events` on the last one; returns the click
    /// and the rect of every text drawn.
    fn click_card(
        app: &App,
        ctx: &egui::Context,
        card: &SessionCard,
        at: Option<egui::Pos2>,
    ) -> (Option<CardClick>, Vec<(String, egui::Rect)>) {
        let rect = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(300.0, 180.0));
        let mut cache = CommonMarkCache::default();
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut click = None;
            let mut out = ctx.run_ui(input, |ui| {
                click = draw_card(app, &mut cache, ui, card, rect)
            });
            out.textures_delta.clear();
            let mut texts = Vec::new();
            fn walk(s: &egui::Shape, t: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(x) => {
                        t.push((x.galley.text().to_string(), x.visual_bounding_rect()))
                    }
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, t)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
            (click, texts)
        };
        let Some(pos) = at else { return frame(vec![]) };
        frame(vec![egui::Event::PointerMoved(pos)]);
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![button(true)]);
        frame(vec![button(false)])
    }

    #[test]
    fn trash_sits_bottom_right_only_on_xade_cards_and_does_not_open_the_session() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-trash-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let (tx, mut cmds) = tokio::sync::mpsc::unbounded_channel();
        app.cmd_tx = tx;
        let card_rect = egui::Rect::from_min_size(egui::pos2(20.0, 20.0), egui::vec2(300.0, 180.0));
        let trash_of = |texts: &[(String, egui::Rect)]| {
            texts
                .iter()
                .find(|(t, _)| t == icons::TRASH)
                .map(|(_, r)| *r)
        };

        let mut xade = test_card(Some("p-x"), 60);
        xade.origin = SessionOrigin::Xade;
        click_card(&app, &ctx, &xade, None);
        let (_, texts) = click_card(&app, &ctx, &xade, None);
        let trash = trash_of(&texts).expect("trash icon drawn");
        let c = trash.center();
        assert!(
            c.x > card_rect.center().x && c.y > card_rect.center().y,
            "{trash:?} not bottom-right of {card_rect:?}"
        );
        assert!(
            card_rect.right() - trash.right() < 20.0 && card_rect.bottom() - trash.bottom() < 20.0
        );

        // Clicking it asks for confirmation and neither opens the session nor sends a command.
        let (click, _) = click_card(&app, &ctx, &xade, Some(c));
        assert_eq!(click, Some(CardClick::Delete));
        app.request_delete(&xade);
        assert_eq!(
            app.pending_delete.as_ref().map(|p| p.target),
            xade.session_id()
                .map(crate::widgets::delete_modal::PendingDeleteTarget::Session)
        );
        assert!(app.open_windows.is_empty() && cmds.try_recv().is_err());
        // A click elsewhere on the card still opens it.
        let (click, _) = click_card(&app, &ctx, &xade, Some(card_rect.center()));
        assert_eq!(click, Some(CardClick::Open));

        // Running elsewhere: the button is inert.
        app.running.insert(
            "p-x".into(),
            xade_core::RunningSession {
                provider_session_id: "p-x".into(),
                state: xade_core::RunState::Idle,
                location: "VS Code".into(),
                pid: 1,
            },
        );
        let (click, texts) = click_card(&app, &ctx, &xade, Some(c));
        assert!(trash_of(&texts).is_some());
        assert_eq!(click, None);

        // Claude Code cards have no trash at all.
        let mut cc = test_card(Some("p-cc"), 60);
        cc.origin = SessionOrigin::ClaudeCode;
        let (_, texts) = click_card(&app, &ctx, &cc, None);
        assert!(trash_of(&texts).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every text a headless frame of `draw` paints, in order.
    fn painted(
        app: &mut App,
        ctx: &egui::Context,
        mut draw: impl FnMut(&mut App, &mut egui::Ui),
    ) -> Vec<String> {
        let input = || egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 760.0),
            )),
            ..Default::default()
        };
        // The second pass settles sizes that depend on the first.
        ctx.run_ui(input(), |ui| draw(app, ui))
            .textures_delta
            .clear();
        let mut out = ctx.run_ui(input(), |ui| draw(app, ui));
        out.textures_delta.clear();
        fn walk(s: &egui::Shape, t: &mut Vec<String>) {
            match s {
                egui::Shape::Text(x) => t.push(x.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, t)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        texts
    }

    fn home_app(
        rt: &tokio::runtime::Runtime,
        two: bool,
    ) -> (App, egui::Context, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("xade-home-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::settings::theme::apply(&ctx);
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        if two {
            app.providers
                .push(std::sync::Arc::new(StubProvider::antigravity()));
        }
        (app, ctx, dir)
    }

    #[test]
    fn the_provider_picker_shows_only_with_two_available_providers() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, false);
        let has_picker = |app: &mut App, ctx: &egui::Context| {
            painted(app, ctx, top_bar)
                .iter()
                .any(|t| t == "Claude" || t == "Antigravity")
        };
        // Claude only: no picker, as before.
        assert!(!has_picker(&mut app, &ctx));
        let (mut app, ctx, dir2) = home_app(&rt, true);
        assert!(has_picker(&mut app, &ctx));
        app.home.provider_pick = Some(xade_core::ProviderId::Antigravity);
        let texts = painted(&mut app, &ctx, top_bar);
        assert!(texts.iter().any(|t| t == "Antigravity"), "{texts:?}");
        // Antigravity not installed: back to a single provider, no picker.
        app.home.preflight.insert(
            xade_core::ProviderId::Antigravity,
            Err(xade_core::ProviderError::NotInstalled),
        );
        assert!(!has_picker(&mut app, &ctx));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn the_menu_items_open_the_status_dialog_and_the_setup_guide() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, false);
        let run = |app: &mut App, events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1400.0, 760.0),
                )),
                events,
                ..Default::default()
            };
            let out = ctx.run_ui(input, |ui| app_menu(app, ui));
            let mut rects = Vec::new();
            fn walk(s: &egui::Shape, v: &mut Vec<(String, egui::Rect)>) {
                match s {
                    egui::Shape::Text(t) => v.push((
                        t.galley.text().to_string(),
                        t.galley.rect.translate(t.pos.to_vec2()),
                    )),
                    egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, v)),
                    _ => {}
                }
            }
            out.shapes.iter().for_each(|c| walk(&c.shape, &mut rects));
            out.drop_without_applying_deltas();
            rects
        };
        let click = |at: egui::Pos2| {
            let button = |pressed| egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            vec![egui::Event::PointerMoved(at), button(true), button(false)]
        };
        let find = |texts: &[(String, egui::Rect)], needle: &str| {
            texts
                .iter()
                .find(|(t, _)| t.contains(needle))
                .map(|(_, r)| r.center())
        };
        let texts = run(&mut app, vec![]);
        let menu = find(&texts, icons::MENU).unwrap();
        run(&mut app, click(menu));
        run(&mut app, vec![]);
        let texts = run(&mut app, vec![]);
        let item = find(&texts, "Status").expect("menu item drawn");
        run(&mut app, click(item));
        assert!(app.status_open);

        // The click on Status may leave the menu open; open it only when it closed.
        run(&mut app, vec![]);
        if find(&run(&mut app, vec![]), "Setup guide").is_none() {
            run(&mut app, click(menu));
            run(&mut app, vec![]);
        }
        let texts = run(&mut app, vec![]);
        let item = find(&texts, "Setup guide").expect("menu item drawn");
        run(&mut app, click(item));
        assert!(app.guide.is_some() && app.view == View::Workspace);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_banner_shows_only_when_no_provider_is_usable_and_hides_a_missing_one() {
        use xade_core::{ProviderError, ProviderId};
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, true);
        let banners = |app: &mut App, ctx: &egui::Context| -> Vec<String> {
            painted(app, ctx, grid)
                .into_iter()
                .filter(|t| t.contains("is not available"))
                .collect()
        };
        assert!(banners(&mut app, &ctx).is_empty());
        // One provider signed out is fine while another works: no banner on Home.
        app.home
            .preflight
            .insert(ProviderId::Antigravity, Err(ProviderError::NotLoggedIn));
        assert!(banners(&mut app, &ctx).is_empty());
        // None usable: each installed provider gets its banner.
        app.home
            .preflight
            .insert(ProviderId::Claude, Err(ProviderError::NotLoggedIn));
        assert_eq!(banners(&mut app, &ctx).len(), 2);
        let texts = painted(&mut app, &ctx, grid);
        assert!(
            texts.iter().any(|t| t.ends_with("Setup guide")),
            "{texts:?}"
        );
        // Not installed hides Antigravity: only the installed failing provider shows.
        app.home
            .preflight
            .insert(ProviderId::Antigravity, Err(ProviderError::NotInstalled));
        assert_eq!(
            banners(&mut app, &ctx),
            vec!["Claude is not available: provider CLI is not logged in"]
        );
        // While another provider is still checking, a missing Claude never draws an error banner.
        app.home
            .preflight
            .insert(ProviderId::Claude, Err(ProviderError::NotInstalled));
        app.home.pending.insert(ProviderId::Antigravity);
        let pending_texts = painted(&mut app, &ctx, grid);
        assert!(
            !pending_texts
                .iter()
                .any(|t| t.contains("is not available") || t.contains("No coding agent CLI")),
            "no error banner while a provider is still checking: {pending_texts:?}"
        );
        // When every provider finished as NotInstalled, show a neutral banner (never Claude).
        app.home.pending.clear();
        let none_texts = painted(&mut app, &ctx, grid);
        assert!(
            none_texts
                .iter()
                .any(|t| t.contains("No coding agent CLI is installed")),
            "{none_texts:?}"
        );
        assert!(
            !none_texts.iter().any(|t| t.contains("is not available")),
            "must not show a provider-specific error when no CLI is installed: {none_texts:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_card_names_its_own_provider() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (app, ctx, dir) = home_app(&rt, true);
        let mut agy = test_card(None, 60);
        agy.provider_id = ProviderId::Antigravity;
        let claude = test_card(None, 60);
        for card in [&agy, &claude] {
            render_card(&app, &ctx, card);
        }
        let (agy_texts, _) = render_card(&app, &ctx, &agy);
        let (claude_texts, _) = render_card(&app, &ctx, &claude);
        assert!(
            agy_texts.iter().any(|t| t == "Antigravity"),
            "{agy_texts:?}"
        );
        assert!(!agy_texts.iter().any(|t| t == "Claude"));
        assert!(
            claude_texts.iter().any(|t| t == "Claude"),
            "{claude_texts:?}"
        );
        assert_ne!(
            provider_color(ProviderId::Claude),
            provider_color(ProviderId::Antigravity)
        );
        assert_eq!(
            provider_color(ProviderId::Antigravity),
            theme::text_muted(),
            "no theme colour of its own"
        );
        assert_eq!(
            provider_color(ProviderId::Codex),
            theme::text_muted(),
            "no theme colour of its own"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiles_fill_the_area_exactly_at_any_size() {
        for (w, h) in [(700.0, 400.0), (1000.0, 640.0), (2400.0, 1200.0)] {
            let area = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(w, h));
            let tiles: Vec<_> = tile_rects(area).collect();
            assert_eq!(tiles.len(), PAGE_SIZE as usize);
            assert_eq!(tiles[0].min, area.min);
            assert!((tiles[8].max - area.max).length() < 0.01);
            assert!(tiles
                .iter()
                .all(|t| (t.width() - tiles[0].width()).abs() < 0.01));
            assert!(tiles.windows(2).all(|p| !p[0].intersects(p[1])));
        }
    }

    #[test]
    fn only_the_focused_file_is_marked_in_the_sidebar() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-marked-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        app.view = View::Workspace;
        let (a, b) = (dir.join("a.rs"), dir.join("b.rs"));
        app.open_path(a.clone());
        app.open_path(b.clone());
        assert_eq!(focused_file(&app), Some(b));
        app.open_path(a.clone());
        assert_eq!(focused_file(&app), Some(a.clone()));
        // Switching to Home clears the sidebar mark even while the editor remains focused.
        app.view = View::Home;
        assert_eq!(focused_file(&app), None);
        app.view = View::Workspace;
        assert_eq!(focused_file(&app), Some(a));
        // A focused chat window selects no file, however many are open.
        app.focused = Some(WindowKind::Session(xade_core::SessionId::new()));
        assert_eq!(focused_file(&app), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sidebar_renders_an_expanded_tree() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let dir = std::env::temp_dir().join(format!("xade-side-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("proj/sub/deep")).unwrap();
        std::fs::write(dir.join("proj/.env"), "").unwrap();
        std::fs::write(dir.join("proj/sub/a.rs"), "").unwrap();
        let ctx = egui::Context::default();
        let mut app = App::for_test(&ctx, rt.handle().clone(), &dir.join("workspace.db"));
        let root = dir.join("proj");
        app.home.workspaces = vec![Workspace {
            id: WorkspaceId::new(),
            root_path: root.clone(),
            display_name: "proj".into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        }];
        for p in [root.clone(), root.join("sub"), root.join("missing")] {
            app.tree.toggle(&p);
            app.tree.loaded(&p, file_tree::read_listing(&p));
        }
        for width in [160.0, 220.0, 400.0] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width + 400.0, 600.0),
                )),
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| sidebar(&mut app, ui));
            full.textures_delta.clear();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Every text painted by one frame of `draw`, with where it sits.
    fn texts_at(
        app: &mut App,
        ctx: &egui::Context,
        events: Vec<egui::Event>,
        mut draw: impl FnMut(&mut App, &mut egui::Ui),
    ) -> Vec<(String, egui::Rect)> {
        fn walk(s: &egui::Shape, v: &mut Vec<(String, egui::Rect)>) {
            match s {
                egui::Shape::Text(t) => v.push((
                    t.galley.text().to_string(),
                    t.galley.rect.translate(t.pos.to_vec2()),
                )),
                egui::Shape::Vec(l) => l.iter().for_each(|s| walk(s, v)),
                _ => {}
            }
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1400.0, 760.0),
            )),
            events,
            ..Default::default()
        };
        let out = ctx.run_ui(input, |ui| draw(app, ui));
        let mut texts = Vec::new();
        out.shapes.iter().for_each(|c| walk(&c.shape, &mut texts));
        out.drop_without_applying_deltas();
        texts
    }

    #[test]
    fn a_workspace_menu_starts_with_new_session_and_it_starts_one_there() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, false);
        let id = WorkspaceId::new();
        let other = WorkspaceId::new();
        let ws = |id, name: &str| Workspace {
            id,
            root_path: dir.join(name),
            display_name: name.into(),
            last_opened_at: OffsetDateTime::now_utc(),
            is_open: true,
        };
        app.home.workspaces = vec![ws(other, "alpha"), ws(id, "bravo")];
        let side = |app: &mut App, ctx: &egui::Context, events| texts_at(app, ctx, events, sidebar);
        side(&mut app, &ctx, vec![]);
        let row = side(&mut app, &ctx, vec![])
            .into_iter()
            .find(|(t, _)| t.contains("bravo"))
            .expect("workspace row drawn")
            .1
            .center();
        let click = |button, pressed| egui::Event::PointerButton {
            pos: row,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        side(
            &mut app,
            &ctx,
            vec![
                egui::Event::PointerMoved(row),
                click(egui::PointerButton::Secondary, true),
                click(egui::PointerButton::Secondary, false),
            ],
        );
        side(&mut app, &ctx, vec![]);
        let menu = side(&mut app, &ctx, vec![]);
        let y = |needle: &str| {
            menu.iter()
                .find(|(t, _)| t == needle)
                .unwrap_or_else(|| panic!("{needle} missing in {menu:?}"))
                .1
        };
        let new = y("New Session");
        assert!(new.min.y < y("View in explorer").min.y);
        assert!(new.min.y < y("Git changes").min.y);
        assert!(new.min.y < y("Memory").min.y);
        assert!(new.min.y < y("Close workspace").min.y);

        // Picking it selects that workspace, even when another one was selected.
        app.home.scope = Some(other);
        let at = new.center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        side(
            &mut app,
            &ctx,
            vec![egui::Event::PointerMoved(at), press(true), press(false)],
        );
        assert_eq!(app.home.scope, Some(id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_app_menu_offers_backup_export_and_import_below_restore_defaults() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let (mut app, ctx, dir) = home_app(&rt, false);
        let menu = |app: &mut App, events| texts_at(app, &ctx, events, app_menu);
        let at = menu(&mut app, vec![])
            .into_iter()
            .find(|(t, _)| t.contains(icons::MENU))
            .unwrap()
            .1
            .center();
        let press = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        menu(
            &mut app,
            vec![egui::Event::PointerMoved(at), press(true), press(false)],
        );
        menu(&mut app, vec![]);
        let items = menu(&mut app, vec![]);
        let y = |needle: &str| {
            items
                .iter()
                .find(|(t, _)| t.contains(needle))
                .unwrap_or_else(|| panic!("{needle} missing in {items:?}"))
                .1
                .min
                .y
        };
        let (restore, export, import) = (
            y("Restore Default Settings"),
            y("Export Backup"),
            y("Import Backup"),
        );
        assert!(restore < export && export < import);
        assert!(import < y("Shortcuts"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn card_cli_providers_deduplicates_multi_members_in_roster_order() {
        let now = OffsetDateTime::now_utc();
        let ws = WorkspaceId::new();
        let single = SessionCard {
            target: xade_store::CardTarget::Session(xade_core::SessionId::new()),
            workspace_id: ws,
            provider_id: ProviderId::Antigravity,
            provider_session_id: None,
            model_id: "gemini-4-neon".into(),
            origin: SessionOrigin::Xade,
            title: "Solo".into(),
            preview_snippet: String::new(),
            excerpt: None,
            updated_at: now,
            members: Vec::new(),
            team_id: None,
        };
        assert_eq!(card_cli_providers(&single), vec![ProviderId::Antigravity]);

        let multi = SessionCard {
            target: xade_store::CardTarget::Multi(xade_core::MultiSessionId::new()),
            workspace_id: ws,
            provider_id: ProviderId::Claude,
            provider_session_id: None,
            model_id: String::new(),
            origin: SessionOrigin::Xade,
            title: "Team".into(),
            preview_snippet: String::new(),
            excerpt: None,
            updated_at: now,
            team_id: None,
            members: vec![
                xade_core::MultiMemberBadge {
                    handle: "opus-1".into(),
                    provider_id: ProviderId::Claude,
                    model_id: "claude-opus-4-6".into(),
                },
                xade_core::MultiMemberBadge {
                    handle: "sonnet-1".into(),
                    provider_id: ProviderId::Claude,
                    model_id: "claude-sonnet-4-6".into(),
                },
                xade_core::MultiMemberBadge {
                    handle: "neon-1".into(),
                    provider_id: ProviderId::Antigravity,
                    model_id: "gemini-4-neon".into(),
                },
            ],
        };
        assert_eq!(
            card_cli_providers(&multi),
            vec![ProviderId::Claude, ProviderId::Antigravity]
        );
    }
}
